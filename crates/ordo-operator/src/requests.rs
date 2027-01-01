//! Cancels of a run (spec 11.5, D107): the operator client's own, and the requests `ordo
//! cancel` writes. [`Attended`] wraps a client's [`Human`]: while a question is open or a step
//! runs it polls for a request, and answers for the human what the client's own cancel would
//! have answered at that point. A finally offer is never answered by a request.

use std::collections::BTreeMap;

use ordo_exec::stream::Stream;
use ordo_exec::visible::{RESET, field};
use ordo_model::ProjectConfig;
use ordo_model::record::{CancelRecord, CancelSource, Requester};
use ordo_model::refresh::RefreshDocument;
use ordo_store::cancel::{FinallyStep, Request, Taken};
use ordo_store::{Event, ProjectStore};
use serde_json::{Value, json};

use crate::human::{Answer, Human, Interrupt, Kind, Line, Phase, Question, Sink, operator};
use crate::out::note;
use crate::runs::now;

/// The journal event of a request the client took.
pub const REQUESTED: &str = ordo_store::view::CANCEL_REQUESTED;

/// How a run was cancelled.
#[derive(Debug, Clone)]
pub struct Cancelled {
    /// What the record states.
    pub record: CancelRecord,
    /// The request's event, when the run was not on disk yet to journal it in.
    pub event: Option<Value>,
}

/// What a poll found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Polled {
    Nothing,
    /// Taken and reported, but it cancels nothing.
    NotApplied,
    Applied,
}

/// A client's [`Human`] with the cancel requests of the run it runs.
pub(crate) struct Attended<H> {
    human: H,
    requests: Requests,
}

struct Requests {
    store: ProjectStore,
    /// The submission the run is taken from: a request may name it until the run exists.
    sub: Option<String>,
    /// By run (by submission, before the run exists): its first cancel.
    cancelled: BTreeMap<String, Cancelled>,
    /// What a request cancelled, a run or one of its finally steps: a second one is a repeat.
    by_request: Vec<(String, Option<FinallyStep>)>,
    /// By run: the finally step it is at.
    finally: BTreeMap<String, FinallyStep>,
    /// Lines for the operator, shown as soon as the terminal is free.
    notes: Vec<String>,
    /// Whether the runs are those of a refresh.
    refresh: bool,
    /// The human cancelled all of it.
    whole: bool,
}

impl<H: Human> Attended<H> {
    pub(crate) fn new(human: H, store: ProjectStore) -> Attended<H> {
        Attended {
            human,
            requests: Requests {
                store,
                sub: None,
                cancelled: BTreeMap::new(),
                by_request: Vec::new(),
                finally: BTreeMap::new(),
                notes: Vec::new(),
                refresh: false,
                whole: false,
            },
        }
    }

    /// From now on requests may also name `sub`, the submission taken.
    pub(crate) fn follow(&mut self, sub: &str) {
        self.requests.sub = Some(sub.to_owned());
    }

    /// From now on the runs are those of a refresh: a cancel can mean all of them (D152).
    pub(crate) fn runs_a_refresh(&mut self) {
        self.requests.refresh = true;
    }

    /// Whether the human cancelled the whole refresh.
    pub(crate) fn refresh_cancelled(&self) -> bool {
        self.requests.whole || self.human.all_cancelled()
    }

    /// The client itself.
    pub(crate) fn client(self) -> H {
        self.human
    }

    fn show_notes(&mut self) {
        for line in std::mem::take(&mut self.requests.notes) {
            note!(self.human, "ordo: {line}");
        }
    }
}

