//! What the flows of one console share (D102): every flow's place, text and open question, and
//! which question the human answers now. A flow sees it as its [`Human`], [`Routed`]; the
//! console sees it through [`crate::supervisor::Supervisor`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use ordo_exec::redact::Rules;
use ordo_exec::stream::Stream;
use ordo_model::ProjectConfig;
use ordo_model::refresh::RefreshDocument;
use ordo_store::ProjectStore;
use ordo_store::cancel::FinallyStep;

use crate::driver::redact_rules;
use crate::human::{Answer, Human, Interrupt, Kind, Line, Phase, Question, Region, Sink};
use crate::session::Session;
use crate::supervisor::{About, Asked, Chore, Ended, FlowKind};

/// How often a waiting question looks at its cancel requests.
const POLL: Duration = Duration::from_millis(50);

/// One flow: a thread that takes, starts, recovers, releases, dismisses or prunes.
pub(crate) struct Flow {
    pub(crate) kind: FlowKind,
    /// Notes the runs the flow makes.
    pub(crate) store: ProjectStore,
    /// The run its approval view is about, before it exists.
    pub(crate) prepared: Option<String>,
    pub(crate) phase: Phase,
    pub(crate) finally: Option<FinallyStep>,
    /// What it wrote, redacted (D136).
    pub(crate) text: String,
    /// The document its question is about, exactly as it is to be read. It stays while the
    /// question is asked again (a wrong hash); when the flow goes on or ends it goes into the
    /// text, redacted.
    pub(crate) view: Option<String>,
    /// The scripts in that document. A reader gets them without a copy.
    pub(crate) scripts: Arc<Vec<Region>>,
    /// Where in the text it belongs.
    view_at: usize,
    /// A cancel the human confirmed.
    pub(crate) cancel: Option<Cancel>,
    /// In a refresh: the run whose turn it is. All of them are made before the first one starts, so
    /// the one that was made last says nothing.
    pub(crate) at: Option<String>,
    /// The refresh that was approved.
    pub(crate) refresh: Option<RefreshDocument>,
    /// The human cancelled the whole refresh (D152).
    pub(crate) whole: bool,
    /// A run of the document in full, over the document: its title and its text, never kept.
    pub(crate) full: Option<(String, String)>,
    pub(crate) pressed: bool,
    pub(crate) ended: Option<Ended>,
}

/// What the human said is to be cancelled. It counts only there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cancel {
    /// In a refresh: this run.
    pub(crate) run: Option<String>,
    /// This finally step, or the run before it.
    pub(crate) step: Option<FinallyStep>,
}

impl Flow {
    /// The run it made, or prepares; of a refresh the one whose turn it is.
    pub(crate) fn run(&self) -> Option<String> {
        if self.kind == FlowKind::Refresh {
            return self.at.clone();
        }
        self.store.noted().pop().or_else(|| self.prepared.clone())
    }

    /// Whether `id` is this flow's run or submission, and it still runs.
    pub(crate) fn is(&self, id: &str) -> bool {
        let sub = matches!(&self.kind, FlowKind::Take(sub) if sub == id);
        self.ended.is_none() && (sub || self.store.noted().iter().any(|r| r == id))
    }
}

/// An open question.
pub(crate) struct Open {
    pub(crate) flow: u64,
    pub(crate) question: Question,
    pub(crate) about: About,
    pub(crate) hints: Vec<String>,
    pub(crate) answer: Option<Line>,
}

impl Open {
    /// Whether it holds its place. An answered question does while the flow may still ask it
    /// again: after a wrong hash or value, or a cancel request that did not apply.
    fn holds(&self) -> bool {
        match &self.answer {
            None | Some(Line::Requested) => true,
            Some(Line::Text(_)) => {
                let once = matches!(
                    self.question.kind,
                    Kind::YesNo | Kind::Cancel | Kind::Finally
                );
                self.about == About::Flow && !once
            }
            Some(_) => false,
        }
    }
}

