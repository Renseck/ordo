//! The console's flows (D102; spec 11.5, 17.2, 17.5): each on a thread of its own over one
//! [`Session`], one question at a time for the human, the oldest first. What an answer means is
//! decided by the flow, as in line mode (D100); this decides which flows may start, what refuses
//! a close, and it asks the two questions that are not a flow's own: whether to cancel a run,
//! and whether to leave an approval view.
//!
//! A flow's thread spawns the processes of its run and waits for them, so it lives until each is
//! reaped: on Linux a step dies with the thread that spawned it.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ordo_model::ProjectConfig;
use ordo_model::facts::Leftover;
use ordo_model::project::Executor;
use ordo_model::refresh::RefreshDocument;
use ordo_store::ProjectStore;
use ordo_store::cancel::FinallyStep;

use crate::approve;
use crate::ctx::Source;
#[cfg(any(test, feature = "testing"))]
use crate::desk::Point;
use crate::desk::{Cancel, Desk, Flow, Open, Redactor, Routed, State};
use crate::driver::internal;

pub use crate::admission::HeldLock;
pub use crate::desk::{NotOffered, Tty};
use crate::echeck::snapshot;
pub use crate::echeck::{CheckResult, Checked};
use crate::exit::{CmdResult, Exit, Fail};
use crate::failure::message;
use crate::human::{Document, Human, Kind, Line, Phase, Question, Sink, Subject, question, yes};
use crate::out::say;
use crate::requests::{Attended, cancel_in_refresh, cancel_question};
use crate::rrun::{Offer, refused};
use crate::session::Session;
use crate::view::ViewFile;

/// What a flow is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowKind {
    /// `ordo approve <sub-id>`.
    Take(String),
    /// `ordo start <pipeline>`.
    Start(String),
    /// The recovery of this interrupted run.
    Offer(String),
    /// `ordo refresh`, of whichever probes: one at a time (D157).
    Refresh,
    /// `ordo release <run>`.
    Release(String),
    /// `ordo dismiss <name>`.
    Dismiss(String),
    /// `ordo prune`.
    Prune,
    /// The executor checks once more (D111).
    Check,
    /// The deletion of leftover sensitive files once more (D112).
    Leftovers,
    /// Writing `console.toml` (D108).
    Save,
}

impl std::fmt::Display for FlowKind {
    /// The command line that does the same, where there is one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlowKind::Take(sub) => write!(f, "approve {sub}"),
            FlowKind::Start(id) => write!(f, "start {id}"),
            FlowKind::Offer(run) => write!(f, "recovery {run}"),
            FlowKind::Refresh => write!(f, "refresh"),
            FlowKind::Release(run) => write!(f, "release {run}"),
            FlowKind::Dismiss(name) => write!(f, "dismiss {name}"),
            FlowKind::Prune => write!(f, "prune"),
            FlowKind::Check => write!(f, "executor checks"),
            FlowKind::Leftovers => write!(f, "leftover deletion"),
            FlowKind::Save => write!(f, "save console.toml"),
        }
    }
}

/// Whose question it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// The flow's own.
    Flow,
    /// Whether to cancel its run, or this finally step of it.
    Cancel(Option<FinallyStep>),
    /// Whether to leave the approval view that asks the question with this id (D105).
    Leave(u64),
    /// Whether to cancel the whole of a refresh, while none of its runs has its turn (D152).
    Refresh,
}

/// An open question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The flow it belongs to.
    pub flow: u64,
    /// The question; its subject names the run.
    pub question: Question,
    /// Whose question it is.
    pub about: About,
    /// What else the human should know before the answer.
    pub hints: Vec<String>,
    /// Whether it is the one the prompt line shows.
    pub active: bool,
}

/// How a flow ended: what line mode would have exited with, and said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The exit code.
    pub exit: Exit,
    /// The error, redacted.
    pub message: Option<String>,
}

/// One flow, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowView {
    /// Its number in this console.
    pub id: u64,
    /// What it is for.
    pub kind: FlowKind,
    /// Its run, once it has one or prepares one; of a refresh the one whose turn it is.
    pub run: Option<String>,
    /// The runs of a refresh that was approved, in the order they run.
    pub runs: Vec<String>,
    /// Every run it put on disk, in order. In a refresh also the run of a values command, whatever
    /// became of its probe.
    pub made: Vec<String>,
    /// Where it is.
    pub phase: Phase,
    /// How it ended, when it did.
    pub ended: Option<Ended>,
}

/// Work of the console outside a flow that a close must not cut off (D135).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chore {
    /// The executor checks run.
    Check,
    /// Leftover sensitive files are deleted.
    LeftoverRetry,
}

/// What refuses a close or a project switch (spec 11.5, D135).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// This entry is taken, and its run not approved or declined yet.
    Take(String),
    /// This pipeline's start is not approved or declined yet.
    Start(String),
    /// A refresh is not approved or declined yet.
    Refresh,
    /// The input form of this take or start is open.
    Form(String),
    /// A choices command of this take or start is offered or runs.
    Choices(String),
    /// This run is running, blocked or waiting for the human.
    Run(String),
    /// An executor check runs.
    Check,
    /// Leftover sensitive files are being deleted.
    LeftoverRetry,
    /// A prune is open.
    Prune,
    /// This run failed and could not be repaired: a process of it may still run. It refuses a
    /// switch only (D128): a close ends the console, and with it what is left.
    Unrepaired(String),
}

impl std::fmt::Display for Cause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cause::Take(sub) => write!(f, "{sub} is taken and not answered"),
            Cause::Start(id) => write!(f, "the start of {id} is not answered"),
            Cause::Refresh => write!(f, "a refresh is not answered"),
            Cause::Form(what) => write!(f, "the input form of {what} is open"),
            Cause::Choices(what) => write!(f, "a choices command of {what} is open"),
            Cause::Run(run) => write!(f, "run {run} has not ended; cancel it first"),
            Cause::Check => write!(f, "an executor check runs"),
            Cause::LeftoverRetry => write!(f, "leftover sensitive files are being deleted"),
            Cause::Prune => write!(f, "a prune is open"),
            Cause::Unrepaired(run) => write!(
                f,
                "run {run} is not repaired: closing the console ends what is left of it, and the next start repairs it"
            ),
        }
    }
}

