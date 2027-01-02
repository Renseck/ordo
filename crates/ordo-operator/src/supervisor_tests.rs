//! Tests of [`crate::supervisor`] on real sessions, threads and steps.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ordo_store::cancel::{Request, SCHEMA};

use crate::desk::Point;
use crate::exit::Exit;
use crate::human::{Human, Interrupt, Kind, Line, Phase, Sink};
use crate::supervisor::{About, Asked, Cause, Chore, Ended, Supervisor};
use crate::testing::{Fixture, Stops};

/// One step that runs until the file `stop` exists, and a clean-up.
const LOOPS: &str = r#"schema = 1
id = "loops"
kind = "pipeline"
title = "loops"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = '''
echo LIVE-BYTES
while [ ! -e 'ROOT/stop' ]; do :; done
'''
  no_gates = "demo"
  timeout = "TIMEOUT"
[[finally]]
id = "tidy"
type = "run"
when = "offer"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

const FORM: &str = r#"schema = 1
id = "form"
kind = "pipeline"
title = "form"
[inputs.name]
type = "string"
pattern = "[a-z]+"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
"#;

/// Its flow panics while the step runs ([`crate::desk::Routed`]).
const FAILS: &str = r#"schema = 1
id = "fails"
kind = "pipeline"
title = "fails"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "echo PANIC-NOW; while :; do :; done"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

struct Console {
    f: Fixture,
    s: Supervisor,
}

impl Console {
    fn new(tag: &str) -> Option<Console> {
        let f = Fixture::new(tag)?;
        let loops = LOOPS.replace("ROOT", &f.slashes(&f.root));
        f.put("pipelines/loops.toml", &loops.replace("TIMEOUT", "60s"));
        f.put("pipelines/form.toml", FORM);
        f.put("pipelines/fails.toml", FAILS);
        let s = Supervisor::new(Arc::new(f.session()));
        Some(Console { f, s })
    }

    /// Makes the repo a git repository with one commit, checked by the executor.
    fn git_tree(&self) -> std::path::PathBuf {
        let repo = self.f.root.join("repo");
        let tree = format!("git = \"git\"\nworkdir = '{}'\n", self.f.slashes(&repo));
        self.f
            .edit("routed = false\n", &format!("routed = false\n{tree}"));
        self.f.commit();
        repo
    }

    fn queue(&self, n: u8, script: &str) -> String {
        self.f.queue(n, script)
    }

    /// Waits until `f` gives something.
    fn until<T>(&self, what: &str, f: impl Fn(&Supervisor) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        let mut version = 0;
        loop {
            if let Some(x) = f(&self.s) {
                return x;
            }
            assert!(Instant::now() < end, "no {what}: {:?}", self.s.flows());
            version = self.s.wait(version, Duration::from_millis(50));
        }
    }

    fn question(&self, flow: u64, own: bool) -> Asked {
        self.until("question", |s| {
            let mut all = s.questions().into_iter();
            all.find(|a| a.flow == flow && (a.about == About::Flow) == own)
        })
    }

    fn say(&self, flow: u64, own: bool, text: &str) {
        let asked = self.question(flow, own);
        let line = Line::Text(text.to_owned());
        self.s
            .answer(&asked, line)
            .unwrap_or_else(|f| panic!("{}", f.message));
    }

    /// Types the hash of the document that `flow` shows.
    fn approve(&self, flow: u64) {
        let asked = self.question(flow, true);
        assert_eq!(asked.question.kind, Kind::RunHash);
        let sha = asked.question.subject.sha256.unwrap_or_default();
        let view = self.s.view(flow).unwrap_or_default();
        assert!(view.contains(&format!("document sha256: {sha}")), "{view}");
        self.say(flow, true, &sha[..8]);
    }

    fn end(&self, flow: u64) -> Ended {
        self.until("end", |s| {
            let mut all = s.flows().into_iter();
            all.find(|f| f.id == flow).and_then(|f| f.ended)
        })
    }

    /// Starts `loops`, approves it and waits until its step runs.
    fn loops(&self) -> u64 {
        let flow = ok(self.s.start("loops", &[]));
        self.approve(flow);
        self.until("running step", |s| {
            let at = |f: &crate::supervisor::FlowView| {
                f.id == flow && matches!(f.phase, Phase::Step { .. })
            };
            s.flows().iter().any(at).then_some(())
        });
        flow
    }

    fn run(&self, flow: u64) -> String {
        let run = self.s.flows().into_iter().find(|f| f.id == flow);
        run.and_then(|f| f.run).unwrap_or_else(|| panic!("no run"))
    }

    fn record(&self, flow: u64) -> ordo_model::record::RunRecord {
        let record = self.f.store().read_record(&self.run(flow));
        record.ok().flatten().unwrap_or_else(|| panic!("no record"))
    }
}

fn ok<T>(r: Result<T, crate::exit::Fail>) -> T {
    r.unwrap_or_else(|f| panic!("{}", f.message))
}

fn why<T>(r: Result<T, crate::exit::Fail>) -> String {
    r.err().map(|f| f.message).unwrap_or_default()
}

#[test]
fn questions_wait_oldest_first_and_an_answer_reaches_only_its_own_d102() {
    let Some(c) = Console::new("two") else {
        return;
    };
    c.s.find_offers();
    let (one, two) = (c.queue(1, "echo one"), c.queue(2, "echo two"));
    let a = ok(c.s.take(&one));
    let first = c.question(a, true);
    let b = ok(c.s.take(&two));
    let second = c.question(b, true);
    let active: Vec<_> = c.s.questions().iter().map(|q| (q.flow, q.active)).collect();
    assert_eq!(active, [(a, true), (b, false)]);
    assert!(why(c.s.take(&one)).contains("open already"));

    // The hash of the other document, then an answer to a question that is gone.
    let other = second.question.subject.sha256.clone().unwrap_or_default();
    ok(c.s.answer(&first, Line::Text(other[..8].to_owned())));
    let again = c.until("the question again", |s| {
        let mut all = s.questions().into_iter();
        all.find(|q| q.flow == a && q.question.id != first.question.id)
    });
    assert!(c.s.view(a).is_some(), "the document is still there");
    // It kept its place, and the prompt line did not go to the other run.
    let active: Vec<_> = c.s.questions().iter().map(|q| (q.flow, q.active)).collect();
    assert_eq!(active, [(a, true), (b, false)]);
    assert!(why(c.s.answer(&first, Line::Text("n".into()))).contains("withdrawn"));
    let mut forged = again.clone();
    forged.question.subject = second.question.subject.clone();
    assert!(
        c.s.answer(&forged, Line::Text(other[..8].to_owned()))
            .is_err()
    );

    c.s.activate(second.question.id);
    assert!(c.s.questions().iter().any(|q| q.flow == b && q.active));
    // Asked again while another one is active, it does not take the prompt line.
    ok(c.s.answer(&again, Line::Text("0000".into())));
    c.until("the question once more", |s| {
        let mut all = s.questions().into_iter();
        all.find(|q| q.flow == a && q.question.id != again.question.id)
    });
    let active: Vec<_> = c.s.questions().iter().map(|q| (q.flow, q.active)).collect();
    assert_eq!(active, [(a, false), (b, true)]);
    c.approve(b);
    assert_eq!(c.end(b).exit, Exit::Ok);
    assert!(c.s.questions().iter().all(|q| q.flow == a && q.active));
    c.say(a, true, "n");
    assert_eq!(c.end(a).exit, Exit::Rejected);
    assert_eq!(c.s.close(), Ok(()));
}