/// What the last look at the interrupted runs could not offer (D127), as shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotOffered {
    /// What could not be read.
    pub errors: Vec<String>,
    /// A run and why its recovery cannot be offered now.
    pub refused: Vec<(String, String)>,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) flows: BTreeMap<u64, Flow>,
    /// Oldest first. An answered one stays until its flow goes on ([`Open::holds`]).
    pub(crate) questions: Vec<Open>,
    /// The question the human answers now, by its id.
    pub(crate) active: Option<u64>,
    /// The runs whose recovery is offered; `None` until they were looked for.
    pub(crate) offers: Option<Vec<String>>,
    pub(crate) not_offered: NotOffered,
    /// The flows whose run is repaired, until its offer was looked for.
    pub(crate) unsettled: BTreeSet<u64>,
    /// The runs whose recovery was approved here and still runs: a look at the runs that began
    /// before the approval does not offer them again.
    pub(crate) recovering: BTreeSet<String>,
    /// The flow that has the terminal (D104).
    pub(crate) foreground: Option<u64>,
    pub(crate) chores: Vec<Chore>,
    pub(crate) closed: bool,
    /// Text that belongs to no flow, redacted.
    pub(crate) notes: String,
    /// Counts every change, for a client that draws.
    pub(crate) version: u64,
    next: u64,
}

impl State {
    pub(crate) fn add(&mut self, kind: FlowKind, store: ProjectStore) -> u64 {
        self.next += 1;
        let flow = Flow {
            kind,
            store,
            prepared: None,
            phase: Phase::Taken,
            finally: None,
            text: String::new(),
            view: None,
            scripts: Arc::default(),
            view_at: 0,
            cancel: None,
            at: None,
            refresh: None,
            whole: false,
            full: None,
            pressed: false,
            ended: None,
        };
        self.flows.insert(self.next, flow);
        self.next
    }

    /// Opens a question; it is the active one when no other is, or when the human just asked
    /// for it.
    pub(crate) fn open(&mut self, open: Open) {
        if self.active.is_none() || open.about != About::Flow {
            self.active = Some(open.question.id);
        }
        self.questions.push(open);
    }

    /// Opens a flow's own question. Asked again, it takes the place of the one before, and is
    /// the active one if that was.
    fn ask(&mut self, flow: u64, question: Question) {
        let same = |o: &Open| {
            let q = &o.question;
            let own = o.flow == flow && o.about == About::Flow;
            own && q.kind == question.kind && q.subject == question.subject
        };
        let Some(at) = self.questions.iter().position(same) else {
            self.settle(flow);
            self.open(Open {
                flow,
                question,
                about: About::Flow,
                hints: Vec::new(),
                answer: None,
            });
            return;
        };
        let before = self.questions[at].question.id;
        if self.active.is_none_or(|a| a == before) {
            self.active = Some(question.id);
        }
        self.questions[at].question = question;
        self.questions[at].answer = None;
    }

    /// `flow` goes on: the question it had an answer to is not asked again.
    fn settle(&mut self, flow: u64) {
        self.close(|o| o.flow == flow && o.about == About::Flow && o.answer.is_some());
    }

    /// Closes the questions that `gone` names. When the active one goes, the oldest is next.
    pub(crate) fn close(&mut self, gone: impl Fn(&Open) -> bool) {
        self.questions.retain(|o| !gone(o));
        let open = |id: u64| {
            let mut all = self.questions.iter();
            all.any(|o| o.question.id == id && o.holds())
        };
        if !self.active.is_some_and(open) {
            let mut waiting = self.questions.iter().filter(|o| o.answer.is_none());
            self.active = waiting.next().map(|o| o.question.id);
        }
    }

    /// `flow` no longer has the terminal.
    pub(crate) fn take_back(&mut self, flow: u64) {
        self.foreground.take_if(|f| *f == flow);
    }

    /// Closes the client's own questions about `flow`: what they ask is no longer true.
    pub(crate) fn withdraw_own(&mut self, flow: u64) {
        self.close(|o| o.flow == flow && o.about != About::Flow);
    }

    /// The same when its run or its finally step is another one now. Whether to cancel a whole refresh
    /// is still a question then.
    fn withdraw_place(&mut self, flow: u64) {
        let of_place = |a: &About| !matches!(a, About::Flow | About::Refresh);
        self.close(|o| o.flow == flow && of_place(&o.about));
    }

    /// What `open`'s flow said last under the document that covers its text: why the same is
    /// asked again.
    fn said(&self, open: &Open) -> Option<String> {
        let flow = self.flows.get(&open.flow)?;
        if open.about != About::Flow || flow.view.is_none() {
            return None;
        }
        let since = flow.text.get(flow.view_at..)?;
        since.lines().last().map(str::to_owned)
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        let waiting = self.questions.iter().filter(|o| o.answer.is_none());
        waiting
            .map(|o| Asked {
                flow: o.flow,
                question: o.question.clone(),
                about: o.about.clone(),
                hints: o.hints.iter().cloned().chain(self.said(o)).collect(),
                active: self.active == Some(o.question.id),
            })
            .collect()
    }
}