/// The console's flows.
pub struct Supervisor {
    session: Arc<Session>,
    desk: Arc<Desk>,
    threads: Mutex<BTreeMap<u64, JoinHandle<()>>>,
    /// The last look at the interrupted runs that the human asked for.
    look: Mutex<Option<JoinHandle<()>>>,
}

/// What a step of the start sequence shows goes to the notes.
struct Notes<'a>(&'a Supervisor);

impl Sink for Notes<'_> {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        for line in text.lines() {
            self.0.note(line);
        }
    }

    fn err(&mut self, text: &str) {
        self.out(text);
    }
}

/// While this lives, a [`Chore`] is under way.
pub struct Busy {
    desk: Arc<Desk>,
    chore: Chore,
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.desk.with(|s| {
            if let Some(i) = s.chores.iter().position(|c| *c == self.chore) {
                s.chores.remove(i);
            }
        });
    }
}

impl Supervisor {
    /// Over a session that lives on after a failure ([`crate::failure::OnFailure::Repair`]).
    /// Nothing can be taken or started before [`Supervisor::find_offers`].
    pub fn new(session: Arc<Session>) -> Supervisor {
        Supervisor {
            session,
            desk: Arc::default(),
            threads: Mutex::default(),
            look: Mutex::default(),
        }
    }

    /// The session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The start sequence (spec 17.5), in line mode's order: crash recovery with its deletions,
    /// the cancel requests nobody took, the executor checks, the recovery offers. What each did
    /// is in the notes. An error is one that line mode does not start with either.
    pub fn start_up(&self) -> Result<(), Fail> {
        let head = |what: &str| self.note(&format!("-- {what} --"));
        head("crash recovery");
        let busy = self.busy(Chore::LeftoverRetry)?;
        let recovered = self.session.recover()?;
        drop(busy);
        let swept = self.session.sweep();
        for line in recovered.iter().chain(&swept) {
            self.note(line);
        }
        if recovered.is_empty() && swept.is_empty() {
            self.note("nothing to recover");
        }
        head("executor checks");
        let busy = self.busy(Chore::Check)?;
        self.session.check_executors(&mut Notes(self));
        drop(busy);
        head("recovery offers");
        self.find_offers();
        let n = self.offers().len();
        self.note(&match n {
            0 => "none is offered".to_owned(),
            n => format!("{n} to answer in 1 Needs you, before anything is taken or started"),
        });
        Ok(())
    }

    /// Looks for the interrupted runs to offer (D127) and prepares each once to see whether it
    /// can be offered. One that cannot refuses nothing, and neither does what could not be read:
    /// both are in [`Supervisor::not_offered`], and in the notes.
    pub fn find_offers(&self) {
        find_offers(&self.session, &self.desk);
    }

    /// The same on a thread of its own, because the human wants what could not be read tried
    /// again. Refused while the one before is under way.
    pub fn look_again(&self) -> Result<(), Fail> {
        let mut look = self.look.lock().unwrap_or_else(PoisonError::into_inner);
        if self.desk.read(|s| s.closed) {
            return Err(closing());
        }
        if look.as_ref().is_some_and(|t| !t.is_finished()) {
            return Err(Fail::new(
                Exit::State,
                "the interrupted runs are looked for already",
            ));
        }
        let (session, desk) = (Arc::clone(&self.session), Arc::clone(&self.desk));
        let thread = std::thread::Builder::new().name("look".into());
        let thread = thread.spawn(move || find_offers(&session, &desk));
        let thread = thread.map_err(|e| Fail::new(Exit::Internal, format!("thread: {e}")))?;
        *look = Some(thread);
        Ok(())
    }

    /// `f` is called by every look at the interrupted runs, once it has read them.
    #[cfg(test)]
    pub(crate) fn when_runs_are_read(&self, f: impl FnMut() + Send + 'static) {
        let mut hook = self.desk.read_runs.lock();
        *hook.as_deref_mut().unwrap_or_else(|_| panic!("the hook")) = Some(Box::new(f));
    }