#[test]
fn a_cancel_question_does_not_hold_up_the_run_and_a_yes_cancels_it() {
    let Some(c) = Console::new("cancel") else {
        return;
    };
    c.s.find_offers();
    let flow = c.loops();
    ok(c.s.cancel(flow));
    let asked = c.question(flow, false);
    assert!(asked.active);
    assert_eq!(
        asked.question.prompt,
        format!("cancel the run {}? [y/N] ", c.run(flow))
    );
    // Asked once; anything but yes keeps the run.
    ok(c.s.cancel(flow));
    assert_eq!(c.s.questions().len(), 1);
    c.say(flow, false, "");
    assert!(c.s.questions().is_empty());
    ok(c.s.cancel(flow));
    c.say(flow, false, "y");
    // D66: the clean-up is offered; a cancel meant for the run is not one for that step.
    let offer = c.question(flow, true);
    assert_eq!(offer.question.kind, Kind::Finally);
    ok(c.s.cancel(flow));
    let step = c.question(flow, false);
    assert!(
        step.question
            .prompt
            .contains("was already cancelled; cancel its finally step tidy"),
        "{}",
        step.question.prompt
    );
    assert_eq!(step.hints, ["finally phase: remaining steps are offered"]);
    c.say(flow, false, "n");
    c.say(flow, true, "y");
    assert_eq!(c.end(flow).exit, Exit::Cancelled);
    assert_eq!(c.record(flow).finally.len(), 1);
    assert!(why(c.s.cancel(flow)).contains("has ended"));

    // D114, D136: the headers are kept, the step's live bytes are not.
    let text = c.s.text(flow);
    assert!(text.contains("--- step 1 main"), "{text}");
    // The step's text, in the document, does name them.
    assert!(!text.contains("\nLIVE-BYTES"), "{text}");
}

#[test]
fn a_step_that_ends_withdraws_the_cancel_question_and_its_timeout_goes_on() {
    let Some(c) = Console::new("timeout") else {
        return;
    };
    let loops = LOOPS.replace("ROOT", &c.f.slashes(&c.f.root));
    c.f.put("pipelines/loops.toml", &loops.replace("TIMEOUT", "2s"));
    c.s.find_offers();
    let flow = c.loops();
    ok(c.s.cancel(flow));
    let stale = c.question(flow, false);
    // Nobody answers: the step still times out, and the run goes on to its clean-up.
    let offer = c.question(flow, true);
    assert_eq!(offer.question.kind, Kind::Finally);
    assert!(why(c.s.answer(&stale, Line::Text("y".into()))).contains("withdrawn"));
    c.say(flow, true, "y");
    assert_eq!(c.end(flow).exit, Exit::Failed);
    assert_eq!(c.record(flow).cancel, None);
}

/// A block that runs until it is cancelled, taken and with its hash asked.
fn asks_its_hash(c: &Console, n: u8) -> (u64, String) {
    let sub = c.queue(n, "PATH=/usr/bin:/bin:$PATH; while :; do sleep 0.2; done");
    let flow = ok(c.s.take(&sub));
    c.question(flow, true);
    (flow, sub)
}

#[test]
fn a_cancel_after_the_right_hash_is_asked_until_it_is_answered_d158() {
    let Some(c) = Console::new("after-hash") else {
        return;
    };
    c.s.find_offers();
    // The answer comes while the run goes on, or before the flow took the hash.
    for (n, late) in [(1, true), (2, false)] {
        let (flow, _) = asks_its_hash(&c, n);
        let stops = Stops::at_answers(&c.s);
        c.approve(flow);
        stops.wait(Point::Woken);
        ok(c.s.cancel(flow));
        let asked = c.question(flow, false);
        let prompt = format!("cancel the run {}? [y/N] ", c.run(flow));
        assert_eq!(asked.question.prompt, prompt);
        if late {
            stops.go_on();
            c.until("running step", |s| {
                let all = s.flows();
                let f = all.iter().find(|f| f.id == flow)?;
                matches!(f.phase, Phase::Step { .. }).then_some(())
            });
            assert_eq!(c.question(flow, false), asked, "it stays");
        }
        c.say(flow, false, "y");
        drop(stops);
        assert_eq!(c.end(flow).exit, Exit::Cancelled);
        assert!(c.record(flow).cancel.is_some());
    }
}

#[test]
fn an_answer_withdraws_what_was_asked_before_it_d158() {
    let Some(c) = Console::new("before-hash") else {
        return;
    };
    c.s.find_offers();
    let (flow, _) = asks_its_hash(&c, 1);
    ok(c.s.cancel(flow));
    let leave = c.question(flow, false);
    let stops = Stops::at_answers(&c.s);
    c.approve(flow);
    stops.wait(Point::Woken);
    assert!(why(c.s.answer(&leave, Line::Text("y".into()))).contains("withdrawn"));
    ok(c.s.cancel(flow));
    c.say(flow, false, "y");
    drop(stops);
    assert_eq!(c.end(flow).exit, Exit::Cancelled);
}