/// The client's terminal, lent to one tty step at a time (D113). Called from the step's flow.
pub trait Tty: Send + Sync {
    /// Waits until the terminal is free for `step`: raw, and off the client's own screen.
    fn enter(&self, step: &str);

    /// The step ended, with this rc when it has one. Does not wait.
    fn leave(&self, rc: Option<i32>);

    /// Writes the program's bytes as they are.
    fn write(&self, bytes: &[u8]);

    /// The keystrokes typed since the last call; never recorded (hard rule 7).
    fn keys(&self) -> Option<Vec<u8>>;
}

/// The shared state and its change signal.
#[derive(Default)]
pub(crate) struct Desk {
    state: Mutex<State>,
    changed: Condvar,
    looking: Mutex<()>,
    /// The client's terminal; without one a tty step runs unseen and gets no keys.
    pub(crate) tty: OnceLock<Arc<dyn Tty>>,
    /// Called by a look at the interrupted runs once it has read them.
    #[cfg(test)]
    pub(crate) read_runs: Mutex<Option<Box<dyn FnMut() + Send>>>,
    /// Called at every [`Point`].
    #[cfg(any(test, feature = "testing"))]
    pub(crate) at_point: Mutex<Option<AtPoint>>,
}

/// What a test does at a [`Point`].
#[cfg(any(test, feature = "testing"))]
pub(crate) type AtPoint = Arc<dyn Fn(Point) + Send + Sync>;

/// A place between two steps whose order matters, where a test can do something.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// A flow's question has its answer, or a cancel request ended the wait; the flow did not go on
    /// yet.
    Woken,
    /// The checks or the leftover files again: the human said yes.
    Answered,
    /// The same: the chore is reserved, and what it relies on was not looked for yet.
    Reserved,
    /// The leftover files: they still are the ones of the question, and nothing is deleted yet.
    Compared,
    /// The project switch: no run is unrepaired, and nothing is closed yet.
    Repaired,
}