impl Requests {
    /// Takes a request for `run`, if there is one. At a finally `offer` it is journaled as not
    /// applied, with the reason.
    fn poll(&mut self, run: &str, offer: bool) -> Polled {
        let mut polled = Polled::Nothing;
        for id in [Some(run.to_owned()), self.sub.clone()]
            .into_iter()
            .flatten()
        {
            // A request that cannot be claimed is still there: the next poll finds it.
            match self.store.take_cancel_request(&id) {
                Ok(None | Some(Taken::Unclaimed { .. })) | Err(_) => {}
                Ok(Some(Taken::Refused { name, why })) => {
                    self.notes.push(refused(&name, &why));
                    polled = Polled::NotApplied;
                }
                Ok(Some(Taken::Valid(r))) => return self.handle(run, &r, offer),
            }
        }
        polled
    }

    /// Why `r` does not apply to `run` now. A request for the run applies outside its finally
    /// phase only, one for a finally step at exactly that step only: a request that arrives
    /// late never kills a clean-up its requester did not mean.
    fn refusal(&self, run: &str, r: &Request, offer: bool) -> Option<String> {
        if offer {
            return Some("the run is at a finally offer, which only its operator answers".into());
        }
        let at = self.finally.get(run);
        if at != r.step.as_ref() {
            return Some(match (at, &r.step) {
                (Some(at), _) => format!(
                    "the run is now at its finally step {}; run ordo cancel again to cancel that step",
                    at.id
                ),
                (None, step) => format!(
                    "the run is not at its finally step {}",
                    field(step.as_ref().map_or("", |s| &s.id))
                ),
            });
        }
        let repeat = |(x, step): &(String, Option<FinallyStep>)| x == run && *step == r.step;
        let what = if at.is_some() { "step" } else { "run" };
        let repeated = self.by_request.iter().any(repeat);
        repeated.then(|| format!("a request already cancelled this {what}"))
    }

    fn handle(&mut self, run: &str, r: &Request, offer: bool) -> Polled {
        let reason = self.refusal(run, r, offer);
        let fields = requested(r, reason.as_deref());
        let on_disk = self.store.run_dir(run).is_dir();
        if on_disk && let Err(e) = journal(&self.store, run, fields.clone()) {
            self.notes
                .push(format!("the cancel request is not journaled: {e}"));
        }
        self.notes.push(match &reason {
            None => format!("cancel requested by {}", who(r)),
            Some(why) => format!("cancel request by {} not applied: {why}", who(r)),
        });
        if reason.is_some() {
            return Polled::NotApplied;
        }
        self.by_request.push((run.to_owned(), r.step.clone()));
        let cancelled = Cancelled {
            record: by_request(r),
            event: (!on_disk).then_some(fields),
        };
        self.cancelled.entry(run.to_owned()).or_insert(cancelled);
        Polled::Applied
    }
}

/// What a cancel of `target` asks (`ordo cancel`, the console): in the finally phase, about the
/// step the run is at. `events` is the run's journal.
pub fn cancel_question(target: &str, step: Option<&FinallyStep>, events: &[Event]) -> String {
    let before = if ordo_store::view::cancelled_before(events) {
        " and was already cancelled"
    } else {
        ""
    };
    let Some(s) = step else {
        return match before {
            "" => format!("cancel the run {target}? [y/N] "),
            _ => format!("the run {target} was already cancelled; cancel the run again? [y/N] "),
        };
    };
    format!(
        "the run {target} is in its finally phase{before}; cancel its finally step {} ({})? [y/N] ",
        field(&s.id),
        s.n
    )
}

/// What a cancel in a refresh asks: this run or its finally step, all of it, or nothing (D152).
pub(crate) fn cancel_in_refresh(run: &str, step: Option<&FinallyStep>) -> String {
    const OR: &str = "(y), the whole refresh (a), or nothing [N] ";
    match step {
        None => format!("cancel {run} {OR}"),
        Some(s) => format!(
            "{run} is in its finally phase; cancel its finally step {} ({}) {OR}",
            field(&s.id),
            s.n
        ),
    }
}

/// The requester's labels for the operator: nobody verified them.
fn who(r: &Request) -> String {
    let tty = r.tty.as_deref().unwrap_or("no terminal name");
    format!(
        "{} (pid {}, {}; not verified)",
        field(&r.by),
        r.pid,
        field(tty)
    )
}

