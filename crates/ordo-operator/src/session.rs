//! The operator client's session (spec 11.1, 11.6, 17.5): the project, `console.lock`, the outer
//! job, and the steps of a start, each on its own so that a client can show what it did. Line
//! mode takes them all in one go; the console shows them on its start screen.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ordo_store::ProjectStore;
use ordo_store::locks::ConsoleLock;
use ordo_store::statedir::{Facts, Resolved};

use crate::admission::Admission;
use crate::ctx::{self, Project, State};
use crate::driver::internal;
use crate::echeck::Checks;
use crate::exit::{CmdResult, Exit, Fail};
use crate::failure::{OnFailure, Unrepaired};
use crate::human::{Human, Sink};
use crate::out::say;
use crate::rrun::{self, Candidate, Candidates, Offer, Ready};
use crate::{approve, prune, runs};

/// One operator client on one project. It holds `console.lock` for as long as it lives.
pub struct Session {
    /// The definitions as last read; a run keeps the copy it was approved with (D129).
    current: Mutex<Arc<Project>>,
    /// Why they could not be read again the last time.
    stale: Mutex<Option<String>>,
    pub(crate) store: ProjectStore,
    /// The state dir, which stays the same for as long as the client runs (D106).
    pub(crate) resolved: Resolved,
    /// What a test has instead of the environment.
    pub(crate) told: Option<Facts>,
    /// Two sessions of one client on clones of one project share it (D106).
    console: Arc<ConsoleLock>,
    /// Whether this process is in its own job (D27): without it tty steps are refused when
    /// taken; pipe steps are safe through the suspended spawn.
    pub(crate) outer: Result<(), String>,
    pub(crate) table: Admission,
    pub(crate) checks: Checks,
    pub(crate) on_failure: OnFailure,
    pub(crate) unrepaired: Mutex<Vec<Unrepaired>>,
    /// Whether a flow was started: crash recovery is over then.
    pub(crate) flows: AtomicBool,
}

impl Session {
    /// Loads the project, takes `console.lock`, installs the interrupt handler and puts this
    /// process in its outer job. Nothing of the project is changed or run.
    pub fn open(
        flag: Option<&Path>,
        on_failure: OnFailure,
        out: &mut dyn Sink,
    ) -> Result<Session, Fail> {
        let project = ctx::load_project(flag)?;
        let state = ctx::state(&project, true, out)?;
        if !ordo_store::statedir::locks_observable(&state.facts, &state.resolved) {
            return Err(Fail::new(
                Exit::State,
                "locks do not cross WSL and Windows (D15): run the operator client where the state dir is local",
            ));
        }
        Session::start(project, state, on_failure)
    }

    /// As [`Session::open`], for a project and a state dir found already.
    pub(crate) fn start(
        project: Project,
        state: State,
        on_failure: OnFailure,
    ) -> Result<Session, Fail> {
        let console = ConsoleLock::acquire(state.store.dir()).map_err(internal("console.lock"))?;
        let Some(console) = console else {
            return Err(Fail::new(
                Exit::State,
                "another operator client holds console.lock for this project",
            ));
        };
        Ok(Session::holding(
            Arc::new(console),
            project,
            state,
            on_failure,
        ))
    }

    /// The same for one that has `console.lock`.
    fn holding(
        console: Arc<ConsoleLock>,
        project: Project,
        state: State,
        on_failure: OnFailure,
    ) -> Session {
        let State {
            store, resolved, ..
        } = state;
        ordo_exec::install_interrupts();
        let outer = ordo_exec::contain_self().map_err(|e| e.to_string());
        Session {
            current: Mutex::new(Arc::new(project)),
            stale: Mutex::default(),
            store,
            resolved,
            told: None,
            console,
            outer,
            table: Admission::default(),
            checks: Checks::default(),
            on_failure,
            unrepaired: Mutex::default(),
            flows: AtomicBool::new(false),
        }
    }

    /// A session of this client on another project, or on another clone of this one, in the same
    /// state dir (D106). It has its `console.lock` before this one gives up its own; clones have
    /// the same one. It has nothing else of this session.
    pub(crate) fn switched(&self, project: Project, out: &mut dyn Sink) -> Result<Session, Fail> {
        let state = State {
            store: ProjectStore::new(self.resolved.project_dir(&project.config.id)),
            resolved: self.resolved.clone(),
            facts: Facts::default(),
        };
        ctx::writable(&project, &state)?;
        let same = state.store.dir() == self.store.dir();
        let mut session = match same {
            true => Session::holding(Arc::clone(&self.console), project, state, self.on_failure),
            false => Session::start(project, state, self.on_failure)?,
        };
        session.told = self.told.clone();
        if same {
            say!(
                out,
                "another clone of the same project: its console.lock is kept"
            );
        }
        Ok(session)
    }

    /// Whether this process is in a job of its own (D27), or why not.
    pub fn outer_job(&self) -> Result<(), &str> {
        self.outer.as_ref().copied().map_err(String::as_str)
    }