impl Desk {
    /// Reads or changes the state. Never called with another lock held that a flow waits for.
    pub(crate) fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.lock();
        let out = f(&mut state);
        state.version += 1;
        drop(state);
        self.changed.notify_all();
        out
    }

    /// Reads the state without counting as a change.
    pub(crate) fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.lock())
    }

    /// The right to look for the runs to offer: one look at a time, so none writes a list that
    /// is older than the one that is there (D127).
    pub(crate) fn look(&self) -> MutexGuard<'_, ()> {
        self.looking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A flow is at `point`.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn reached(&self, point: Point) {
        // Called without the lock: a flow that a test holds here must not hold the others.
        let hook = self.at_point.lock();
        let hook = hook.unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(f) = hook {
            f(point);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A flow that panics here leaves whole values behind.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until something changed since `version`, or `limit` is over; the version now.
    pub(crate) fn wait(&self, version: u64, limit: Duration) -> u64 {
        let same = |s: &mut State| s.version == version;
        let waited = self.changed.wait_timeout_while(self.lock(), limit, same);
        waited.unwrap_or_else(PoisonError::into_inner).0.version
    }
}

/// The redaction rules of a flow's own copy of the definitions, and before it has one of the
/// copy last read. `None` for rules that do not compile.
pub(crate) struct Redactor {
    session: Arc<Session>,
    own: Option<Option<Rules>>,
    read: Option<(Arc<crate::ctx::Project>, Option<Rules>)>,
}

impl Redactor {
    pub(crate) fn new(session: Arc<Session>) -> Redactor {
        Redactor {
            session,
            own: None,
            read: None,
        }
    }

    fn rules(&mut self) -> Option<&mut Rules> {
        if let Some(own) = &mut self.own {
            return own.as_mut();
        }
        let project = self.session.project();
        let known = |(p, _): &(Arc<_>, _)| Arc::ptr_eq(p, &project);
        if !self.read.as_ref().is_some_and(known) {
            let rules = redact_rules(&project.config).ok();
            self.read = Some((project, rules));
        }
        self.read.as_mut().and_then(|(_, r)| r.as_mut())
    }

    /// `text` as it may be kept.
    pub(crate) fn text(&mut self, text: &str) -> String {
        match self.rules() {
            Some(rules) => rules.value(text),
            None => "[withheld: the redaction rules do not compile]\n".to_owned(),
        }
    }
}

/// A flow's human in the console: its questions go to the desk, its text is kept there.
pub(crate) struct Routed {
    desk: Arc<Desk>,
    flow: u64,
    redactor: Redactor,
    in_view: bool,
}

impl Routed {
    pub(crate) fn new(desk: Arc<Desk>, flow: u64, session: Arc<Session>) -> Routed {
        Routed {
            desk,
            flow,
            redactor: Redactor::new(session),
            in_view: false,
        }
    }

    fn change<T>(&self, f: impl FnOnce(&mut Flow) -> T) -> Option<T> {
        self.desk.with(|s| s.flows.get_mut(&self.flow).map(f))
    }

    /// The document goes into the text, where line mode leaves it on the screen: what was
    /// refused or declined can still be read.
    fn put_view_away(&mut self) {
        let taken = self.change(|f| {
            f.full = None;
            f.scripts = Arc::default();
            f.view.take()
        });
        let Some(view) = taken.flatten() else {
            return;
        };
        let view = self.redactor.text(&view);
        self.change(|f| f.text.insert_str(f.view_at, &view));
    }

    /// The flow ended with this message: what of it may be kept.
    pub(crate) fn end(&mut self, message: Option<&str>) -> Option<String> {
        self.put_view_away();
        message.map(|m| self.redactor.text(&ordo_exec::visible::text(m)))
    }

    /// The confirmed cancel, when the run is still where the human saw it; one for another
    /// place is dropped, and the flow's text says so (D107's rule for requests).
    fn confirmed(&mut self) -> bool {
        let taken = self.change(|f| {
            // Nothing of the refresh is approved yet: every question of it is declined.
            if f.whole && f.refresh.is_none() {
                return Some((true, None, None));
            }
            let cancel = f.cancel.take()?;
            let gone = cancel.run.filter(|r| f.at.as_ref() != Some(r));
            let fits = gone.is_none() && cancel.step == f.finally;
            Some((fits, gone, f.finally.clone()))
        });
        let Some(Some((fits, gone, now))) = taken else {
            return false;
        };
        if let Some(run) = gone {
            crate::out::note!(self, "ordo: the cancel is not applied: {run} has ended");
            return false;
        }
        if !fits {
            let at = now.map_or("past its finally step".into(), |s| {
                format!("now at its finally step {}", s.id)
            });
            crate::out::note!(self, "ordo: the cancel is not applied: the run is {at}");
        }
        fits
    }
}

impl Sink for Routed {
    /// Inside the document the script is kept as a region of it, so the console can colour and
    /// number its rows. Outside one it is text like any other.
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        if !self.in_view {
            return self.out(&script.shown());
        }
        let kept = self.change(|f| {
            let view = f.view.get_or_insert_default();
            let (shown, region) = script.region(view)?;
            view.push_str(&shown);
            Arc::make_mut(&mut f.scripts).push(region);
            Some(())
        });
        if kept.flatten().is_none() {
            self.out(&script.shown());
        }
    }

    fn out(&mut self, text: &str) {
        if self.in_view {
            self.change(|f| f.view.get_or_insert_default().push_str(text));
            return;
        }
        let text = self.redactor.text(text);
        self.change(|f| f.text.push_str(&text));
    }

    fn err(&mut self, text: &str) {
        self.out(text);
    }
}

impl Human for Routed {
    fn ask(&mut self, question: &Question, stop: &mut dyn FnMut() -> bool) -> Answer {
        if self.confirmed() {
            return question.answer(Line::Interrupt);
        }
        let (flow, id) = (self.flow, question.id);
        self.desk.with(|s| {
            if let Some(f) = s.flows.get_mut(&flow)
                && question.kind == Kind::RunHash
            {
                f.prepared.clone_from(&question.subject.run);
            }
            s.ask(flow, question.clone());
        });
        let given = |s: &State| {
            let open = s.questions.iter().find(|o| o.question.id == id);
            open.and_then(|o| o.answer.clone())
        };
        let mut version = 0;
        let line = loop {
            if let Some(line) = self.desk.read(given) {
                break line;
            }
            if stop() {
                break Line::Requested;
            }
            version = self.desk.wait(version, POLL);
        };
        #[cfg(any(test, feature = "testing"))]
        self.desk.reached(Point::Woken);
        self.desk.with(|s| {
            let mut all = s.questions.iter_mut();
            if let Some(open) = all.find(|o| o.question.id == id) {
                open.answer = Some(line.clone());
            }
            s.close(|o| o.question.id == id && !o.holds());
            // The human's own answer withdrew what was asked before it. What was asked since then
            // stays until it is answered (D158).
            if line == Line::Requested {
                s.withdraw_own(flow);
            }
        });
        question.answer(line)
    }