#[test]
fn a_cancel_request_withdraws_the_question_whether_to_leave_d158() {
    let Some(c) = Console::new("leave-request") else {
        return;
    };
    c.s.find_offers();
    let (flow, sub) = asks_its_hash(&c, 1);
    ok(c.s.cancel(flow));
    let leave = c.question(flow, false);
    assert!(
        leave
            .question
            .prompt
            .starts_with("leave without approving?")
    );
    let stops = Stops::at_answers(&c.s);
    let ask = |step| {
        let asked = Request {
            step,
            ..request(&sub)
        };
        let written = c.f.store().request_cancel(&asked);
        written.unwrap_or_else(|e| panic!("{e}"));
    };
    // One that does not apply here: the flow asks for the hash again, so it did not just end.
    ask(Some(ordo_store::cancel::FinallyStep {
        n: 2,
        id: "tidy".into(),
    }));
    stops.wait(Point::Woken);
    assert_eq!(c.question(flow, false), leave, "the flow did not go on yet");
    stops.go_on();
    c.until("the hash alone", |s| {
        let all = s.questions();
        let [only] = all.as_slice() else {
            return None;
        };
        (only.about == About::Flow && only.active).then_some(())
    });
    assert!(why(c.s.answer(&leave, Line::Text("y".into()))).contains("withdrawn"));
    drop(stops);
    ask(None);
    assert_eq!(c.end(flow).exit, Exit::Rejected);
}

#[test]
fn a_confirmed_cancel_counts_only_where_the_run_was_then() {
    let Some(c) = Console::new("place") else {
        return;
    };
    let session = Arc::new(c.f.session_on("other-state"));
    let desk = Arc::new(crate::desk::Desk::default());
    let kind = crate::supervisor::FlowKind::Start("x".into());
    let id = desk.with(|s| s.add(kind, c.f.store().noting()));
    let mut human = crate::desk::Routed::new(Arc::clone(&desk), id, session);
    let tidy = ordo_store::cancel::FinallyStep {
        n: 2,
        id: "tidy".into(),
    };
    let set = |cancel| {
        desk.with(|s| {
            if let Some(f) = s.flows.get_mut(&id) {
                f.cancel = Some(crate::desk::Cancel {
                    run: None,
                    step: cancel,
                });
            }
        });
    };
    let text = || desk.read(|s| s.flows[&id].text.clone());
    set(None);
    assert_eq!(human.interrupted(), Interrupt::Confirmed);
    assert_eq!(human.interrupted(), Interrupt::No);
    set(None);
    human.at_finally("r", Some(tidy.clone()));
    assert_eq!(human.interrupted(), Interrupt::No);
    assert!(
        text().contains("now at its finally step tidy"),
        "{}",
        text()
    );
    set(Some(tidy));
    assert_eq!(human.interrupted(), Interrupt::Confirmed);
    // Ctrl-C at a blackout wait goes to the flow, and is gone when the wait is over.
    human.phase(Phase::Blackout);
    desk.with(|s| s.flows.values_mut().for_each(|f| f.pressed = true));
    assert_eq!(human.interrupted(), Interrupt::Pressed);
    desk.with(|s| s.flows.values_mut().for_each(|f| f.pressed = true));
    human.phase(Phase::Run);
    assert_eq!(human.interrupted(), Interrupt::No);
}

#[test]
fn a_close_names_everything_that_is_open_d135() {
    let Some(c) = Console::new("close") else {
        return;
    };
    c.s.find_offers();
    let causes = || c.s.close().err().unwrap_or_default();
    let sub = c.queue(1, "true");
    let taken = ok(c.s.take(&sub));
    c.question(taken, true);
    let form = ok(c.s.start("form", &[]));
    c.question(form, true);
    let runs = c.loops();
    let want = [
        Cause::Take(sub),
        Cause::Form("form".into()),
        Cause::Run(c.run(runs)),
    ];
    assert_eq!(causes(), want);
    let busy = ok(c.s.busy(Chore::LeftoverRetry));
    assert!(causes().contains(&Cause::LeftoverRetry));
    drop(busy);
    let busy = ok(c.s.busy(Chore::Check));
    assert!(causes().contains(&Cause::Check));
    drop(busy);

    // Ctrl-C in the approval view asks D105's question first.
    ok(c.s.cancel(taken));
    let leave = c.question(taken, false);
    assert!(
        leave
            .question
            .prompt
            .starts_with("leave without approving?")
    );
    c.say(taken, false, "");
    assert!(causes().len() == 3, "still open");
    ok(c.s.cancel(taken));
    c.say(taken, false, "y");
    assert_eq!(c.end(taken).exit, Exit::Rejected);
    let asked = c.question(form, true);
    ok(c.s.answer(&asked, Line::Interrupt));
    assert_eq!(c.end(form).exit, Exit::Rejected);
    std::fs::write(c.f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.end(runs).exit, Exit::Ok);
    // A release waits for its answer: it does not happen, and holds up nothing.
    let release = ok(c.s.release(&c.run(runs)));
    c.question(release, true);
    assert_eq!(c.s.close(), Ok(()));
    assert_eq!(c.record(runs).release, None);
    assert!(why(c.s.take("s-x")).contains("closing"));
    assert!(c.s.busy(Chore::Check).is_err());
    c.s.reopen();
    assert!(c.s.busy(Chore::Check).is_ok());
}

/// An interrupted run of `loops` that ran nothing, as a crash leaves it.
fn interrupted(c: &Console) -> String {
    let flow = c.loops();
    let run = c.run(flow);
    ok(c.s.cancel(flow));
    c.say(flow, false, "y");
    c.say(flow, true, "n");
    c.end(flow);
    // The same run without its end, then crash recovery.
    c.f.cut_off(&run);
    let session = c.s.session();
    let recovered = crate::runs::recover(session.store(), &session.project().config);
    recovered.unwrap_or_else(|e| panic!("{e}"));
    run
}

#[test]
fn an_open_recovery_offer_refuses_takes_and_starts_until_it_is_answered_d127() {
    let Some(c) = Console::new("offers") else {
        return;
    };
    let sub = c.queue(1, "true");
    assert!(why(c.s.take(&sub)).contains("not looked for"));
    c.s.find_offers();
    assert!(c.s.offers().is_empty());
    let run = interrupted(&c);
    c.s.find_offers();
    assert_eq!(c.s.offers(), std::slice::from_ref(&run));
    assert!(why(c.s.take(&sub)).contains(&run));
    assert!(why(c.s.start("form", &[])).contains(&run));

    // Left, it stays; so it does when the console closes.
    let flow = ok(c.s.open_offer(&run));
    c.question(flow, true);
    c.s.leave_offer(flow);
    assert_eq!(c.end(flow).exit, Exit::Ok);
    assert_eq!(c.s.offers(), std::slice::from_ref(&run));
    let flow = ok(c.s.open_offer(&run));
    c.question(flow, true);
    assert_eq!(c.s.close(), Ok(()));
    c.s.reopen();
    assert_eq!(c.s.offers(), std::slice::from_ref(&run));
    let runs = c.f.store().runs().unwrap_or_default();
    assert_eq!(
        runs,
        std::slice::from_ref(&run),
        "leaving an offer writes nothing"
    );

    // Approved, it is open no more, and its run is no obstacle.
    let flow = ok(c.s.open_offer(&run));
    c.approve(flow);
    c.until("no offer", |s| s.offers().is_empty().then_some(()));
    let next = ok(c.s.take(&sub));
    assert_eq!(c.end(flow).exit, Exit::Ok);
    assert!(c.s.offers().is_empty());
    let asked = c.question(next, true);
    let left = why(c.s.answer(&asked, Line::Left));
    assert!(left.contains("only the view of a recovery offer"), "{left}");
    c.approve(next);
    assert_eq!(c.end(next).exit, Exit::Ok);
}