fn refused(name: &str, why: &str) -> String {
    format!("cancel request {} removed: {}", field(name), field(why))
}

fn requested(r: &Request, reason: Option<&str>) -> Value {
    json!({ "id": r.id, "at": r.at, "by": r.by, "pid": r.pid, "tty": r.tty, "verified": false,
            "step": r.step, "applied": reason.is_none(), "reason": reason })
}

fn by_request(r: &Request) -> CancelRecord {
    CancelRecord {
        source: CancelSource::Request,
        at: now(),
        by: r.by.clone(),
        requester: Some(Requester {
            by: r.by.clone(),
            pid: r.pid,
            tty: r.tty.clone(),
            verified: false,
        }),
    }
}

/// Appends a request's event to `run`'s journal, at the run's own offset.
fn journal(store: &ProjectStore, run: &str, fields: Value) -> std::io::Result<()> {
    let since = |t: &str| {
        let start = t.parse::<jiff::Timestamp>().ok()?;
        u64::try_from(jiff::Timestamp::now().duration_since(start).as_millis()).ok()
    };
    let events = store.events(run)?;
    let mono_ms = events.first().and_then(|e| since(&e.t)).unwrap_or(0);
    store.append_event(
        run,
        &Event {
            t: now(),
            mono_ms,
            ev: REQUESTED.into(),
            fields: fields.as_object().cloned().unwrap_or_default(),
        },
    )
}

/// Removes every request in `cancel/` for a run or submission that `runs_here` does not claim,
/// and journals it in its run when that exists. Returns the lines to report; what fails for one
/// request is reported too, and never stops the client.
pub(crate) fn sweep(store: &ProjectStore, runs_here: &dyn Fn(&str) -> bool) -> Vec<String> {
    match store.take_cancel_requests(runs_here) {
        Ok(taken) => taken
            .into_iter()
            .flat_map(|t| sweep_one(store, t))
            .collect(),
        Err(e) => vec![format!("the cancel requests cannot be read: {e}")],
    }
}

fn sweep_one(store: &ProjectStore, taken: Taken) -> Vec<String> {
    let r = match taken {
        Taken::Valid(r) => r,
        Taken::Refused { name, why } => return vec![refused(&name, &why)],
        Taken::Unclaimed { name, why } => {
            let (name, why) = (field(&name), field(&why));
            return vec![format!("cancel request {name} cannot be removed: {why}")];
        }
    };
    let why = "this operator client does not run it";
    let run = if store.run_dir(&r.id).is_dir() {
        Ok(Some(r.id.clone()))
    } else {
        store.run_for_submission(&r.id)
    };
    let journaled = run.and_then(|run| match run {
        Some(run) => journal(store, &run, requested(&r, Some(why))),
        None => Ok(()),
    });
    let mut lines = vec![format!(
        "cancel request for {} by {} not applied: {why}",
        r.id,
        who(&r)
    )];
    if let Err(e) = journaled {
        lines.push(format!("the cancel request is not journaled: {e}"));
    }
    lines
}

/// The cancel a journal holds, for a record built from it (crash recovery).
pub fn from_events(events: &[Event]) -> Option<CancelRecord> {
    let e = events.iter().find(|e| {
        e.ev == REQUESTED && e.fields.get("applied").and_then(Value::as_bool) == Some(true)
    })?;
    let text = |k: &str| e.str_field(k).map(str::to_owned);
    let by = text("by").unwrap_or_default();
    let pid = e.fields.get("pid").and_then(Value::as_u64);
    Some(CancelRecord {
        source: CancelSource::Request,
        at: e.t.clone(),
        by: by.clone(),
        requester: Some(Requester {
            by,
            pid: pid.and_then(|p| u32::try_from(p).ok()).unwrap_or(0),
            tty: text("tty"),
            verified: false,
        }),
    })
}