    fn interrupted(&mut self) -> Interrupt {
        let flow = self.flow;
        self.desk.with(|s| s.settle(flow));
        if self.confirmed() {
            return Interrupt::Confirmed;
        }
        match self.change(|f| std::mem::take(&mut f.pressed)) {
            Some(true) => Interrupt::Pressed,
            _ => Interrupt::No,
        }
    }

    /// D114: a step's live bytes are neither shown nor kept; its stored output is.
    fn live(&mut self, _: Stream, _text: &str) {
        #[cfg(test)]
        assert!(!_text.contains("PANIC-NOW"), "on purpose");
    }

    fn shares_terminal(&self) -> bool {
        true
    }

    fn has_terminal(&mut self) -> bool {
        self.desk.read(|s| s.foreground == Some(self.flow))
    }

    fn release_terminal(&mut self) {
        self.desk.with(|s| s.take_back(self.flow));
    }

    fn enter_passthrough(&mut self, step: &str) {
        if let Some(tty) = self.desk.tty.get() {
            tty.enter(step);
        }
    }

    fn leave_passthrough(&mut self, rc: Option<i32>) {
        if let Some(tty) = self.desk.tty.get() {
            tty.leave(rc);
        }
    }

    fn write_passthrough(&mut self, bytes: &[u8]) {
        if let Some(tty) = self.desk.tty.get() {
            tty.write(bytes);
        }
    }

    fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
        self.desk.tty.get()?.keys()
    }

    fn at_finally(&mut self, _: &str, step: Option<FinallyStep>) {
        let flow = self.flow;
        self.desk.with(|s| {
            s.settle(flow);
            let Some(f) = s.flows.get_mut(&flow) else {
                return;
            };
            if f.finally != step {
                f.finally = step;
                s.withdraw_place(flow);
            }
        });
    }

    fn at_run(&mut self, run: Option<&str>) {
        let flow = self.flow;
        self.desk.with(|s| {
            let Some(f) = s.flows.get_mut(&flow) else {
                return;
            };
            if f.at.as_deref() != run {
                f.at = run.map(str::to_owned);
                s.withdraw_place(flow);
            }
        });
    }

    fn refreshes(&mut self, document: &RefreshDocument) {
        self.change(|f| f.refresh = Some(document.clone()));
    }

    fn all_cancelled(&self) -> bool {
        let whole = |s: &State| s.flows.get(&self.flow).is_some_and(|f| f.whole);
        self.desk.read(whole)
    }

    fn in_full(&mut self, title: &str, text: &str) {
        self.change(|f| f.full = Some((title.to_owned(), text.to_owned())));
    }

    fn phase(&mut self, phase: Phase) {
        self.put_view_away();
        let flow = self.flow;
        self.desk.with(|s| {
            s.settle(flow);
            if phase == Phase::Repair {
                s.unsettled.insert(flow);
            }
            let Some(f) = s.flows.get_mut(&flow) else {
                return;
            };
            f.pressed = false;
            f.phase = phase;
            // Approved: the offer is no longer open, its recovery run runs.
            let recovers = match (&f.kind, &f.phase) {
                (FlowKind::Offer(run), Phase::Run) => Some(run.clone()),
                _ => None,
            };
            let Some(run) = recovers else {
                return;
            };
            if let Some(offers) = &mut s.offers {
                offers.retain(|r| *r != run);
            }
            s.recovering.insert(run);
        });
    }

    fn definitions(&mut self, config: &ProjectConfig) {
        self.redactor.own = Some(redact_rules(config).ok());
    }

    fn view(&mut self, on: bool) {
        self.in_view = on;
        if on {
            self.put_view_away();
            self.change(|f| f.view_at = f.text.len());
        }
    }
}