#[test]
fn a_look_at_the_runs_never_overwrites_a_newer_one_and_takes_wait_for_it_d127() {
    let Some(c) = Console::new("looks") else {
        return;
    };
    c.s.find_offers();
    let sub = c.queue(1, "true");
    // Every look stops once it has read the runs, until it is let go.
    let (reads, read) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    c.s.when_runs_are_read(move || {
        let _ = reads.send(());
        let _ = wait.recv_timeout(Duration::from_secs(20));
    });
    let limit = Duration::from_secs(20);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| c.s.find_offers());
        read.recv_timeout(limit).unwrap_or_else(|e| panic!("{e}"));
        // The first look saw no interrupted run. Now one fails and is repaired.
        let flow = ok(c.s.start("fails", &[]));
        c.approve(flow);
        let run = c.until("the end of the run", |s| {
            let run = s.flows().into_iter().find(|f| f.id == flow)?.run?;
            let events = c.f.store().events(&run).ok()?;
            events.iter().any(|e| e.ev == "ended").then_some(run)
        });
        let refused = |what: &str| {
            assert!(why(c.s.take(&sub)).contains(what));
            assert!(why(c.s.start("form", &[])).contains(what));
        };
        refused("is looked for");
        go.send(()).unwrap_or_else(|e| panic!("{e}"));
        first.join().unwrap_or_else(|_| panic!("the first look"));
        // The second look read the runs after it, and is not done.
        read.recv_timeout(limit).unwrap_or_else(|e| panic!("{e}"));
        assert!(c.s.offers().is_empty());
        refused("is looked for");
        go.send(()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(c.end(flow).exit, Exit::Interrupted);
        assert_eq!(c.s.offers(), std::slice::from_ref(&run));
        refused(&run);
    });
}

#[test]
fn a_look_that_panics_is_told_and_drops_no_known_offer_d127() {
    let Some(c) = Console::new("look-panics") else {
        return;
    };
    c.s.find_offers();
    let run = interrupted(&c);
    c.s.find_offers();
    c.s.when_runs_are_read(|| panic!("on purpose"));
    c.s.find_offers();
    c.s.find_offers();
    assert_eq!(c.s.offers(), std::slice::from_ref(&run));
    let errors = c.s.not_offered().errors;
    assert_eq!(errors, ["the recovery offers: panic: on purpose"]);
    assert_eq!(c.s.notes().matches("on purpose").count(), 1, "told once");
}

#[test]
fn an_offer_that_cannot_be_prepared_refuses_nothing_and_can_be_tried_again_d127() {
    let Some(c) = Console::new("not-offered") else {
        return;
    };
    c.s.find_offers();
    let run = interrupted(&c);
    let path = c.f.store().run_dir(&run).join("approval.json");
    let doc = std::fs::read(&path).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&path, "{}").unwrap_or_else(|e| panic!("{e}"));
    c.s.find_offers();
    assert!(c.s.offers().is_empty());
    let refused = c.s.not_offered().refused;
    assert!(matches!(refused.as_slice(), [(r, why)] if *r == run && why.contains("no recovery")));
    let sub = c.queue(1, "true");
    let taken = ok(c.s.take(&sub));
    c.say(taken, true, "n");
    c.end(taken);

    // Tried again it still fails, and once what was wrong is gone it is an open offer.
    let flow = ok(c.s.open_offer(&run));
    assert_eq!(c.end(flow).exit, Exit::State);
    assert_eq!(c.s.not_offered().refused.len(), 1);
    std::fs::write(&path, doc).unwrap_or_else(|e| panic!("{e}"));
    let flow = ok(c.s.open_offer(&run));
    c.question(flow, true);
    assert_eq!(c.s.offers(), std::slice::from_ref(&run));
    assert!(c.s.not_offered().refused.is_empty());
    assert!(why(c.s.start("form", &[])).contains(&run));
    c.say(flow, true, "n");
    assert_eq!(c.end(flow).exit, Exit::Rejected);
    assert!(c.s.offers().is_empty(), "declined");
}

#[test]
fn a_document_that_was_declined_or_refused_stays_in_the_text_d136() {
    let Some(c) = Console::new("declined") else {
        return;
    };
    c.git_tree();
    c.f.edit(
        "[policy.approval]",
        "[[policy.redact]]\nname = \"token\"\npattern = \"tok-[a-z]+\"\n[policy.approval]",
    );
    c.f.edit(
        "[policy.adhoc]\ndirty = \"flag\"",
        "[policy.adhoc]\ndirty = \"refuse\"",
    );
    c.s.find_offers();
    // The edits made the tree dirty: refused after its document was shown.
    let sub = c.queue(1, "echo tok-abc");
    let refused = ok(c.s.take(&sub));
    let end = c.end(refused);
    assert_eq!(end.exit, Exit::Policy);
    let text = c.s.text(refused);
    assert!(text.contains("echo [REDACTED:token]"), "{text}");
    assert!(text.contains("document sha256: "), "{text}");
    assert_eq!(c.s.view(refused), None);

    c.f.edit("dirty = \"refuse\"\n[[", "dirty = \"flag\"\n[[");
    let sub = c.queue(2, "echo tok-def");
    let declined = ok(c.s.take(&sub));
    c.say(declined, true, "zz");
    c.say(declined, true, "n");
    c.end(declined);
    let text = c.s.text(declined);
    let at = |what: &str| {
        text.find(what)
            .unwrap_or_else(|| panic!("no {what}: {text}"))
    };
    assert!(at("echo [REDACTED:token]") < at("not the document's hash"));
    assert!(at("not the document's hash") < at("declined: "));
    assert!(!text.contains("tok-def"), "{text}");
}

/// Queues a tty block, takes and approves it, and waits until it waits for the terminal.
fn at_terminal(c: &Console, n: u8, lock: &str) -> (u64, String) {
    let id = format!("s-20260101T00000{n}Z-00aa");
    let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "typed",
        "executor": "sh", "script": "echo TYPED", "no_gates": "demo", "tty": true,
        "locks": [lock] });
    let queued = c.f.store().enqueue(&id, block.to_string().as_bytes());
    queued.unwrap_or_else(|e| panic!("{e}"));
    let flow = ok(c.s.take(&id));
    c.approve(flow);
    waits(c, flow);
    (flow, c.run(flow))
}