    /// `f` is called at every [`Point`] that a flow reaches, on that flow's thread.
    #[cfg(any(test, feature = "testing"))]
    pub fn when_reached(&self, f: impl Fn(Point) + Send + Sync + 'static) {
        let hook = self.desk.at_point.lock();
        *hook.unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(f));
    }

    /// The runs whose recovery is offered, oldest first.
    pub fn offers(&self) -> Vec<String> {
        self.desk.read(|s| s.offers.clone().unwrap_or_default())
    }

    /// What the last look could not offer. [`Supervisor::open_offer`] tries such a run again.
    pub fn not_offered(&self) -> NotOffered {
        self.desk.read(|s| s.not_offered.clone())
    }

    /// Takes the queued entry `sub`.
    pub fn take(&self, sub: &str) -> Result<u64, Fail> {
        let id = sub.to_owned();
        self.launch(FlowKind::Take(id.clone()), move |s, store, human| {
            approve::take(s, store, &id, human)
        })
    }

    /// Starts pipeline `pipeline` with these inputs.
    pub fn start(&self, pipeline: &str, pairs: &[String]) -> Result<u64, Fail> {
        let (id, pairs) = (pipeline.to_owned(), pairs.to_vec());
        self.launch(FlowKind::Start(id.clone()), move |s, store, human| {
            approve::start_run(s, store, &id, &pairs, human)
        })
    }

    /// Refreshes `probes`, or every probe. From here until its last run ended the executor checks do
    /// not run again: it is an open flow, which they look for once they are reserved (D111).
    pub fn refresh(&self, probes: &[String]) -> Result<u64, Fail> {
        let probes = probes.to_vec();
        self.launch(FlowKind::Refresh, move |s, store, human| {
            crate::refresh::flow::run(s, store, &probes, human)
        })
    }

    /// Opens the recovery offer of `run`, prepared again now.
    pub fn open_offer(&self, run: &str) -> Result<u64, Fail> {
        let (id, desk) = (run.to_owned(), Arc::clone(&self.desk));
        self.launch(FlowKind::Offer(id.clone()), move |s, store, human| {
            let gone = |why: &str| Err(Fail::new(Exit::State, why.to_owned()));
            let candidates = s.candidates();
            let Some(of) = candidates.found.iter().find(|c| c.run == id) else {
                return gone(&format!("{id}: no recovery is offered any more"));
            };
            match s.prepare_offer(of) {
                Offer::Ready(offer) => {
                    // One that could not be prepared before is an open offer from now on.
                    desk.with(|s| offered(s, &id));
                    s.answer_in(store, &offer, human)
                }
                Offer::Nothing => gone(&format!("{id}: every finally step already ran")),
                Offer::Refused(why) => gone(&why),
            }
        })
    }

    /// Releases the record of `run`.
    pub fn release(&self, run: &str) -> Result<u64, Fail> {
        let id = run.to_owned();
        self.launch(FlowKind::Release(id.clone()), move |s, _, human| {
            s.release(&id, human)
        })
    }

    /// Dismisses the obligation `name`.
    pub fn dismiss(&self, name: &str) -> Result<u64, Fail> {
        let id = name.to_owned();
        self.launch(FlowKind::Dismiss(id.clone()), move |s, _, human| {
            s.dismiss(&id, human)
        })
    }

    /// Offers the runs past `[retention]` for deletion.
    pub fn prune(&self) -> Result<u64, Fail> {
        self.launch(FlowKind::Prune, |s, _, human| s.prune(human))
    }

    /// Runs the executor checks again once the human says so (D111). Refused while a run that is
    /// under way uses one of the executors, and while that is not known; from the answer until the
    /// checks ended nothing that has an approval can start.
    pub fn check_again(&self) -> Result<u64, Fail> {
        let desk = Arc::clone(&self.desk);
        self.launch(FlowKind::Check, move |s, _, human| {
            let project = s.read_definitions()?;
            human.definitions(&project.config);
            let executors = project.config.executors.iter();
            let names = executors.filter(|(_, e)| e.check.is_some());
            let names: Vec<&str> = names.map(|(name, _)| name.as_str()).collect();
            if names.is_empty() {
                say!(human, "no executor declares a check");
                return Ok(Exit::Ok);
            }
            if matches!(project.source, Source::Worktree) {
                say!(
                    human,
                    "definitions from the working tree: no check runs (D33)"
                );
                return Ok(Exit::Ok);
            }
            free(&desk, s.store(), &names)?;
            let prompt = format!("run the check of {} again? [y/N] ", names.join(", "));
            if !yes(human, &Subject::none(), &prompt) {
                say!(human, "no check was run");
                return Ok(Exit::Ok);
            }
            #[cfg(test)]
            desk.reached(Point::Answered);
            // First nothing that uses a check can start any more, then what started since the
            // question was asked is looked for.
            let _busy = busy(&desk, Chore::Check)?;
            #[cfg(test)]
            desk.reached(Point::Reserved);
            free(&desk, s.store(), &names)?;
            s.checks.again(&project, s.store(), human);
            Ok(Exit::Ok)
        })
    }

    /// Tries to delete every sensitive file that is left again, once the human says so (D112). Refused
    /// while one is of a run that is under way here: that run deletes its own.
    pub fn retry_leftovers(&self) -> Result<u64, Fail> {
        let desk = Arc::clone(&self.desk);
        self.launch(FlowKind::Leftovers, move |s, _, human| {
            let files = left(&desk, s.store(), human)?;
            if files.is_empty() {
                say!(human, "no sensitive file is known to be left");
                return Ok(Exit::Ok);
            }
            let n = files.len();
            let prompt = format!("retry deleting {n} sensitive files now? [y/N] ");
            if !yes(human, &Subject::none(), &prompt) {
                say!(human, "nothing was tried");
                return Ok(Exit::Ok);
            }
            #[cfg(test)]
            desk.reached(Point::Answered);
            let _busy = busy(&desk, Chore::LeftoverRetry)?;
            #[cfg(test)]
            desk.reached(Point::Reserved);
            // The question was about these files, and no others.
            if left(&desk, s.store(), &mut Quietly)? != files {
                let why = "the files that are left changed since the question; nothing was tried";
                return Err(Fail::new(Exit::State, why));
            }
            #[cfg(test)]
            desk.reached(Point::Compared);
            let report = crate::recovery::retry_these(s.store(), &files);
            for line in report.map_err(internal("the leftover files"))? {
                say!(human, "{line}");
            }
            Ok(Exit::Ok)
        })
    }

    /// Writes the view defaults to `console.toml` once the human said so after the diff (D108).
    /// The file as it is then goes into `saved`.
    pub fn save_view(
        &self,
        file: ViewFile,
        saved: Arc<Mutex<Option<ViewFile>>>,
    ) -> Result<u64, Fail> {
        self.launch(FlowKind::Save, move |_, _, human| {
            let Some(path) = &file.path else {
                let why = "the environment names no place for console.toml";
                return Err(Fail::new(Exit::State, why));
            };
            let path = path.display();
            say!(human, "{path}, as it would be (- goes, + comes):");
            for line in file.diff().lines() {
                say!(human, "{line}");
            }
            if !yes(human, &Subject::none(), &format!("write {path}? [y/N] ")) {
                say!(human, "nothing was written");
                return Ok(Exit::Ok);
            }
            let now = file.save()?;
            *saved.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
            say!(human, "wrote {path}");
            Ok(Exit::Ok)
        })
    }

    /// What this console knows of each executor's check, with these definitions.
    pub fn checked(&self, config: &ProjectConfig, source: &Source) -> Vec<(String, Checked)> {
        let known = |e| self.session.checks.known(config, source, e);
        let all = config.executors.iter();
        all.map(|(name, e)| (name.clone(), known(e))).collect()
    }

    /// The locks that the runs of this console hold (O13).
    pub fn locks(&self) -> Vec<HeldLock> {
        self.session.table.held()
    }

    /// Each executor as an approval document has it.
    pub fn snapshots(&self, config: &ProjectConfig) -> Vec<Snapshot> {
        let mut redactor = Redactor::new(Arc::clone(&self.session));
        let mut one = |(name, e): (&String, &Executor)| {
            let (table, sha256) = snapshot(e)?;
            let table = serde_json::to_string_pretty(&table).unwrap_or_default();
            Some(Snapshot {
                executor: name.clone(),
                sha256,
                table: redactor.text(&table),
            })
        };
        config.executors.iter().filter_map(&mut one).collect()
    }

    fn launch(
        &self,
        kind: FlowKind,
        work: impl FnOnce(&Session, &ProjectStore, &mut Attended<Routed>) -> CmdResult + Send + 'static,
    ) -> Result<u64, Fail> {
        let store = self.session.store().noting();
        // Refused or added in one step: nothing starts between the look and the entry.
        let id = self.desk.with(|s| {
            refusal(s, &kind).map_or_else(|| Ok(s.add(kind.clone(), store.clone())), Err)
        })?;
        let (session, desk) = (Arc::clone(&self.session), Arc::clone(&self.desk));
        let run = move || {
            let routed = Routed::new(Arc::clone(&desk), id, Arc::clone(&session));
            let mut human = Attended::new(routed, session.store().clone());
            // Ctrl-C is a key in the console, never the end of it.
            let _held = crate::interrupts::hold();
            let work = |store: &ProjectStore, human: &mut _| work(&session, store, human);
            let end = catch_unwind(AssertUnwindSafe(|| {
                session.flow_in(&store, &mut human, work)
            }));
            let end = end.unwrap_or_else(|_| Err(Fail::new(Exit::Internal, "the flow panicked")));
            finish(&session, &desk, id, &kind, end, human.client());
        };
        let thread = std::thread::Builder::new()
            .name(format!("flow-{id}"))
            .spawn(run);
        match thread {
            Ok(t) => {
                self.threads().insert(id, t);
                Ok(id)
            }
            Err(e) => {
                self.desk.with(|s| s.flows.remove(&id));
                Err(Fail::new(Exit::Internal, format!("thread: {e}")))
            }
        }
    }

    fn threads(&self) -> MutexGuard<'_, BTreeMap<u64, JoinHandle<()>>> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every flow of this console, oldest first.
    pub fn flows(&self) -> Vec<FlowView> {
        let runs = |f: &Flow| {
            let all = f.refresh.iter().flat_map(|d| &d.runs);
            all.map(|r| r.run.clone()).collect()
        };
        let view = |(id, f): (&u64, &Flow)| FlowView {
            id: *id,
            kind: f.kind.clone(),
            run: f.run(),
            runs: runs(f),
            made: f.store.noted(),
            phase: f.phase.clone(),
            ended: f.ended.clone(),
        };
        self.desk.read(|s| s.flows.iter().map(view).collect())
    }

    /// The text flow `id` wrote for the operator so far (D136).
    pub fn text(&self, id: u64) -> String {
        let text = |s: &State| s.flows.get(&id).map(|f| f.text.clone());
        self.desk.read(text).unwrap_or_default()
    }

    /// The document that flow `id` asks about, exactly as line mode prints it.
    pub fn view(&self, id: u64) -> Option<String> {
        self.desk.read(|s| s.flows.get(&id)?.view.clone())
    }

    /// That document with the scripts in it (D207).
    pub fn document(&self, id: u64) -> Option<Document> {
        self.desk.read(|s| {
            let flow = s.flows.get(&id)?;
            let text = flow.view.clone()?;
            let scripts = Arc::clone(&flow.scripts);
            Some(Document { text, scripts })
        })
    }

    /// The run of that document that the human opened in full: its title and its text.
    pub fn in_full(&self, id: u64) -> Option<(String, String)> {
        self.desk.read(|s| s.flows.get(&id)?.full.clone())
    }

    /// Goes back from it to the document; whether one was open.
    pub fn close_full(&self, id: u64) -> bool {
        let close = |s: &mut State| s.flows.get_mut(&id)?.full.take();
        self.desk.with(close).is_some()
    }

    /// The refresh that flow `id` runs, once it is approved.
    pub fn refreshed(&self, id: u64) -> Option<RefreshDocument> {
        self.desk.read(|s| s.flows.get(&id)?.refresh.clone())
    }

    /// The text that belongs to no flow.
    pub fn notes(&self) -> String {
        self.desk.read(|s| s.notes.clone())
    }

    /// Adds a line to it.
    pub fn note(&self, line: &str) {
        note_line(&self.session, &self.desk, line);
    }

    /// The open questions, oldest first.
    pub fn questions(&self) -> Vec<Asked> {
        self.desk.read(State::asked)
    }

    /// The prompt line shows this question from now on.
    pub fn activate(&self, question: u64) {
        self.desk.with(|s| {
            let mut open = s.questions.iter();
            if open.any(|o| o.question.id == question && o.answer.is_none()) {
                s.active = Some(question);
            }
        });
    }

    /// Answers `asked` with `line`. Refused when it is not the open question it was: another
    /// one, one about another run or document, or one that was answered or withdrawn.
    pub fn answer(&self, asked: &Asked, line: Line) -> Result<(), Fail> {
        self.desk.with(|s| {
            let mut all = s.questions.iter();
            let at = all.position(|o| o.question == asked.question && o.answer.is_none());
            let Some(at) = at else {
                return Err(Fail::new(
                    Exit::NotFound,
                    "the question was withdrawn before the answer; nothing was answered",
                ));
            };
            answer(s, at, line)
        })
    }

    /// The human wants flow `id` cancelled (`c`, Ctrl-C): at a blackout wait the flow asks what
    /// to do; in an approval view it is D105's question; else whether to cancel the run, at the
    /// step it is at now.
    pub fn cancel(&self, id: u64) -> Result<(), Fail> {
        let run = self.desk.read(|s| s.flows.get(&id).and_then(Flow::run));
        // Read before the desk is held: a disk that hangs must not hold up the flows.
        let journal = run.as_deref().map(|r| self.session.store().events(r));
        let events = journal.and_then(Result::ok).unwrap_or_default();
        self.desk.with(|s| {
            let ended = Fail::new(Exit::NotFound, "it has ended; there is nothing to cancel");
            let Some(f) = s.flows.get_mut(&id).filter(|f| f.ended.is_none()) else {
                return Err(ended);
            };
            let theirs = |o: &&Open| o.flow == id && o.answer.is_none();
            let mut open = s.questions.iter().filter(theirs);
            let (own, theirs): (Vec<&Open>, _) =
                open.by_ref().partition(|o| o.about == About::Flow);
            if let Some(asked) = theirs.first() {
                s.active = Some(asked.question.id);
                return Ok(());
            }
            let target = target_of(&f.kind, run.as_deref());
            let approval = own.iter().find(|o| o.question.kind == Kind::RunHash);
            if let Some(view) = approval {
                let subject = view.question.subject.clone();
                let leave = match f.kind {
                    FlowKind::Refresh => LEAVE_REFRESH,
                    _ => LEAVE,
                };
                let about = About::Leave(view.question.id);
                let kind = Kind::YesNo;
                s.open(own_question(id, kind, subject, leave, about, Vec::new()));
                return Ok(());
            }
            if f.phase == Phase::Blackout && own.is_empty() {
                f.pressed = true;
                return Ok(());
            }
            let refresh = f.kind == FlowKind::Refresh;
            // The run may have ended since the look above, and the next one begun.
            let target = f.at.clone().unwrap_or(target);
            if refresh && f.at.is_none() {
                let (kind, none) = (Kind::YesNo, Subject::none());
                let open = own_question(id, kind, none, WHOLE, About::Refresh, Vec::new());
                s.open(open);
                return Ok(());
            }
            let step = f.finally.clone();
            // The command that gives a probe's values is cancelled alone, as in line mode.
            let (kind, prompt) = if refresh && f.phase != Phase::Choices {
                (Kind::Cancel, cancel_in_refresh(&target, step.as_ref()))
            } else {
                let prompt = cancel_question(&target, step.as_ref(), &events);
                (Kind::YesNo, prompt)
            };
            let hints = hints(f);
            let (subject, about) = (Subject::run(&target), About::Cancel(step));
            s.open(own_question(id, kind, subject, &prompt, about, hints));
            Ok(())
        })
    }

    /// The terminal that a tty step gets. The first one stays.
    pub fn lend(&self, tty: Arc<dyn Tty>) {
        let _ = self.desk.tty.set(tty);
    }

    /// Gives the terminal to flow `id`, whose tty step waits for it, until that step ended or a
    /// blackout window or a changed tree came in between (D104, D123). One flow at a time.
    pub fn give_terminal(&self, id: u64) -> Result<(), Fail> {
        self.desk.with(|s| {
            let refused = |why: &str| Err(Fail::new(Exit::State, why.to_owned()));
            if s.foreground.is_some() {
                return refused("another run has the terminal");
            }
            let waits = |f: &Flow| {
                let at = matches!(f.phase, Phase::Terminal { .. });
                at && f.ended.is_none() && f.cancel.is_none()
            };
            if !s.flows.get(&id).is_some_and(waits) {
                return refused("no step of it waits for the terminal");
            }
            s.withdraw_own(id);
            s.foreground = Some(id);
            Ok(())
        })
    }

    /// The flow that has the terminal.
    pub fn foreground(&self) -> Option<u64> {
        self.desk.read(|s| s.foreground)
    }

    /// Closes the view of the recovery offer that flow `id` shows; the offer stays open.
    pub fn leave_offer(&self, id: u64) {
        self.desk.with(|s| leave(s, id));
    }

    /// Removes the cancel requests for a run that ended or that nobody runs, and leaves those for
    /// a flow of this console to that flow (D107). The console calls it again and again. What it
    /// did is in the notes.
    pub fn sweep(&self) {
        let ours = |id: &str| self.desk.read(|s| s.flows.values().any(|f| f.is(id)));
        for line in crate::requests::sweep(self.session.store(), &ours) {
            self.note(&line);
        }
    }

    /// Marks `chore` as under way until the guard is dropped; refused once the console closed.
    pub fn busy(&self, chore: Chore) -> Result<Busy, Fail> {
        busy(&self.desk, chore)
    }

    /// Closes: refused with every cause while something is open (D135). Else nothing starts any
    /// more, open offers stay offered, a release or dismissal that waits for its answer ends
    /// without one, and every thread has ended.
    pub fn close(&self) -> Result<(), Vec<Cause>> {
        let checking = self.session.checks.running();
        self.desk.with(|s| {
            let causes = causes(s, checking);
            if !causes.is_empty() {
                return Err(causes);
            }
            s.closed = true;
            Ok(())
        })?;
        // A flow on its way to its question gets its answer as soon as it asks.
        while self
            .desk
            .read(|s| s.flows.values().any(|f| f.ended.is_none()))
        {
            let version = self.desk.with(|s| {
                let open: Vec<u64> = s.flows.keys().copied().collect();
                for id in open {
                    leave(s, id);
                }
                s.version
            });
            self.desk.wait(version + 1, Duration::from_millis(50));
        }
        for (_, thread) in std::mem::take(&mut *self.threads()) {
            let _ = thread.join();
        }
        let look = self.look.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = { look }.take() {
            let _ = thread.join();
        }
        Ok(())
    }

    /// Goes to the project at `root` (D106): refused as a close is, and while a run of this session
    /// is unrepaired; when the new project cannot be opened this one goes on. What this supervisor
    /// has does not reach the new one, which runs a start sequence of its own; this one gives up
    /// its `console.lock` when it is dropped.
    pub fn switch(&self, root: &Path) -> Result<Supervisor, Refused> {
        // Before anything is closed: most of what can be wrong is seen here.
        let project = crate::ctx::load_project(Some(root)).map_err(Refused::NotOpened)?;
        self.repaired()?;
        #[cfg(test)]
        self.desk.reached(Point::Repaired);
        self.close().map_err(Refused::Busy)?;
        let mut said = Said::default();
        // Once more: a run may have failed between that look and the close.
        let next = self.repaired().and_then(|()| {
            let next = self.session.switched(project, &mut said);
            next.map_err(Refused::NotOpened)
        });
        match next {
            Ok(session) => {
                let next = Supervisor::new(Arc::new(session));
                for line in said.0.lines() {
                    next.note(line);
                }
                Ok(next)
            }
            Err(refused) => {
                self.reopen();
                Err(refused)
            }
        }
    }

    /// Refuses while a run of this session is unrepaired. After a switch this process lives on, but
    /// the old `console.lock` is free or starts anew: crash recovery would mark the run and delete
    /// its files under a process of it that may still run (D128).
    fn repaired(&self) -> Result<(), Refused> {
        let left = self.session.unrepaired();
        if left.is_empty() {
            return Ok(());
        }
        let causes = left.into_iter().map(|u| Cause::Unrepaired(u.run));
        Err(Refused::Busy(causes.collect()))
    }

    /// The close was for a project switch that did not happen: flows may start again.
    pub fn reopen(&self) {
        self.desk.with(|s| s.closed = false);
    }

    /// Waits until something changed since `version`, or `limit` is over. Returns the version to
    /// wait from next.
    pub fn wait(&self, version: u64, limit: Duration) -> u64 {
        self.desk.wait(version, limit)
    }
}