    /// What the state dir is resolved from now (spec 4.1).
    pub(crate) fn facts(&self) -> Result<Facts, Fail> {
        self.told.clone().map_or_else(ctx::facts, Ok)
    }

    /// The project's store.
    pub fn store(&self) -> &ProjectStore {
        &self.store
    }

    /// The definitions as last read.
    pub fn project(&self) -> Arc<Project> {
        let current = self.current.lock();
        Arc::clone(&current.unwrap_or_else(PoisonError::into_inner))
    }

    /// Reads the definitions again from the session's root (D129): before every take, start and
    /// recovery offer. An error leaves everything as it was; the copy read earlier is not an
    /// answer to it.
    pub fn read_definitions(&self) -> Result<Arc<Project>, Fail> {
        let read = self.read_again();
        let why = read.as_ref().err().map(|f| f.message.clone());
        *self.stale.lock().unwrap_or_else(PoisonError::into_inner) = why;
        read
    }

    /// Why the definitions could not be read again the last time that was tried; `None` once
    /// they were.
    pub fn stale(&self) -> Option<String> {
        let stale = self.stale.lock();
        stale.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn read_again(&self) -> Result<Arc<Project>, Fail> {
        let before = self.project();
        let project = Arc::new(ctx::load_project(Some(&before.root))?);
        if project.config.id != before.config.id {
            return Err(Fail::new(
                Exit::State,
                format!(
                    "the project id changed from {} to {}; restart the operator client",
                    before.config.id, project.config.id
                ),
            ));
        }
        ctx::check_root(&project, &self.store)?;
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        *current = Arc::clone(&project);
        Ok(project)
    }

    /// Why tty steps are refused, when this process has no job of its own (D27).
    pub fn outer(&self) -> &Result<(), String> {
        &self.outer
    }

    /// Crash recovery (spec 11.6), one line per action. It marks every run without an end, so
    /// it refuses once this session started a flow.
    pub fn recover(&self) -> Result<Vec<String>, Fail> {
        if self.flows.load(Ordering::SeqCst) {
            return Err(Fail::new(
                Exit::Internal,
                "crash recovery runs before the first run of an operator client, never after",
            ));
        }
        runs::recover(&self.store, &self.project().config).map_err(internal("crash recovery"))
    }

    /// Removes the cancel requests nobody took (D107): none is for a run of this session yet.
    /// One line per request.
    pub fn sweep(&self) -> Vec<String> {
        crate::requests::sweep(&self.store, &|_| false)
    }

    /// Runs every executor's check once (D34) and shows each result.
    pub fn check_executors(&self, out: &mut dyn Sink) {
        self.checks.at_start(&self.project(), &self.store, out);
    }

    /// The interrupted runs whose finally steps may be offered (spec 11.6 step 3).
    pub fn candidates(&self) -> Candidates {
        rrun::candidates(&self.store)
    }

    /// Prepares the recovery offer of an interrupted run, with the definitions as they are now.
    pub fn prepare_offer(&self, of: &Candidate) -> Offer {
        match self.read_definitions() {
            Ok(project) => rrun::prepare_offer(project, &self.store, of, &self.checks),
            Err(f) => rrun::refused(&of.run, &f.message),
        }
    }

    /// Shows a prepared offer and runs it once the human typed its hash; `n` declines it, and it
    /// is not made again (D91).
    pub fn answer_offer<H: Human>(&self, offer: &Ready, human: &mut H) -> CmdResult {
        self.flow(human, |store, human| self.answer_in(store, offer, human))
    }

    /// The same inside a flow, with that flow's store.
    pub(crate) fn answer_in(
        &self,
        store: &ProjectStore,
        offer: &Ready,
        human: &mut dyn Human,
    ) -> CmdResult {
        let (project, p) = (&offer.project, &offer.prepared);
        human.definitions(&project.config);
        rrun::approve_and_run(project, store, p, &self.table, human)
    }

    /// `ordo release <run>` in this session (spec 12.4).
    pub fn release(&self, run: &str, human: &mut dyn Human) -> CmdResult {
        match approve::show_release(&self.store, run, human)? {
            Some(record) => approve::ask_release(&self.store, record, human),
            None => Ok(Exit::Ok),
        }
    }

    /// `ordo dismiss <name>` in this session (D50, D90).
    pub fn dismiss(&self, name: &str, human: &mut dyn Human) -> CmdResult {
        approve::show_obligation(&self.store, name, human)?;
        approve::ask_dismissal(&self.store, name, human)
    }

    /// `ordo prune` in this session (spec 12.5), with `[retention]` as it is now.
    pub fn prune(&self, human: &mut dyn Human) -> CmdResult {
        let project = self.read_definitions()?;
        human.definitions(&project.config);
        let list = prune::list(&project, &self.store, human)?;
        list.ask(&project, &self.store, human)
    }
}