fn waits(c: &Console, flow: u64) {
    c.until("terminal wait", |s| {
        let at = |f: &crate::supervisor::FlowView| {
            f.id == flow && matches!(f.phase, Phase::Terminal { .. })
        };
        s.flows().iter().any(at).then_some(())
    });
}

#[test]
fn one_tty_step_at_a_time_has_the_terminal_and_the_others_wait_unspawned_d104() {
    let Some(c) = Console::new("terminal") else {
        return;
    };
    c.s.find_offers();
    let (a, run_a) = at_terminal(&c, 1, "host:a");
    let (b, run_b) = at_terminal(&c, 2, "host:b");
    // Nothing of the step exists, its locks are held, and `wait` names what the human must do.
    for (run, lock) in [(&run_a, "host:a"), (&run_b, "host:b")] {
        let store = c.f.store();
        let seen = ok(ordo_store::view::seen(&store, run));
        assert_eq!(seen.state, ordo_model::record::RunState::WaitingHuman);
        assert_eq!(seen.next.as_deref(), Some("terminal block"));
        assert!(!c.f.events(run).iter().any(|e| e == "step-started"));
        assert!(!c.f.free(lock));
    }
    let files = std::fs::read_dir(c.f.root.join("handoff")).map_or(0, Iterator::count);
    assert_eq!(files, 0, "no hand-off file");
    // A pipe step of another run goes on meanwhile, and has no use for the terminal.
    let sub = c.queue(3, "echo piped");
    let piped = ok(c.s.take(&sub));
    c.approve(piped);
    assert_eq!(c.end(piped).exit, Exit::Ok);
    assert!(why(c.s.give_terminal(piped)).contains("no step of it waits"));

    // What a cancel question asks is no longer so once the step has the terminal.
    ok(c.s.cancel(a));
    c.question(a, false);
    ok(c.s.give_terminal(a));
    assert!(c.s.questions().is_empty());
    assert_eq!(c.end(a).exit, Exit::Ok);
    assert_eq!(c.s.foreground(), None);
    let out = c.f.events(&run_a);
    let at = |ev: &str| out.iter().position(|e| e == ev);
    assert!(at("terminal-granted") < at("step-started"), "{out:?}");

    // A cancel of the run, and one requested by an agent's `ordo cancel`, end the wait.
    ok(c.s.cancel(b));
    c.say(b, false, "y");
    assert_eq!(c.end(b).exit, Exit::Cancelled);
    assert!(!c.f.events(&run_b).iter().any(|e| e == "step-started"));
    let (d, run_d) = at_terminal(&c, 4, "host:d");
    let asked = c.f.store().request_cancel(&request(&run_d));
    asked.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.end(d).exit, Exit::Cancelled);
    assert!(c.f.free("host:d"));
}

#[test]
fn trees_that_move_during_the_terminal_wait_fail_the_step_and_free_the_terminal_d123() {
    let Some(c) = Console::new("moved") else {
        return;
    };
    let repo = c.git_tree();
    c.s.find_offers();
    let (flow, run) = at_terminal(&c, 1, "host:a");
    std::fs::write(repo.join("new.txt"), "x").unwrap_or_else(|e| panic!("{e}"));
    ok(c.s.give_terminal(flow));
    assert_eq!(c.end(flow).exit, Exit::Failed);
    assert_eq!(c.record(flow).reason.as_deref(), Some("tree-changed"));
    assert_eq!(c.s.foreground(), None);
    assert!(!c.f.events(&run).iter().any(|e| e == "step-started"));
}

fn request(id: &str) -> Request {
    Request {
        schema: SCHEMA,
        id: id.to_owned(),
        at: crate::runs::now(),
        by: "someone".into(),
        pid: 1,
        tty: None,
        step: None,
    }
}

#[test]
fn the_repeated_sweep_leaves_the_requests_of_live_runs_to_them_d107() {
    let Some(c) = Console::new("sweep") else {
        return;
    };
    c.s.find_offers();
    let store = c.f.store();
    let gone = "r-20200101T000000Z-0000";
    // An open approval: the submission is this console's before the run exists.
    let sub = c.queue(1, "true");
    let flow = ok(c.s.take(&sub));
    c.question(flow, true);
    for id in [gone, sub.as_str()] {
        store
            .request_cancel(&request(id))
            .unwrap_or_else(|e| panic!("{e}"));
        c.s.sweep();
    }
    assert_eq!(c.end(flow).exit, Exit::Rejected);
    let cancelled = c.record(flow).cancel.and_then(|c| c.requester);
    assert_eq!(cancelled.map(|r| r.by).as_deref(), Some("someone"));
    let notes = c.s.notes();
    assert!(notes.contains(gone), "{notes}");
    assert!(!notes.contains(&sub), "{notes}");
}

#[test]
fn what_a_flow_writes_is_redacted_before_it_is_kept() {
    let Some(f) = Fixture::new("redact") else {
        return;
    };
    f.edit(
        "[policy.approval]",
        "[[policy.redact]]\nname = \"token\"\npattern = \"tok-[a-z]+\"\n[policy.approval]",
    );
    let session = Arc::new(f.session());
    let desk = Arc::new(crate::desk::Desk::default());
    let kind = crate::supervisor::FlowKind::Prune;
    let id = desk.with(|s| s.add(kind, f.store().noting()));
    let mut human = crate::desk::Routed::new(Arc::clone(&desk), id, Arc::clone(&session));
    human.err("ordo: tok-abc failed\n");
    human.live(ordo_exec::stream::Stream::Out, "live");
    // The document is shown as it is: it is what gets approved.
    human.view(true);
    human.out("step text: tok-abc\n");
    human.view(false);
    let (text, view) = desk.read(|s| (s.flows[&id].text.clone(), s.flows[&id].view.clone()));
    assert!(
        !text.contains("tok-abc") && !text.contains("live"),
        "{text}"
    );
    assert!(text.contains("failed"), "{text}");
    assert_eq!(view.as_deref(), Some("step text: tok-abc\n"));

    // A flow that has its own copy of the definitions keeps its rules (D129): the rule is gone
    // from the project since, and what it writes is still redacted.
    human.definitions(&session.project().config);
    f.edit("tok-[a-z]+", "other");
    ok(session.read_definitions());
    human.phase(Phase::Run);
    human.err("ordo: tok-def failed\n");
    let text = desk.read(|s| s.flows[&id].text.clone());
    assert!(!text.contains("tok-"), "{text}");
    assert_eq!(text.matches("[REDACTED:token]").count(), 3, "{text}");
    let last = human.end(Some("tok-ghi"));
    assert_eq!(last.as_deref(), Some("[REDACTED:token]"));
}