/// An executor as an approval document has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Its name.
    pub executor: String,
    /// The sha256 of its table.
    pub sha256: String,
    /// The table as JSON, redacted.
    pub table: String,
}

fn busy(desk: &Arc<Desk>, chore: Chore) -> Result<Busy, Fail> {
    desk.with(|s| {
        if s.closed {
            return Err(closing());
        }
        s.chores.push(chore);
        Ok(())
    })?;
    Ok(Busy {
        desk: Arc::clone(desk),
        chore,
    })
}

/// The sensitive files that are left. What cannot be read is said: its files are not known.
fn left(desk: &Desk, store: &ProjectStore, out: &mut dyn Sink) -> Result<Vec<Leftover>, Fail> {
    let all = crate::runs::all_leftovers(store);
    for u in &all.unreadable {
        say!(out, "{}", u.line());
    }
    let live = |f: &&Flow| f.ended.is_none();
    let live: Vec<_> = desk.read(|s| {
        s.flows
            .values()
            .filter(live)
            .filter_map(Flow::run)
            .collect()
    });
    match all.files.iter().find(|l| live.contains(&l.run)) {
        None => Ok(all.files),
        Some(l) => Err(Fail::new(
            Exit::State,
            format!(
                "{} is under way and deletes its own files; try again when it ended",
                l.run
            ),
        )),
    }
}