impl<H: Human> Sink for Attended<H> {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.human.script(script);
    }

    fn out(&mut self, text: &str) {
        self.human.out(text);
    }

    fn err(&mut self, text: &str) {
        self.human.err(text);
    }

    fn document_hash(&mut self, label: &str, sha256: &str) {
        self.human.document_hash(label, sha256);
    }
}

impl<H: Human> Human for Attended<H> {
    fn ask(&mut self, question: &Question, stop: &mut dyn FnMut() -> bool) -> Answer {
        // The input form asks before a run exists: then the submission stands for it.
        let run = question.subject.run.clone();
        let Some(run) = run.or_else(|| self.requests.sub.clone()) else {
            return self.human.ask(question, stop);
        };
        let offer = question.kind == Kind::Finally;
        loop {
            let mut polled = Polled::Nothing;
            let requests = &mut self.requests;
            let answer = self.human.ask(question, &mut || {
                if polled == Polled::Nothing {
                    polled = requests.poll(&run, offer);
                }
                polled != Polled::Nothing || stop()
            });
            self.show_notes();
            match polled {
                Polled::Nothing => return answer,
                // Journaled as applied: whatever the front end returned, this is the answer.
                Polled::Applied => return question.answer(Line::Requested),
                // A request that cancels nothing leaves the question to the human: asked again
                // below what was just shown.
                Polled::NotApplied => {}
            }
        }
    }

    fn interrupted(&mut self) -> Interrupt {
        self.human.interrupted()
    }

    fn phase(&mut self, phase: Phase) {
        self.human.phase(phase);
    }

    fn definitions(&mut self, config: &ProjectConfig) {
        self.human.definitions(config);
    }

    fn view(&mut self, on: bool) {
        self.human.view(on);
    }

    fn live(&mut self, stream: Stream, text: &str) {
        self.human.live(stream, text);
    }

    fn shares_terminal(&self) -> bool {
        self.human.shares_terminal()
    }

    fn has_terminal(&mut self) -> bool {
        self.human.has_terminal()
    }

    fn release_terminal(&mut self) {
        self.human.release_terminal();
    }

    fn enter_passthrough(&mut self, step: &str) {
        self.human.enter_passthrough(step);
    }

    fn leave_passthrough(&mut self, rc: Option<i32>) {
        self.human.leave_passthrough(rc);
    }

    fn write_passthrough(&mut self, bytes: &[u8]) {
        self.human.write_passthrough(bytes);
    }

    fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
        self.human.passthrough_keys()
    }

    fn at_run(&mut self, run: Option<&str>) {
        self.human.at_run(run);
    }

    fn refreshes(&mut self, document: &RefreshDocument) {
        self.human.refreshes(document);
    }

    fn in_full(&mut self, title: &str, text: &str) {
        self.human.in_full(title, text);
    }

    fn cancel_request(&mut self, run: &str) -> bool {
        let polled = self.requests.poll(run, false);
        if polled != Polled::Nothing {
            // A running step's style (hidden text, for one) must not reach these lines (D110).
            self.human.live(Stream::Out, RESET);
            self.show_notes();
        }
        polled == Polled::Applied
    }

    fn at_finally(&mut self, run: &str, step: Option<FinallyStep>) {
        self.human.at_finally(run, step.clone());
        match step {
            Some(s) => self.requests.finally.insert(run.to_owned(), s),
            None => self.requests.finally.remove(run),
        };
    }

    fn cancelled(&mut self, run: &str) {
        let own = || Cancelled {
            record: CancelRecord {
                source: CancelSource::Console,
                at: now(),
                by: operator(),
                requester: None,
            },
            event: None,
        };
        self.requests
            .cancelled
            .entry(run.to_owned())
            .or_insert_with(own);
    }

    fn cancel_in_refresh(&self, run: &str) -> Option<String> {
        let step = self.requests.finally.get(run);
        let refresh = self.requests.refresh;
        refresh.then(|| cancel_in_refresh(run, step))
    }

    fn cancel_refresh(&mut self) {
        self.requests.whole = true;
    }

    fn cancel_of(&self, run: &str) -> Option<Cancelled> {
        self.requests.cancelled.get(run).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human::{Line, Subject, confirm_cancel, yes};

    const RUN: &str = "r-20260101T000000Z-00aa";

    /// A client that never answers: it waits until it is told to stop, `Eof` after a while.
    /// With an answer it ignores the stop and gives that.
    struct Waits(String, Option<&'static str>);

    impl Sink for Waits {
        fn script(&mut self, script: &crate::human::ScriptText<'_>) {
            let (dialect, from) = (script.dialect, script.numbered_from);
            self.0
                .push_str(&format!("script {dialect:?} from {from}\n"));
        }

        fn out(&mut self, _: &str) {}
        fn err(&mut self, text: &str) {
            self.0.push_str(text);
        }
    }

    impl Human for Waits {
        fn ask(&mut self, q: &Question, stop: &mut dyn FnMut() -> bool) -> Answer {
            let stopped = (0..3).any(|_| stop());
            if let Some(text) = self.1 {
                return q.answer(Line::Text(text.into()));
            }
            q.answer(if stopped { Line::Requested } else { Line::Eof })
        }
        fn interrupted(&mut self) -> Interrupt {
            Interrupt::No
        }
        fn live(&mut self, _: Stream, text: &str) {
            self.0.push_str(text);
        }
        fn enter_passthrough(&mut self, _: &str) {}
        fn leave_passthrough(&mut self, _: Option<i32>) {}
        fn write_passthrough(&mut self, _: &[u8]) {}
        fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
            None
        }
    }

    fn attended(tag: &str) -> (Attended<Waits>, ProjectStore) {
        let dir = std::env::temp_dir().join(format!("ordo-requests-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir);
        (
            Attended::new(Waits(String::new(), None), store.clone()),
            store,
        )
    }

    /// A client behind this one gets a script as a script, not as text: it has no default to
    /// fall back to.
    #[test]
    fn a_script_reaches_the_client_as_a_script_d210() {
        let (mut human, _) = attended("script");
        let text = "a=1\n# --- step script ---\necho x\n";
        let script = crate::human::ScriptText::step(ordo_model::Dialect::Sh, text);
        human.script(&script);
        assert_eq!(human.human.0, "script Sh from 2\n");
    }

    fn send(store: &ProjectStore, pid: u32) {
        send_for(store, pid, None);
    }

    fn step(n: u32, id: &str) -> Option<FinallyStep> {
        Some(FinallyStep { n, id: id.into() })
    }

    fn send_for(store: &ProjectStore, pid: u32, step: Option<FinallyStep>) {
        let r = Request {
            schema: ordo_store::cancel::SCHEMA,
            id: RUN.into(),
            at: now(),
            by: "someone".into(),
            pid,
            tty: None,
            step,
        };
        store.request_cancel(&r).unwrap_or_else(|e| panic!("{e}"));
    }

    #[test]
    fn a_request_never_says_yes_except_to_the_cancel_question_d107() {
        let (mut h, store) = attended("yes");
        for kind in [Kind::YesNo, Kind::RunHash, Kind::StepHash, Kind::Note] {
            h.requests.by_request.clear();
            send(&store, 1);
            let line = crate::human::ask(&mut h, kind, &Subject::run(RUN), "? ");
            assert_eq!(line, Line::Requested, "{kind:?}");
        }
        h.requests.by_request.clear();
        send(&store, 1);
        assert!(!yes(&mut h, &Subject::run(RUN), "run it? "));
        h.requests.by_request.clear();
        send(&store, 1);
        assert!(confirm_cancel(&mut h, RUN, "cancel the run? "));
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_finally_offer_stays_and_a_second_request_is_a_repeat_d107() {
        let (mut h, store) = attended("repeat");
        send(&store, 1);
        let line = crate::human::ask(&mut h, Kind::Finally, &Subject::run(RUN), "? ");
        assert_eq!(line, Line::Eof, "asked again, and answered by the client");
        assert!(h.human.0.contains("finally offer"), "{}", h.human.0);
        assert!(h.cancel_of(RUN).is_none());
        send(&store, 2);
        assert!(h.cancel_request(RUN));
        send(&store, 3);
        assert!(!h.cancel_request(RUN));
        assert!(h.human.0.contains("already cancelled"), "{}", h.human.0);
        // The run's first cancel is the one its record states.
        h.cancelled(RUN);
        let first = h.cancel_of(RUN).and_then(|c| c.record.requester);
        assert_eq!(first.map(|r| r.pid), Some(2));
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn an_applied_request_wins_over_a_front_end_that_ignores_the_stop_d107() {
        let (mut h, store) = attended("ignores");
        h.human.1 = Some("0123abcd");
        send(&store, 1);
        let sha = "0123abcd".repeat(8);
        assert!(!crate::human::approve_run(&mut h, RUN, &sha));
        assert!(h.cancel_of(RUN).is_some());
        // The same front end approves when no request came.
        assert!(crate::human::approve_run(&mut h, RUN, &sha));
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_request_applies_only_where_its_requester_saw_the_run_d107() {
        let (mut h, store) = attended("step");
        let mut poll = |at: Option<FinallyStep>, asked: Option<FinallyStep>| {
            h.at_finally(RUN, at);
            h.human.0.clear();
            send_for(&store, 1, asked);
            (h.cancel_request(RUN), h.human.0.clone())
        };
        // Meant for the run, arriving at a clean-up.
        let (applied, text) = poll(step(3, "tidy"), None);
        assert!(!applied);
        assert!(
            text.contains("now at its finally step tidy; run ordo cancel again"),
            "{text}"
        );
        // The run itself, then a repeat.
        assert!(poll(None, None).0);
        let (applied, text) = poll(None, None);
        assert!(
            !applied && text.contains("already cancelled this run"),
            "{text}"
        );
        // After that cancel a finally step can still be cancelled: that step, once.
        assert!(!poll(step(4, "last"), step(3, "tidy")).0);
        assert!(poll(step(3, "tidy"), step(3, "tidy")).0);
        let (applied, text) = poll(step(3, "tidy"), step(3, "tidy"));
        assert!(
            !applied && text.contains("already cancelled this step"),
            "{text}"
        );
        assert!(poll(step(4, "last"), step(4, "last")).0);
        assert!(!poll(None, step(4, "last")).0);
        // A step that hides its text does not hide the notes.
        assert!(text.starts_with(RESET), "{text:?}");
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_request_that_cannot_be_swept_is_reported_and_the_others_are_taken_d107() {
        let (_, store) = attended("sweep");
        // This run's journal cannot be read or written.
        let run = store.run_dir(RUN);
        std::fs::create_dir_all(run.join("events.jsonl")).unwrap_or_else(|e| panic!("{e}"));
        send(&store, 1);
        std::fs::write(store.dir().join("cancel").join("junk.json"), "{}")
            .unwrap_or_else(|e| panic!("{e}"));
        let lines = sweep(&store, &|_| false).join("\n");
        assert!(lines.contains("not journaled"), "{lines}");
        assert!(lines.contains("junk.json removed"), "{lines}");
        // Without a tmp/ directory nothing can be claimed.
        send(&store, 1);
        let _ = std::fs::remove_dir_all(store.tmp());
        std::fs::write(store.tmp(), "").unwrap_or_else(|e| panic!("{e}"));
        let lines = sweep(&store, &|_| false).join("\n");
        assert!(lines.contains("cannot be removed"), "{lines}");
        let _ = std::fs::remove_dir_all(store.dir());
    }
}