/// The text of the pieces of a region, line by line.
fn pieces(region: &crate::human::Region) -> String {
    let line = |l: &Vec<ordo_exec::syntax::Piece>| l.iter().map(|p| p.text.as_str()).collect();
    let lines: Vec<String> = region.lines.iter().map(line).collect();
    lines.join("\n") + "\n"
}

#[test]
fn a_script_in_a_document_is_a_region_of_it_and_goes_with_it_d210() {
    use crate::human::ScriptText;
    use ordo_exec::syntax::Kind as Syntax;
    let Some(f) = Fixture::new("region") else {
        return;
    };
    let session = Arc::new(f.session());
    let desk = Arc::new(crate::desk::Desk::default());
    let kind = crate::supervisor::FlowKind::Prune;
    let id = desk.with(|s| s.add(kind, f.store().noting()));
    let mut human = crate::desk::Routed::new(Arc::clone(&desk), id, Arc::clone(&session));
    // The document and its scripts, as the supervisor reads them.
    let document = || {
        let flow =
            |s: &crate::desk::State| (s.flows[&id].view.clone(), s.flows[&id].scripts.clone());
        desk.read(flow)
    };
    let text = "a='1'\n# --- step script ---\necho \"x\ty\" # c\n";
    let script = ScriptText::step(ordo_model::Dialect::Sh, text);
    // Outside a document it is text like any other, and there is no document.
    human.script(&script);
    assert_eq!(document(), (None, Arc::default()));
    let kept = desk.read(|s| s.flows[&id].text.clone());
    assert!(kept.contains("# --- step script ---"), "{kept}");

    human.view(true);
    human.out("step text:\n");
    human.script(&script);
    // A script that does not begin a line has no rows of its own: it is text.
    human.out("not a line: ");
    human.script(&script);
    human.out("the end\n");
    human.view(false);
    let (view, scripts) = document();
    let shown = ordo_exec::visible::text(text);
    let whole = format!("step text:\n{shown}not a line: {shown}the end\n");
    assert_eq!(view.as_deref(), Some(whole.as_str()));
    let [region] = &scripts[..] else {
        panic!("{scripts:?}");
    };
    // The region is the script, as the document has it, and its pieces are that text.
    assert_eq!(&whole[region.at.clone()], shown);
    assert_eq!(pieces(region), shown);
    assert_eq!(region.numbered_from, 2);
    let kinds: Vec<Syntax> = region.lines[2].iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [
            Syntax::Plain,
            Syntax::String,
            Syntax::Plain,
            Syntax::Comment
        ]
    );

    // The document goes into the text, and its regions go with it.
    human.view(true);
    assert_eq!(document(), (None, Arc::default()));
    human.out("another\n");
    human.view(false);
    assert_eq!(document(), (Some("another\n".to_owned()), Arc::default()));
    let kept = desk.read(|s| s.flows[&id].text.clone());
    assert_eq!(kept.matches("the end").count(), 1, "{kept}");
}

/// The approval documents that the flows make say where their scripts are: the step text of a
/// block, and every step text of a pipeline.
#[test]
fn the_approval_documents_have_their_step_texts_as_regions_d210() {
    let Some(c) = Console::new("regions") else {
        return;
    };
    c.s.find_offers();
    let sub = c.queue(1, "echo one # the block");
    let block = ok(c.s.take(&sub));
    c.question(block, true);
    let document = c.s.document(block).unwrap_or_default();
    let [region] = &document.scripts[..] else {
        panic!("{:?}", document.scripts);
    };
    let script = &document.text[region.at.clone()];
    assert!(script.starts_with("export ORDO_RUN_ID="), "{script}");
    assert!(script.ends_with("echo one # the block\n"), "{script}");
    assert_eq!(region.lines.len(), region.numbered_from + 1);
    assert_eq!(pieces(region), script);
    let before = &document.text[..region.at.start];
    assert!(before.ends_with(&format!("step text:\n{}\n", "-".repeat(72))));

    // `loops` has a step and a finally step.
    let pipeline = ok(c.s.start("loops", &[]));
    c.question(pipeline, true);
    let document = c.s.document(pipeline).unwrap_or_default();
    let scripts: Vec<&str> = document
        .scripts
        .iter()
        .map(|r| &document.text[r.at.clone()])
        .collect();
    assert_eq!(scripts.len(), 2, "{}", document.text);
    assert!(scripts[0].ends_with("done\n") && scripts[0].contains("echo LIVE-BYTES"));
    assert!(scripts[1].ends_with("echo tidied\n"));
    for region in document.scripts.iter() {
        let first = &region.lines[region.numbered_from];
        assert!(region.numbered_from > 3 && !first.is_empty());
    }
}

/// Only what the code that prints the document calls a script is one (D210): a context or a
/// script that has the words and the rule of a step text makes no region and moves no number.
#[test]
fn a_text_that_looks_like_a_step_text_is_no_region_d210() {
    let Some(c) = Console::new("forged") else {
        return;
    };
    c.s.find_offers();
    let rule = "-".repeat(72);
    let forged = format!("step text:\n{rule}\n# --- step script ---\necho 'forged'\n");
    let script = format!("echo real\n# --- step script ---\necho '{rule}'\necho 'step text:'");
    let id = "s-20260101T000001Z-00aa";
    let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "block",
        "executor": "sh", "script": script, "context": forged, "no_gates": "demo" });
    assert!(
        c.f.store()
            .enqueue(id, block.to_string().as_bytes())
            .is_ok()
    );
    let flow = ok(c.s.take(id));
    c.question(flow, true);
    let document = c.s.document(flow).unwrap_or_default();
    assert!(document.text.contains("echo 'forged'"), "{}", document.text);
    let [region] = &document.scripts[..] else {
        panic!("{:?}", document.scripts);
    };
    let text = &document.text[region.at.clone()];
    assert!(!text.contains("echo 'forged'"), "{text}");
    assert!(text.ends_with("echo 'step text:'\n"), "{text}");
    // Line 1 is the one behind the separator of the preamble, not behind the script's own.
    assert_eq!(region.lines.len(), region.numbered_from + 4);
    let line = |n: usize| -> String {
        let pieces = region.lines[region.numbered_from + n].iter();
        pieces.map(|p| p.text.as_str()).collect()
    };
    assert_eq!(line(0), "echo real");
    assert_eq!(line(1), "# --- step script ---");
}