/// Why a project switch did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// What refuses a close too, or a run that is not repaired.
    Busy(Vec<Cause>),
    /// The other project cannot be opened.
    NotOpened(Fail),
}

/// Keeps what an opening says.
#[derive(Default)]
struct Said(String);

impl Sink for Said {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        self.0.push_str(text);
    }
    fn err(&mut self, text: &str) {
        self.0.push_str(text);
    }
}

/// Takes what is said, and shows it nowhere: the human read it a moment ago.
struct Quietly;

impl Sink for Quietly {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, _text: &str) {}
    fn err(&mut self, _text: &str) {}
}

/// Refuses while a take, a start or a recovery is open that uses one of `executors`, or may: before
/// its approval nothing says which it uses. An open refresh refuses whichever it uses (D111).
fn free(desk: &Desk, store: &ProjectStore, executors: &[&str]) -> Result<(), Fail> {
    let open = |f: &&Flow| {
        let runs = matches!(
            f.kind,
            FlowKind::Take(_) | FlowKind::Start(_) | FlowKind::Offer(_) | FlowKind::Refresh
        );
        f.ended.is_none() && runs
    };
    let of = |f: &Flow| {
        // It has more runs than the one it is at.
        let run = f.run().filter(|_| f.kind != FlowKind::Refresh);
        let name = target_of(&f.kind, run.as_deref());
        (run, name)
    };
    let flows: Vec<_> = desk.read(|s| s.flows.values().filter(open).map(of).collect());
    let uses = |run: Option<&String>| {
        let events = run.and_then(|r| store.events(r).ok()).unwrap_or_default();
        let targets = run.map(|r| crate::recovery::targets(store, r, &events));
        let Some(Ok(targets)) = targets else {
            return true;
        };
        executors.iter().any(|e| targets.executors.contains_key(*e))
    };
    match flows.iter().find(|(run, _)| uses(run.as_ref())) {
        None => Ok(()),
        Some((_, name)) => Err(Fail::new(
            Exit::State,
            format!(
                "{name} is under way and may use one of these executors: {}",
                executors.join(", ")
            ),
        )),
    }
}

