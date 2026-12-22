//! The operator client's session (spec 11.1, 11.6, 17.5): the project, `console.lock`, the outer
//! job, and the steps of a start, each on its own so that a client can show what it did. Line
//! mode takes them all in one go; the console shows them on its start screen.

use std::path::Path;

use ordo_store::ProjectStore;
use ordo_store::locks::ConsoleLock;

use crate::admission::Admission;
use crate::ctx::{self, Project};
use crate::driver::internal;
use crate::echeck::Checks;
use crate::exit::{CmdResult, Exit, Fail};
use crate::human::{Human, Sink};
use crate::rrun::{self, Candidate, Candidates, Offer};
use crate::runs;

/// One operator client on one project. It holds `console.lock` for as long as it lives.
pub struct Session {
    pub(crate) project: Project,
    pub(crate) store: ProjectStore,
    _console: ConsoleLock,
    /// Whether this process is in its own job (D27): without it tty steps are refused when
    /// taken; pipe steps are safe through the suspended spawn.
    pub(crate) outer: Result<(), String>,
    pub(crate) table: Admission,
    pub(crate) checks: Checks,
}

impl Session {
    /// Loads the project, takes `console.lock`, installs the interrupt handler and puts this
    /// process in its outer job. Nothing of the project is changed or run.
    pub fn open(flag: Option<&Path>, out: &mut dyn Sink) -> Result<Session, Fail> {
        let project = ctx::load_project(flag)?;
        let state = ctx::state(&project, true, out)?;
        if !ordo_store::statedir::locks_observable(&state.facts, &state.resolved) {
            return Err(Fail::new(
                Exit::State,
                "locks do not cross WSL and Windows (D15): run the operator client where the state dir is local",
            ));
        }
        let store = state.store;
        let console = ConsoleLock::acquire(store.dir()).map_err(internal("console.lock"))?;
        let Some(console) = console else {
            return Err(Fail::new(
                Exit::State,
                "another operator client holds console.lock for this project",
            ));
        };
        ordo_exec::install_interrupts();
        let outer = ordo_exec::contain_self().map_err(|e| e.to_string());
        Ok(Session {
            project,
            store,
            _console: console,
            outer,
            table: Admission::default(),
            checks: Checks::default(),
        })
    }

    /// The project's store.
    pub fn store(&self) -> &ProjectStore {
        &self.store
    }

    /// Why tty steps are refused, when this process has no job of its own (D27).
    pub fn outer(&self) -> &Result<(), String> {
        &self.outer
    }

    /// Crash recovery (spec 11.6), one line per action. It marks every run without an end, so
    /// it is called before this session starts one.
    pub fn recover(&self) -> Result<Vec<String>, Fail> {
        runs::recover(&self.store, &self.project.config).map_err(internal("crash recovery"))
    }

    /// Removes the cancel requests nobody took (D107): none is for a run of this session yet.
    /// One line per request.
    pub fn sweep(&self) -> Vec<String> {
        crate::requests::sweep(&self.store)
    }

    /// Runs every executor's check once (D34) and shows each result.
    pub fn check_executors(&mut self, out: &mut dyn Sink) {
        self.checks.at_start(&self.project, &self.store, out);
    }

    /// The interrupted runs whose finally steps may be offered (spec 11.6 step 3).
    pub fn candidates(&self) -> Candidates {
        rrun::candidates(&self.store)
    }

    /// Prepares the recovery offer of an interrupted run.
    pub fn prepare_offer(&mut self, of: &Candidate) -> Offer {
        rrun::prepare_offer(&self.project, &self.store, of, &mut self.checks)
    }

    /// Shows a prepared offer and runs it once the human typed its hash; `n` declines it, and it
    /// is not made again (D91).
    pub fn answer_offer(&self, p: &crate::pipeline::PPrepared, human: &mut dyn Human) -> CmdResult {
        rrun::approve_and_run(&self.project, &self.store, p, &self.table, human)
    }
}