/// PR_SET_PDEATHSIG follows the thread that spawned the step, not the process (D102): the step
/// survives the thread that took the entry.
#[cfg(target_os = "linux")]
#[test]
fn the_thread_that_spawns_a_step_lives_until_the_step_is_reaped() {
    let Some(c) = Console::new("thread") else {
        return;
    };
    c.s.find_offers();
    let sub = c.queue(
        1,
        "i=0; while [ $i -lt 300000 ]; do i=$((i+1)); done; echo done",
    );
    let flow = std::thread::scope(|s| {
        let taker = s.spawn(|| {
            let flow = ok(c.s.take(&sub));
            c.approve(flow);
            flow
        });
        taker.join().unwrap_or_else(|_| panic!("the taker"))
    });
    assert_eq!(c.end(flow).exit, Exit::Ok);
    assert_eq!(c.record(flow).steps[0].rc, Some(0));
}

/// A console whose executor has a check that tells how often it ran, from a ref, so that it runs.
fn with_a_check(tag: &str) -> Option<Console> {
    let c = Console::new(tag)?;
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)?;
    let (sh, ran) = (c.f.slashes(&sh), c.f.slashes(&c.f.root.join("ran")));
    let check =
        format!("check = ['{sh}', \"-c\", \"echo x >> '{ran}'\"]\ncheck_timeout = \"20s\"\n");
    c.f.edit("routed = false\n", &format!("routed = false\n{check}"));
    c.f.edit(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    c.f.commit();
    ok(c.s.session().read_definitions());
    ok(c.s.start_up());
    Some(c)
}

fn checks_ran(c: &Console) -> usize {
    let ran = std::fs::read_to_string(c.f.root.join("ran"));
    ran.unwrap_or_default().lines().count()
}

#[test]
fn what_starts_before_the_checks_are_reserved_refuses_them_d111() {
    let Some(c) = with_a_check("check-late") else {
        return;
    };
    assert_eq!(checks_ran(&c), 1, "the start sequence ran it");
    let stops = Stops::at_chores(&c.s);
    let check = ok(c.s.check_again());
    c.say(check, true, "y");
    stops.wait(Point::Answered);
    let sub = c.queue(1, "true");
    let taken = ok(c.s.take(&sub));
    stops.go_on();
    stops.wait(Point::Reserved);
    stops.go_on();
    let end = c.end(check);
    assert_eq!(end.exit, Exit::State);
    let why = end.message.unwrap_or_default();
    assert!(
        why.contains("under way and may use one of these executors: sh"),
        "{why}"
    );
    assert_eq!(checks_ran(&c), 1);
    // The refusal gave the reservation back.
    let next = c.queue(2, "true");
    let next = ok(c.s.take(&next));
    for flow in [taken, next] {
        c.approve(flow);
        assert_eq!(c.end(flow).exit, Exit::Ok);
    }
}

#[test]
fn nothing_with_an_approval_starts_while_the_checks_are_reserved_d111() {
    let Some(c) = with_a_check("check-first") else {
        return;
    };
    assert_eq!(checks_ran(&c), 1, "the start sequence ran it");
    let stops = Stops::at_chores(&c.s);
    let check = ok(c.s.check_again());
    c.say(check, true, "y");
    stops.wait(Point::Answered);
    stops.go_on();
    stops.wait(Point::Reserved);
    let sub = c.queue(1, "true");
    for refused in [
        c.s.take(&sub),
        c.s.start("form", &[]),
        c.s.open_offer("r-x"),
    ] {
        let why = why(refused);
        assert!(why.contains("the executor checks run; try again"), "{why}");
    }
    stops.go_on();
    assert_eq!(c.end(check).exit, Exit::Ok);
    assert_eq!(checks_ran(&c), 2);
    let taken = ok(c.s.take(&sub));
    c.approve(taken);
    assert_eq!(c.end(taken).exit, Exit::Ok);
}

/// A pipeline with a sensitive file.
const SECRET: &str = "schema = 1\nid = \"secret\"\nkind = \"pipeline\"\ntitle = \"a secret file\"\n\
    [[stages]]\nid = \"only\"\n[[stages.steps]]\nid = \"make\"\ntype = \"run\"\nexecutor = \"sh\"\n\
    script = 'echo x > \"$ORDO_ARTIFACT_KEY\"'\nno_gates = \"demo\"\n\
    produces = [{ name = \"key\", path = \"key.bin\", sensitive = true }]\n";

/// Runs `secret`, and has its sensitive file as one that could not be deleted.
fn leftover(c: &Console) -> std::path::PathBuf {
    let flow = ok(c.s.start("secret", &[]));
    c.approve(flow);
    assert_eq!(c.end(flow).exit, Exit::Ok);
    let run = c.run(flow);
    let file = c.f.root.join("art").join(&run).join("key.bin");
    assert!(!file.exists(), "the run deletes it");
    std::fs::write(&file, "x").unwrap_or_else(|e| panic!("{e}"));
    let failed = serde_json::json!({ "n": 1, "name": "key", "deleted": false,
        "detail": "PermissionDenied" });
    let event = crate::runs::event("artifact-deleted", Instant::now(), failed);
    let store = c.f.store();
    store
        .append_event(&run, &event)
        .unwrap_or_else(|e| panic!("{e}"));
    file
}

fn with_leftover(tag: &str) -> Option<(Console, std::path::PathBuf)> {
    let c = Console::new(tag)?;
    c.f.put("pipelines/secret.toml", SECRET);
    ok(c.s.start_up());
    let file = leftover(&c);
    Some((c, file))
}

#[test]
fn a_file_that_is_left_after_the_answer_refuses_the_retry_d112() {
    let Some((c, first)) = with_leftover("left-late") else {
        return;
    };
    let stops = Stops::at_chores(&c.s);
    let retry = ok(c.s.retry_leftovers());
    c.say(retry, true, "y");
    stops.wait(Point::Answered);
    let second = leftover(&c);
    stops.go_on();
    // Reserved first, and only then looked: what came until here is seen.
    stops.wait(Point::Reserved);
    stops.go_on();
    let end = c.end(retry);
    assert_eq!(end.exit, Exit::State);
    let why = end.message.unwrap_or_default();
    assert!(
        why.contains("changed since the question; nothing was tried"),
        "{why}"
    );
    assert!(first.exists() && second.exists());
    // The refusal gave the reservation back.
    let again = ok(c.s.retry_leftovers());
    c.say(again, true, "y");
    for point in [Point::Answered, Point::Reserved, Point::Compared] {
        stops.wait(point);
        stops.go_on();
    }
    assert_eq!(c.end(again).exit, Exit::Ok);
    assert!(!first.exists() && !second.exists());
}