fn closing() -> Fail {
    Fail::new(Exit::State, "the console is closing")
}

/// Why a flow of `kind` may not start now.
fn refusal(s: &State, kind: &FlowKind) -> Option<Fail> {
    if s.closed {
        return Some(closing());
    }
    let live = |f: &Flow| f.ended.is_none() && f.kind == *kind;
    let same = s.flows.iter().find(|(_, f)| live(f));
    if same.is_some() && !matches!(kind, FlowKind::Start(_)) {
        return Some(Fail::new(Exit::State, "it is open already"));
    }
    let approved = matches!(
        kind,
        FlowKind::Take(_) | FlowKind::Start(_) | FlowKind::Offer(_) | FlowKind::Refresh
    );
    // It would be prepared with a result that is about to be replaced (D111).
    if approved && s.chores.contains(&Chore::Check) {
        return Some(Fail::new(
            Exit::State,
            "the executor checks run; try again when they ended",
        ));
    }
    if !approved || matches!(kind, FlowKind::Offer(_)) {
        return None;
    }
    let Some(offers) = &s.offers else {
        return Some(Fail::new(
            Exit::State,
            "the recovery offers were not looked for yet",
        ));
    };
    if !s.unsettled.is_empty() {
        return Some(Fail::new(
            Exit::State,
            "a run failed and its recovery offer is looked for; try again in a moment",
        ));
    }
    let first = offers.first()?;
    Some(Fail::new(
        Exit::State,
        format!(
            "answer the recovery offer first: {first} was interrupted and its finally steps did not run"
        ),
    ))
}

/// What a take or start is called before its run exists.
fn target_of(kind: &FlowKind, run: Option<&str>) -> String {
    let name = match kind {
        FlowKind::Take(x)
        | FlowKind::Start(x)
        | FlowKind::Offer(x)
        | FlowKind::Release(x)
        | FlowKind::Dismiss(x) => x,
        FlowKind::Refresh => "the refresh",
        FlowKind::Prune => "prune",
        FlowKind::Check => "the executor checks",
        FlowKind::Leftovers => "the leftover deletion",
        FlowKind::Save => "the save of console.toml",
    };
    run.unwrap_or(name).to_owned()
}

/// D105's question, for a take, a start or an offer.
const LEAVE: &str = "leave without approving? the run ends rejected, declined [y/N] ";

/// The same for a refresh.
const LEAVE_REFRESH: &str =
    "leave without approving? the refresh is declined; no probe's result changes [y/N] ";

/// What a cancel asks while no run of the refresh has its turn.
const WHOLE: &str = "cancel the whole refresh? [y/N] ";

fn own_question(
    flow: u64,
    kind: Kind,
    subject: Subject,
    prompt: &str,
    about: About,
    hints: Vec<String>,
) -> Open {
    Open {
        flow,
        question: question(kind, &subject, prompt),
        about,
        hints,
        answer: None,
    }
}

fn hints(f: &Flow) -> Vec<String> {
    let mut out = Vec::new();
    if matches!(f.phase, Phase::Step { remote: true, .. }) {
        out.push("remote executor: its outcome will be unknown_on_target".to_owned());
    }
    if f.finally.is_some() {
        out.push("finally phase: remaining steps are offered".to_owned());
    }
    out
}

/// Gives the answer to the open question at `at`.
fn answer(s: &mut State, at: usize, line: Line) -> Result<(), Fail> {
    let open = &mut s.questions[at];
    let (flow, id, about) = (open.flow, open.question.id, open.about.clone());
    let kind = open.question.kind;
    if about == About::Flow {
        let offer = s.flows.get(&flow).map(|f| &f.kind);
        let offer = matches!(offer, Some(FlowKind::Offer(_)));
        if line == Line::Left && !(offer && open.question.kind == Kind::RunHash) {
            return Err(Fail::new(
                Exit::Usage,
                "only the view of a recovery offer can be left",
            ));
        }
        open.answer = Some(line);
        s.withdraw_own(flow);
        return Ok(());
    }
    s.close(|o| o.question.id == id);
    let text = match &line {
        Line::Text(t) => t.trim(),
        _ => "",
    };
    let yes = matches!(text, "y" | "Y" | "yes");
    // Only a question that offers the whole refresh gets it (D152).
    let whole = (kind == Kind::Cancel && text == "a") || (about == About::Refresh && yes);
    if !yes && !whole {
        return Ok(());
    }
    let Some(f) = s.flows.get_mut(&flow) else {
        return Ok(());
    };
    f.whole |= whole;
    let cancel = |step| Cancel {
        run: f.at.clone(),
        step,
    };
    // A question of the flow that is open gets Ctrl-C, as in line mode; else the flow finds the
    // cancel at its next look.
    let mut theirs = s.questions.iter_mut();
    let own = theirs.find(|o| o.flow == flow && o.about == About::Flow && o.answer.is_none());
    match (about, own) {
        (About::Leave(view), Some(o)) if o.question.id == view => o.answer = Some(Line::Interrupt),
        (About::Cancel(_) | About::Refresh, Some(o)) => o.answer = Some(Line::Interrupt),
        (About::Cancel(step), None) => f.cancel = Some(cancel(step)),
        // Nobody asked about the clean-up that a run is at now: it goes on, and no other run starts.
        (About::Refresh, None) if f.finally.is_none() => f.cancel = Some(cancel(None)),
        _ => {}
    }
    s.close(|_| false);
    Ok(())
}

/// Ends what flow `id` asks without deciding anything: an offer stays offered, a release or a
/// dismissal does not happen.
fn leave(s: &mut State, id: u64) {
    let line = match s.flows.get(&id).map(|f| &f.kind) {
        Some(FlowKind::Offer(_)) => Line::Left,
        Some(
            FlowKind::Release(_)
            | FlowKind::Dismiss(_)
            | FlowKind::Check
            | FlowKind::Leftovers
            | FlowKind::Save,
        ) => Line::Interrupt,
        _ => return,
    };
    let mut open = s.questions.iter();
    let at = open.position(|o| o.flow == id && o.about == About::Flow && o.answer.is_none());
    if let Some(at) = at {
        let _ = answer(s, at, line);
    }
}