#[test]
fn the_retry_deletes_the_files_of_its_question_only_d112() {
    let Some((c, first)) = with_leftover("left-only") else {
        return;
    };
    let stops = Stops::at_chores(&c.s);
    let retry = ok(c.s.retry_leftovers());
    c.say(retry, true, "y");
    for point in [Point::Answered, Point::Reserved] {
        stops.wait(point);
        stops.go_on();
    }
    stops.wait(Point::Compared);
    let second = leftover(&c);
    stops.go_on();
    assert_eq!(c.end(retry).exit, Exit::Ok);
    assert!(!first.exists());
    assert!(second.exists(), "nobody was asked about it");
}

/// A console with an executor check and the probe `watch`, whose step runs until `stop` exists.
fn with_a_probe(tag: &str) -> Option<Console> {
    let c = with_a_check(tag)?;
    let stop = c.f.slashes(&c.f.root.join("stop"));
    let text = format!(
        "schema = 1\nid = \"watch\"\nkind = \"probe\"\ntitle = \"watch\"\nstale_after = \"1h\"\n\
         [[stages]]\nid = \"only\"\n[[stages.steps]]\nid = \"look\"\ntype = \"run\"\n\
         executor = \"sh\"\ntimeout = \"1m\"\nno_gates = \"demo\"\n\
         script = \"while [ ! -e '{stop}' ]; do :; done\"\n"
    );
    c.f.put("pipelines/watch.toml", &text);
    c.f.commit();
    Some(c)
}

/// Types the hash of the refresh document that `flow` shows.
fn approve_refresh(c: &Console, flow: u64) {
    let asked = c.question(flow, true);
    assert_eq!(
        (asked.question.kind, &asked.question.subject.run),
        (Kind::RunHash, &None)
    );
    let sha = asked.question.subject.sha256.unwrap_or_default();
    let view = c.s.view(flow).unwrap_or_default();
    assert!(
        view.contains(&format!("refresh document sha256: {sha}")),
        "{view}"
    );
    c.say(flow, true, &sha[..8]);
}

#[test]
fn a_refresh_and_the_executor_checks_refuse_each_other_between_every_step_d111() {
    let Some(c) = with_a_probe("check-refresh") else {
        return;
    };
    assert_eq!(checks_ran(&c), 1, "the start sequence ran it");
    let stops = Stops::at_chores(&c.s);
    // The refresh is there before the checks are reserved: they look once more, and give way.
    let check = ok(c.s.check_again());
    c.say(check, true, "y");
    stops.wait(Point::Answered);
    let refresh = ok(c.s.refresh(&[]));
    stops.go_on();
    stops.wait(Point::Reserved);
    stops.go_on();
    let end = c.end(check);
    assert_eq!(end.exit, Exit::State);
    let message = end.message.unwrap_or_default();
    assert!(message.contains("the refresh is under way"), "{message}");

    // From the choice of the probes until the last run ended.
    let refused = |what: &str| {
        let end = c.end(ok(c.s.check_again()));
        assert_eq!(end.exit, Exit::State, "{what}");
    };
    c.question(refresh, true);
    refused("at the question");
    assert_eq!(why(c.s.refresh(&[])), "it is open already");
    assert_eq!(c.s.close(), Err(vec![Cause::Refresh]));
    approve_refresh(&c, refresh);
    c.until("running step", |s| {
        let at = |f: &crate::supervisor::FlowView| matches!(f.phase, Phase::Step { .. });
        s.flows().iter().any(at).then_some(())
    });
    refused("while a run is at its step");
    assert_eq!(c.s.close(), Err(vec![Cause::Run(c.run(refresh))]));
    std::fs::write(c.f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.end(refresh).exit, Exit::Ok);
    assert_eq!(checks_ran(&c), 1);

    // The checks are reserved first: no refresh begins until they ended.
    let check = ok(c.s.check_again());
    c.say(check, true, "y");
    stops.wait(Point::Answered);
    stops.go_on();
    stops.wait(Point::Reserved);
    let message = why(c.s.refresh(&[]));
    assert!(message.contains("the executor checks run"), "{message}");
    stops.go_on();
    assert_eq!(c.end(check).exit, Exit::Ok);
    assert_eq!(checks_ran(&c), 2);
    let refresh = ok(c.s.refresh(&[]));
    approve_refresh(&c, refresh);
    assert_eq!(c.end(refresh).exit, Exit::Ok);
}

#[test]
fn an_open_recovery_offer_refuses_a_refresh_d157() {
    let Some(f) = Fixture::new("offer-refresh") else {
        return;
    };
    let run = f.crashed();
    let s = Supervisor::new(Arc::new(f.session()));
    assert!(why(s.refresh(&[])).contains("were not looked for yet"));
    ok(s.start_up());
    assert_eq!(s.offers(), std::slice::from_ref(&run));
    let message = why(s.refresh(&[]));
    assert!(
        message.contains(&format!("answer the recovery offer first: {run}")),
        "{message}"
    );
}

#[test]
fn a_cancel_before_the_first_run_of_a_refresh_is_for_all_of_it_d152() {
    let Some(c) = with_a_probe("refresh-gap") else {
        return;
    };
    c.s.find_offers();
    // The answer comes before the flow took the hash, or while the run goes on.
    for late in [false, true] {
        let refresh = ok(c.s.refresh(&[]));
        c.question(refresh, true);
        let stops = Stops::at_answers(&c.s);
        approve_refresh(&c, refresh);
        stops.wait(Point::Woken);
        ok(c.s.cancel(refresh));
        let asked = c.question(refresh, false);
        assert_eq!(asked.about, About::Refresh);
        assert_eq!(asked.question.prompt, "cancel the whole refresh? [y/N] ");
        if late {
            stops.go_on();
            c.until("running step", |s| {
                let all = s.flows();
                let f = all.iter().find(|f| f.id == refresh)?;
                matches!(f.phase, Phase::Step { .. }).then_some(())
            });
            assert_eq!(c.question(refresh, false), asked, "it stays");
        }
        c.say(refresh, false, "y");
        drop(stops);
        assert_eq!(c.end(refresh).exit, Exit::Cancelled);
        let doc = c.s.refreshed(refresh);
        let doc = doc.unwrap_or_else(|| panic!("it was approved"));
        let record = c.f.store().read_record(&doc.runs[0].run);
        let record = record.unwrap_or_else(|e| panic!("{e}"));
        assert!(record.is_some_and(|r| r.cancel.is_some()));
    }
}