fn causes(s: &State, checking: bool) -> Vec<Cause> {
    let live = s.flows.values().filter(|f| f.ended.is_none());
    let mut out: Vec<Cause> = live.filter_map(cause).collect();
    if checking || s.chores.contains(&Chore::Check) {
        out.push(Cause::Check);
    }
    if s.chores.contains(&Chore::LeftoverRetry) {
        out.push(Cause::LeftoverRetry);
    }
    out
}

fn cause(f: &Flow) -> Option<Cause> {
    let before = |name: &str, open: Cause| match f.phase {
        Phase::Taken | Phase::Approval => Some(open),
        Phase::Form => Some(Cause::Form(name.to_owned())),
        Phase::Choices => Some(Cause::Choices(name.to_owned())),
        _ => Some(Cause::Run(target_of(&f.kind, f.run().as_deref()))),
    };
    match &f.kind {
        FlowKind::Take(sub) => before(sub, Cause::Take(sub.clone())),
        FlowKind::Start(id) => before(id, Cause::Start(id.clone())),
        FlowKind::Refresh => match f.phase {
            Phase::Taken | Phase::Choices | Phase::Approval => Some(Cause::Refresh),
            _ => Some(Cause::Run(target_of(&f.kind, f.run().as_deref()))),
        },
        FlowKind::Offer(_) if matches!(f.phase, Phase::Taken | Phase::Approval) => None,
        FlowKind::Offer(run) => Some(Cause::Run(f.run().unwrap_or_else(|| run.clone()))),
        // Once their question is answered they are a chore, which refuses by itself.
        FlowKind::Release(_)
        | FlowKind::Dismiss(_)
        | FlowKind::Check
        | FlowKind::Leftovers
        | FlowKind::Save => None,
        FlowKind::Prune => Some(Cause::Prune),
    }
}

/// `line` as it may be shown and kept outside a flow.
fn kept(session: &Arc<Session>, line: &str) -> String {
    Redactor::new(Arc::clone(session)).text(&ordo_exec::visible::text(line))
}

fn note_line(session: &Arc<Session>, desk: &Desk, line: &str) {
    let line = kept(session, line);
    desk.with(|s| s.notes.push_str(&format!("{line}\n")));
}

/// `run` is an open offer.
fn offered(s: &mut State, run: &str) {
    s.not_offered.refused.retain(|(r, _)| r != run);
    let offers = s.offers.get_or_insert_default();
    if let Err(at) = offers.binary_search_by(|r| r.as_str().cmp(run)) {
        offers.insert(at, run.to_owned());
    }
}

/// One look at a time, each from its reading of the runs to its list (D127). One that panics is
/// told and leaves the known offers as they are.
fn find_offers(session: &Arc<Session>, desk: &Desk) {
    let _turn = desk.look();
    let (open, not_offered) = match catch_unwind(AssertUnwindSafe(|| look(session, desk))) {
        Ok(found) => found,
        Err(panic) => {
            let why = format!("the recovery offers: panic: {}", message(&*panic));
            let why = kept(session, &why);
            desk.with(|s| {
                s.offers.get_or_insert_default();
                note_new(s, &why);
                s.not_offered.errors = vec![why];
            });
            return;
        }
    };
    desk.with(|s| {
        for line in not_offered
            .errors
            .iter()
            .chain(not_offered.refused.iter().map(|(_, l)| l))
        {
            note_new(s, line);
        }
        let ours = |run: &String| !s.recovering.contains(run);
        s.offers = Some(open.into_iter().filter(ours).collect());
        s.not_offered = not_offered;
    });
}

/// Adds `line` to the notes when the look before this one did not say it too.
fn note_new(s: &mut State, line: &str) {
    let mut refused = s.not_offered.refused.iter().map(|(_, l)| l);
    if !s.not_offered.errors.iter().any(|l| l == line) && !refused.any(|l| l == line) {
        s.notes.push_str(&format!("{line}\n"));
    }
}

fn look(session: &Arc<Session>, desk: &Desk) -> (Vec<String>, NotOffered) {
    let candidates = session.candidates();
    #[cfg(test)]
    if let Some(f) = &mut *desk
        .read_runs
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
    {
        f();
    }
    #[cfg(not(test))]
    let _ = desk;
    let mut open = Vec::new();
    let errors = candidates.errors.iter();
    let mut not = NotOffered {
        errors: errors.map(|l| kept(session, l)).collect(),
        refused: Vec::new(),
    };
    for c in &candidates.found {
        // One that panics is one that cannot be offered; the others still are.
        let offer = catch_unwind(AssertUnwindSafe(|| session.prepare_offer(c)));
        match offer.unwrap_or_else(|p| refused(&c.run, &format!("panic: {}", message(&*p)))) {
            Offer::Ready(_) => open.push(c.run.clone()),
            Offer::Nothing => {}
            Offer::Refused(why) => not.refused.push((c.run.clone(), kept(session, &why))),
        }
    }
    (open, not)
}

/// The end of flow `id`. A run that was repaired is offered before the flow counts as ended;
/// takes and starts are refused from before its `ended` event until then.
fn finish(
    session: &Arc<Session>,
    desk: &Desk,
    id: u64,
    kind: &FlowKind,
    end: CmdResult,
    mut human: Routed,
) {
    let (exit, message) = match end {
        Ok(exit) => (exit, None),
        Err(f) => (f.exit, Some(f.message)),
    };
    let message = human.end(message.as_deref());
    let mut looks = desk.read(|s| s.unsettled.contains(&id));
    if let FlowKind::Offer(run) = kind {
        desk.with(|s| s.recovering.remove(run));
        looks = true;
    }
    if looks {
        find_offers(session, desk);
    }
    desk.with(|s| {
        s.close(|o| o.flow == id);
        s.take_back(id);
        s.unsettled.remove(&id);
        if let Some(f) = s.flows.get_mut(&id) {
            f.ended = Some(Ended { exit, message });
        }
    });
}
