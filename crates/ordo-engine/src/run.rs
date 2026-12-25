//! The general run (spec 11.1-11.5; D29, D30, D46, D48): main steps in order, then finally
//! steps. Step indexes are global: main steps first (0-based), then finally steps; the record's
//! `n` is the index plus one.

use std::collections::BTreeSet;

use ordo_model::record::{RunState, StepOutcome};

use crate::{Action, Cause, Input, StepEnd, Unexpected};

/// A main step as the engine needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Planned {
    /// A run step; `step_locks` when it has locks of its own the run does not hold (D48).
    Run {
        /// Whether to acquire and release step locks around it.
        step_locks: bool,
    },
    /// An approve step.
    Approve,
}

/// A finally step as the engine needs to know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinallyPlan {
    /// `when = "always"`; otherwise `offer`.
    pub always: bool,
    /// Whether to acquire and release step locks around it.
    pub step_locks: bool,
}

/// The shape of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Main steps in order (stages flattened).
    pub main: Vec<Planned>,
    /// Finally steps in declared order.
    pub finally: Vec<FinallyPlan>,
    /// The run steps, by global index, that wait for the terminal before their spawn: the tty
    /// steps in a client whose runs share one (D104).
    pub terminal: BTreeSet<usize>,
}

impl Plan {
    /// A block: one run step, its locks taken at run level.
    pub fn block() -> Plan {
        Plan {
            main: vec![Planned::Run { step_locks: false }],
            finally: Vec::new(),
            terminal: BTreeSet::new(),
        }
    }
}

/// Where a step is in its sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sub {
    /// Run-level locks are being acquired.
    RunLocks,
    /// The step's own locks are being acquired.
    StepLocks,
    /// The blackout windows are being checked, or the step waits for one to end.
    Blackout,
    /// The trees are being re-checked.
    Trees,
    /// Waiting for the terminal.
    Terminal,
    /// The step's process runs.
    Process,
    /// Waiting for waivers.
    Waiver,
    /// Waiting at an approve step.
    Approval,
    /// A finally step is offered.
    Offer,
    /// Nothing more.
    Done,
}

/// A run's state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    plan: Plan,
    state: RunState,
    sub: Sub,
    current: usize,
    run_locked: bool,
    step_locked: bool,
    outcomes: Vec<Option<StepOutcome>>,
    reasons: Vec<Option<&'static str>>,
    pending: Vec<String>,
    cancelling: bool,
    /// A cancel ended a finally step: every later finally step is offered (D66).
    cancelled_finally: bool,
    /// D95: the first cancel during the finally phase after a succeeded main phase, with
    /// whether a finally step had failed before it.
    finally_cancel: Option<bool>,
    /// The current finally step's offer was accepted: its checks are repeated before the spawn,
    /// the trees against what that offer showed (D123).
    accepted: bool,
    /// The run has the terminal: for the checks before the spawn and for the step.
    terminal: bool,
    spawned: bool,
    result: Option<(RunState, &'static str)>,
    /// Whether the main phase waits for a busy lock, a refused order or a blackout window; else
    /// it fails (D151). The finally steps always wait.
    main_waits: bool,
}

impl Run {
    /// A run whose document is shown to the human.
    pub fn new(plan: Plan) -> Run {
        let n = plan.main.len() + plan.finally.len();
        Run {
            plan,
            state: RunState::AwaitingStart,
            sub: Sub::RunLocks,
            current: 0,
            run_locked: false,
            step_locked: false,
            outcomes: vec![None; n],
            reasons: vec![None; n],
            pending: Vec::new(),
            cancelling: false,
            cancelled_finally: false,
            finally_cancel: None,
            accepted: false,
            terminal: false,
            spawned: false,
            result: None,
            main_waits: true,
        }
    }

    /// A run of a refresh (D151): one that is held up fails, so the next one starts.
    pub fn refreshed(plan: Plan) -> Run {
        let mut run = Run::new(plan);
        run.main_waits = false;
        run
    }

    /// A recovery run (spec 11.6, D47): only finally steps, run because the interrupted run
    /// spawned its main steps; the human approved the whole document, so none is offered again
    /// unless its tree changed.
    pub fn recovery(plan: Plan) -> Run {
        let mut run = Run::new(plan);
        run.spawned = true;
        run
    }

    /// The run's state.
    pub fn state(&self) -> RunState {
        self.state
    }

    /// Whether the run waits for what holds it up where it is now.
    pub fn waits(&self) -> bool {
        self.main_waits || self.sub != Sub::RunLocks && self.in_finally()
    }

    /// The global index of the step in progress (main steps first, then finally steps).
    pub fn current(&self) -> usize {
        self.current
    }

    /// Whether the current step is a finally step.
    pub fn in_finally(&self) -> bool {
        self.current >= self.plan.main.len()
    }

    /// The finally step the run is at, from its own locks to its end; `None` in the main phase,
    /// while the run waits for its pipeline locks, and once it is over.
    pub fn finally_step(&self) -> Option<usize> {
        let at = self.in_finally() && !matches!(self.sub, Sub::RunLocks | Sub::Done);
        at.then_some(self.current)
    }

    /// How the main phase ended: `None` when it succeeded or still runs.
    pub fn main_result(&self) -> Option<RunState> {
        self.result.map(|(state, _)| state)
    }

    /// A step's outcome, once known.
    pub fn outcome(&self, index: usize) -> Option<StepOutcome> {
        self.outcomes.get(index).copied().flatten()
    }

    /// A step's reason code, once known.
    pub fn reason(&self, index: usize) -> Option<&'static str> {
        self.reasons.get(index).copied().flatten()
    }

    /// Whether a run step's process was spawned (finally steps run only then, D46).
    pub fn spawned(&self) -> bool {
        self.spawned
    }

    fn set(&mut self, outcome: StepOutcome, reason: Option<&'static str>) {
        if let Some(o) = self.outcomes.get_mut(self.current) {
            *o = Some(outcome);
        }
        if let Some(r) = self.reasons.get_mut(self.current) {
            *r = reason;
        }
    }

    fn release_step(&mut self, actions: &mut Vec<Action>) {
        if self.step_locked {
            self.step_locked = false;
            actions.push(Action::ReleaseStepLocks);
        }
    }

    fn step_locks_at(&self, index: usize) -> bool {
        match self.plan.main.get(index) {
            Some(Planned::Run { step_locks }) => *step_locks,
            Some(Planned::Approve) => false,
            None => self
                .plan
                .finally
                .get(index - self.plan.main.len())
                .is_some_and(|f| f.step_locks),
        }
    }

    /// Starts the step at `index`, or the finally phase, or the end.
    fn begin(&mut self, index: usize) -> Vec<Action> {
        self.current = index;
        self.cancelling = false;
        self.accepted = false;
        let main = self.plan.main.len();
        if index == main && !self.spawned {
            for k in main..self.outcomes.len() {
                self.outcomes[k] = Some(StepOutcome::Skipped);
            }
            return self.finish();
        }
        if index >= self.outcomes.len() {
            return self.finish();
        }
        self.state = RunState::Running;
        if self.plan.main.get(index) == Some(&Planned::Approve) {
            self.state = RunState::WaitingHuman;
            self.sub = Sub::Approval;
            return vec![Action::AskApproval];
        }
        if self.step_locks_at(index) {
            self.sub = Sub::StepLocks;
            return vec![Action::AcquireStepLocks];
        }
        self.check_blackout()
    }

    /// A run step's resources are checked against the blackout windows before its trees
    /// (spec 11.2, D88); approve steps never get here.
    fn check_blackout(&mut self) -> Vec<Action> {
        self.sub = Sub::Blackout;
        vec![Action::CheckBlackout]
    }

    /// The main phase ended with `result`: the finally phase follows.
    fn stop_main(&mut self, state: RunState, reason: &'static str) -> Vec<Action> {
        self.result = Some((state, reason));
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.begin(self.plan.main.len()));
        actions
    }

    /// Ends the finally phase early: every finally step without an outcome is skipped.
    fn skip_rest(&mut self) -> Vec<Action> {
        for k in self.plan.main.len()..self.outcomes.len() {
            if self.outcomes[k].is_none() {
                self.outcomes[k] = Some(StepOutcome::Skipped);
            }
        }
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.finish());
        actions
    }

    fn finish(&mut self) -> Vec<Action> {
        let finally_failed = self.outcomes[self.plan.main.len()..]
            .iter()
            .any(|o| matches!(o, Some(StepOutcome::Failed)));
        let (state, reason) = match self.result {
            Some((s, r)) => (s, Some(r)),
            // D95: a cancel during the finally phase of a succeeded run ends it cancelled,
            // unless a finally step had failed before it; later offers change nothing.
            None if self.finally_cancel == Some(false) => {
                (RunState::Cancelled, Some("finally-cancelled"))
            }
            None if finally_failed => (RunState::Failed, Some("finally-failed")),
            None => (RunState::Succeeded, None),
        };
        self.state = state;
        self.sub = Sub::Done;
        let mut actions = Vec::new();
        if self.run_locked {
            self.run_locked = false;
            actions.push(Action::ReleaseLocks);
        }
        actions.push(Action::End { state, reason });
        actions
    }

    /// Every check passed: the step starts, or waits for the terminal first. Once it has that,
    /// the checks are repeated (D123).
    fn start(&mut self) -> Vec<Action> {
        if self.plan.terminal.contains(&self.current) && !self.terminal {
            self.state = RunState::WaitingHuman;
            self.sub = Sub::Terminal;
            return vec![Action::AwaitTerminal];
        }
        self.sub = Sub::Process;
        vec![Action::StartStep]
    }

    /// Gives the terminal back when the run has it, before `then`.
    fn give_back(&mut self, then: Vec<Action>) -> Vec<Action> {
        if !std::mem::take(&mut self.terminal) {
            return then;
        }
        std::iter::once(Action::ReleaseTerminal)
            .chain(then)
            .collect()
    }

    fn trees_checked(&mut self, changed: bool) -> Vec<Action> {
        if !self.in_finally() {
            if changed {
                let stop = self.stop_main(RunState::Failed, "tree-changed");
                return self.give_back(stop);
            }
            return self.start();
        }
        // D123: an offer can stay open for hours, so its answer covers the trees it showed, also
        // after a wait for the terminal.
        let again = self.accepted;
        if again && !changed {
            return self.start();
        }
        self.accepted = false;
        let k = self.current - self.plan.main.len();
        let always = self.plan.finally.get(k).is_some_and(|f| f.always);
        let auto = (always || self.result.is_none()) && !self.cancelled_finally;
        if auto && !changed {
            return self.start();
        }
        self.state = RunState::WaitingHuman;
        self.sub = Sub::Offer;
        self.give_back(vec![Action::AskFinally {
            tree_changed: changed,
            again,
        }])
    }

    fn step_ended(&mut self, end: StepEnd) -> Vec<Action> {
        if !matches!(
            end.cause,
            Cause::Handoff | Cause::Spawn | Cause::Preamble | Cause::Journal | Cause::Artifact
        ) {
            self.spawned = true;
        }
        let unknown = |o| {
            if end.remote {
                StepOutcome::UnknownOnTarget
            } else {
                o
            }
        };
        let (outcome, reason) = match end.cause {
            Cause::Cancelled => (unknown(StepOutcome::Cancelled), "cancelled"),
            Cause::Timeout => (unknown(StepOutcome::Failed), "timeout"),
            Cause::Handoff => (StepOutcome::Failed, "handoff"),
            Cause::Spawn => (StepOutcome::Failed, "spawn"),
            Cause::Preamble => (StepOutcome::Failed, "preamble-failed"),
            Cause::Journal => (StepOutcome::Failed, "journal-failed"),
            Cause::Artifact => (StepOutcome::Failed, "artifact-missing"),
            Cause::Exited if end.failure.is_some() => {
                (StepOutcome::Failed, end.failure.unwrap_or("value"))
            }
            Cause::Exited if !end.rc_ok => (StepOutcome::Failed, "rc"),
            Cause::Exited if end.failed.iter().any(|g| !g.waivable) => {
                (StepOutcome::Failed, "gate")
            }
            Cause::Exited if !end.failed.is_empty() && self.in_finally() => {
                (StepOutcome::Failed, "gate")
            }
            Cause::Exited if !end.failed.is_empty() => {
                self.state = RunState::WaitingHuman;
                self.sub = Sub::Waiver;
                self.pending = end.failed.into_iter().map(|g| g.name).collect();
                return vec![Action::AskWaiver {
                    gates: self.pending.clone(),
                }];
            }
            Cause::Exited => return self.passed(StepOutcome::Passed),
        };
        self.set(outcome, Some(reason));
        if self.in_finally() {
            // D66: after a cancel kills a finally step, every later one is offered.
            if end.cause == Cause::Cancelled {
                self.cancelled_finally = true;
                self.note_finally_cancel();
            }
            let mut actions = Vec::new();
            self.release_step(&mut actions);
            actions.extend(self.begin(self.current + 1));
            return actions;
        }
        let state = if end.cause == Cause::Cancelled {
            RunState::Cancelled
        } else {
            RunState::Failed
        };
        self.stop_main(state, reason)
    }

    fn passed(&mut self, outcome: StepOutcome) -> Vec<Action> {
        self.set(outcome, None);
        let mut actions = Vec::new();
        self.release_step(&mut actions);
        actions.extend(self.begin(self.current + 1));
        actions
    }

    /// D95: notes the first cancel of the finally phase after a succeeded main phase, with
    /// whether a finally step had already failed.
    fn note_finally_cancel(&mut self) {
        if !self.in_finally() || self.result.is_some() || self.finally_cancel.is_some() {
            return;
        }
        let failed = self.outcomes[self.plan.main.len()..]
            .iter()
            .any(|o| matches!(o, Some(StepOutcome::Failed)));
        self.finally_cancel = Some(failed);
    }

    fn cancel(&mut self) -> Option<Vec<Action>> {
        let finally = self.in_finally();
        self.note_finally_cancel();
        let actions = match (self.state, self.sub) {
            (RunState::Blocked, Sub::RunLocks) => {
                self.result = Some((RunState::Cancelled, "cancelled"));
                self.finish()
            }
            (RunState::Blocked, Sub::StepLocks | Sub::Blackout) if finally => self.skip_rest(),
            (RunState::Blocked, Sub::Blackout) => self.stop_main(RunState::Cancelled, "cancelled"),
            (RunState::Blocked, Sub::StepLocks) => self.stop_main(RunState::Cancelled, "cancelled"),
            (RunState::Running, Sub::Process) if !self.cancelling => {
                self.cancelling = true;
                vec![Action::KillStep]
            }
            (RunState::WaitingHuman, Sub::Waiver) => {
                self.set(StepOutcome::Failed, Some("gate"));
                self.stop_main(RunState::Cancelled, "cancelled")
            }
            (RunState::WaitingHuman, Sub::Approval) => {
                self.stop_main(RunState::Cancelled, "cancelled")
            }
            (RunState::WaitingHuman, Sub::Offer) => self.skip_rest(),
            (RunState::WaitingHuman, Sub::Terminal) if finally => self.skip_rest(),
            (RunState::WaitingHuman, Sub::Terminal) => {
                self.stop_main(RunState::Cancelled, "cancelled")
            }
            _ => return None,
        };
        Some(actions)
    }

    fn locks_acquired(&mut self) -> Vec<Action> {
        self.state = RunState::Running;
        if self.sub == Sub::RunLocks {
            self.run_locked = true;
            return self.begin(0);
        }
        self.step_locked = true;
        self.check_blackout()
    }

    /// The run goes on without the locks: it fails before its pipeline locks, the main phase
    /// fails at a main step's, and a finally step fails at its own; the later ones go on.
    fn without_locks(&mut self, reason: &'static str) -> Vec<Action> {
        if self.sub == Sub::RunLocks {
            self.result = Some((RunState::Failed, reason));
            return self.finish();
        }
        if !self.in_finally() {
            return self.stop_main(RunState::Failed, reason);
        }
        self.set(StepOutcome::Failed, Some(reason));
        self.begin(self.current + 1)
    }

    /// The locks are not to be had now: the run waits for them, or goes on without (D151).
    fn held_up(&mut self, holder: &str, reason: &'static str) -> Vec<Action> {
        if !self.waits() {
            return self.without_locks(reason);
        }
        self.state = RunState::Blocked;
        vec![Action::WaitForLocks {
            holder: holder.to_owned(),
        }]
    }

    fn blackout(&mut self, until: &str) -> Vec<Action> {
        if !self.waits() {
            let stop = self.stop_main(RunState::Failed, "blackout");
            return self.give_back(stop);
        }
        self.state = RunState::Blocked;
        self.give_back(vec![Action::WaitForBlackout {
            until: until.to_owned(),
        }])
    }

    /// Takes one input; returns the actions to perform in order.
    pub fn input(&mut self, input: Input) -> Result<Vec<Action>, Unexpected> {
        use RunState as S;
        let locking = matches!(self.sub, Sub::RunLocks | Sub::StepLocks);
        let actions = match (self.state, &input) {
            (S::AwaitingStart, Input::Approved) => vec![Action::AcquireLocks],
            (S::AwaitingStart, Input::Declined) => {
                self.result = Some((S::Rejected, "declined"));
                self.finish()
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LocksBusy { holder })
                if locking =>
            {
                self.held_up(holder, "lock-busy")
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LockOrder { runs }) if locking => {
                self.held_up(runs, "lock-order")
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LocksAcquired) if locking => {
                self.locks_acquired()
            }
            (S::AwaitingStart | S::Blocked | S::Running, Input::LocksFailed) if locking => {
                self.without_locks("lock-failed")
            }
            (S::Running | S::Blocked, Input::BlackoutClear) if self.sub == Sub::Blackout => {
                self.state = S::Running;
                self.sub = Sub::Trees;
                vec![if self.accepted {
                    Action::CheckTreesSinceOffer
                } else {
                    Action::CheckTrees
                }]
            }
            (S::Running, Input::BlackoutBlocked { until }) if self.sub == Sub::Blackout => {
                self.blackout(until)
            }
            (S::WaitingHuman, Input::TerminalGranted) if self.sub == Sub::Terminal => {
                self.state = S::Running;
                self.terminal = true;
                self.check_blackout()
            }
            (S::Running, Input::TreesChecked { changed }) if self.sub == Sub::Trees => {
                self.trees_checked(*changed)
            }
            (S::Running, Input::StepEnded(end)) if self.sub == Sub::Process => {
                let then = self.step_ended(end.clone());
                self.give_back(then)
            }
            (S::WaitingHuman, Input::Waived { gate })
                if self.sub == Sub::Waiver && self.pending.contains(gate) =>
            {
                self.pending.retain(|g| g != gate);
                if !self.pending.is_empty() {
                    return Ok(Vec::new());
                }
                self.passed(StepOutcome::Waived)
            }
            (S::WaitingHuman, Input::WaiverDeclined) if self.sub == Sub::Waiver => {
                self.set(StepOutcome::Failed, Some("gate"));
                self.stop_main(S::Failed, "gate")
            }
            (S::WaitingHuman, Input::StepApproved) if self.sub == Sub::Approval => {
                self.passed(StepOutcome::Passed)
            }
            (S::WaitingHuman, Input::StepDeclined) if self.sub == Sub::Approval => {
                self.set(StepOutcome::Failed, Some("declined"));
                self.stop_main(S::Rejected, "declined")
            }
            (S::WaitingHuman, Input::FinallyAccepted) if self.sub == Sub::Offer => {
                self.state = S::Running;
                self.accepted = true;
                self.check_blackout()
            }
            (S::WaitingHuman, Input::FinallyDeclined) if self.sub == Sub::Offer => {
                self.set(StepOutcome::Skipped, None);
                let mut actions = Vec::new();
                self.release_step(&mut actions);
                actions.extend(self.begin(self.current + 1));
                actions
            }
            (_, Input::Cancel) => match self.cancel() {
                Some(a) => a,
                None => {
                    return Err(Unexpected {
                        state: self.state,
                        input,
                    });
                }
            },
            _ => {
                return Err(Unexpected {
                    state: self.state,
                    input,
                });
            }
        };
        Ok(actions)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::FailedGate;
    use RunState as S;

    fn exited(rc_ok: bool, failed: &[(&str, bool)]) -> Input {
        Input::StepEnded(StepEnd {
            cause: Cause::Exited,
            remote: false,
            rc_ok,
            failed: failed
                .iter()
                .map(|(n, w)| FailedGate {
                    name: (*n).into(),
                    waivable: *w,
                })
                .collect(),
            failure: None,
        })
    }

    fn ended(cause: Cause) -> Input {
        Input::StepEnded(StepEnd {
            cause,
            remote: false,
            rc_ok: false,
            failed: Vec::new(),
            failure: None,
        })
    }

    /// Feeds `inputs`; a blackout check is answered "clear" and left out of the actions
    /// (the blackout test feeds it itself).
    pub(crate) fn feed(r: &mut Run, inputs: Vec<Input>) -> Vec<Action> {
        let mut all = Vec::new();
        for i in inputs {
            let mut actions = r.input(i).unwrap_or_else(|e| panic!("{e}"));
            while actions.last() == Some(&Action::CheckBlackout) {
                actions.pop();
                all.extend(actions);
                actions = r
                    .input(Input::BlackoutClear)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
            all.extend(actions);
        }
        all
    }

    #[test]
    fn a_run_step_in_a_blackout_waits_blocked_and_continues_when_clear_d49_d88() {
        let mut r = Run::new(plan(&[Planned::Approve, RUN], &[(true, false)]));
        let a = r.input(Input::Approved).unwrap_or_default();
        assert_eq!(a, [Action::AcquireLocks]);
        let a = r.input(Input::LocksAcquired).unwrap_or_default();
        assert_eq!(a, [Action::AskApproval], "approve steps are exempt");
        let a = r.input(Input::StepApproved).unwrap_or_default();
        assert_eq!(a, [Action::CheckBlackout]);
        let until = "2026-12-20T14:00:00Z".to_owned();
        let a = r
            .input(Input::BlackoutBlocked {
                until: until.clone(),
            })
            .unwrap_or_default();
        assert_eq!(a, [Action::WaitForBlackout { until }]);
        assert_eq!(r.state(), RunState::Blocked);
        let a = r.input(Input::BlackoutClear).unwrap_or_default();
        assert_eq!(a, [Action::CheckTrees]);
        assert_eq!(r.state(), RunState::Running);
        // A cancel while blocked by a blackout ends the main phase cancelled; the finally step
        // is checked against the windows like any run step.
        let mut r = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(&mut r, vec![Input::Approved]);
        assert_eq!(a, [Action::AcquireLocks]);
        let _ = r.input(Input::LocksAcquired);
        let _ = r.input(Input::BlackoutBlocked { until: "x".into() });
        let a = r.input(Input::Cancel).unwrap_or_default();
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: RunState::Cancelled,
                reason: Some("cancelled")
            }),
            "nothing was spawned: the finally step is skipped (D46)"
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
    }

    fn plan(main: &[Planned], finally: &[(bool, bool)]) -> Plan {
        Plan {
            main: main.to_vec(),
            finally: finally
                .iter()
                .map(|(always, step_locks)| FinallyPlan {
                    always: *always,
                    step_locks: *step_locks,
                })
                .collect(),
            terminal: BTreeSet::new(),
        }
    }

    const RUN: Planned = Planned::Run { step_locks: false };
    const LOCKED: Planned = Planned::Run { step_locks: true };

    fn checked() -> Input {
        Input::TreesChecked { changed: false }
    }

    #[test]
    fn check_approve_real_post_check_runs_in_order_with_a_tree_check_before_each_run_step() {
        let mut r = Run::new(plan(&[RUN, Planned::Approve, LOCKED, RUN], &[]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(
            a,
            [
                Action::AcquireLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::AskApproval
            ]
        );
        assert_eq!((r.state(), r.current()), (S::WaitingHuman, 1));
        let a = feed(
            &mut r,
            vec![
                Input::StepApproved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(
            a,
            [
                Action::AcquireStepLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseStepLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseLocks,
                Action::End {
                    state: S::Succeeded,
                    reason: None
                },
            ]
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Passed));
    }

    #[test]
    fn declining_an_approve_step_rejects_runs_always_and_offers_offer() {
        let mut r = Run::new(plan(
            &[RUN, Planned::Approve, RUN],
            &[(true, false), (false, false)],
        ));
        feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
            ],
        );
        let a = feed(
            &mut r,
            vec![Input::StepDeclined, checked(), exited(true, &[]), checked()],
        );
        assert_eq!(
            a,
            [
                Action::CheckTrees,
                Action::StartStep,
                Action::CheckTrees,
                Action::AskFinally {
                    tree_changed: false,
                    again: false
                },
            ]
        );
        let a = feed(&mut r, vec![Input::FinallyDeclined]);
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Rejected,
                reason: Some("declined")
            })
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Failed));
        assert_eq!(r.outcome(2), None);
        assert_eq!(r.outcome(3), Some(StepOutcome::Passed));
        assert_eq!(r.outcome(4), Some(StepOutcome::Skipped));
    }

    #[test]
    fn after_success_offer_steps_run_automatically_and_a_finally_failure_fails_the_run() {
        let mut r = Run::new(plan(&[RUN], &[(false, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                exited(false, &[]),
                checked(),
                exited(true, &[("w", true)]),
            ],
        );
        assert!(
            !a.iter()
                .any(|x| matches!(x, Action::AskFinally { .. } | Action::AskWaiver { .. }))
        );
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("finally-failed")
            })
        );
        assert_eq!(r.reason(2), Some("gate"));
    }

    #[test]
    fn every_always_step_runs_after_a_failure_and_a_changed_tree_offers_instead() {
        let mut r = Run::new(plan(&[RUN, RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(false, &[]),
                checked(),
                exited(false, &[]),
                Input::TreesChecked { changed: true },
                Input::FinallyAccepted,
                checked(),
                exited(true, &[]),
            ],
        );
        assert!(a.contains(&Action::AskFinally {
            tree_changed: true,
            again: false
        }));
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("rc")
            })
        );
        assert_eq!(r.outcome(1), None);
        assert_eq!(r.outcome(2), Some(StepOutcome::Failed));
        assert_eq!(r.outcome(3), Some(StepOutcome::Passed));
    }

    #[test]
    fn a_recovery_run_runs_its_finally_steps_without_asking() {
        let mut r = Run::recovery(Plan {
            main: Vec::new(),
            finally: vec![
                FinallyPlan {
                    always: false,
                    step_locks: false,
                },
                FinallyPlan {
                    always: true,
                    step_locks: false,
                },
            ],
            terminal: BTreeSet::new(),
        });
        let a = feed(
            &mut r,
            vec![Input::Approved, Input::LocksAcquired, checked()],
        );
        assert!(matches!(a.last(), Some(Action::StartStep)), "{a:?}");
    }

    #[test]
    fn finally_steps_are_skipped_when_no_run_step_was_spawned() {
        let mut r = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                ended(Cause::Spawn),
            ],
        );
        assert_eq!(a.iter().filter(|x| **x == Action::CheckTrees).count(), 1);
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
        let mut changed = Run::new(plan(&[RUN], &[(true, false)]));
        feed(
            &mut changed,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                Input::TreesChecked { changed: true },
            ],
        );
        assert_eq!(changed.outcome(1), Some(StepOutcome::Skipped));
        assert_eq!(changed.state(), S::Failed);
    }

    #[test]
    fn cancel_while_blocked_on_step_locks_and_during_finally() {
        let mut r = Run::new(plan(&[RUN, LOCKED], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                Input::LocksBusy { holder: "x".into() },
                Input::Cancel,
                checked(),
                Input::Cancel,
                ended(Cause::Cancelled),
                checked(),
            ],
        );
        assert!(a.contains(&Action::WaitForLocks { holder: "x".into() }));
        assert!(a.contains(&Action::KillStep));
        assert_eq!(
            a.last(),
            Some(&Action::AskFinally {
                tree_changed: false,
                again: false
            }),
            "D66: an always step after a cancelled finally step is offered"
        );
        assert_eq!(r.outcome(2), Some(StepOutcome::Cancelled));
        let a = feed(&mut r, vec![Input::Cancel]);
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Cancelled,
                reason: Some("cancelled")
            })
        );
        assert_eq!(r.outcome(3), Some(StepOutcome::Skipped));
    }

    /// A failed main step, then the offer of one `offer` finally step with its own locks.
    fn at_offer() -> Run {
        let mut r = Run::new(plan(&[RUN], &[(false, true)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(false, &[]),
                Input::LocksAcquired,
                checked(),
            ],
        );
        let offer = Action::AskFinally {
            tree_changed: false,
            again: false,
        };
        assert_eq!(a.last(), Some(&offer));
        r
    }

    #[test]
    fn an_accepted_offer_is_checked_again_before_the_spawn_with_its_locks_held_d123() {
        let mut r = at_offer();
        let mut all = Vec::new();
        let mut step = |i: Input| {
            let a = r.input(i).unwrap_or_else(|e| panic!("{e}"));
            all.extend(a.clone());
            a
        };
        assert_eq!(step(Input::FinallyAccepted), [Action::CheckBlackout]);
        let until = "2026-12-20T14:00:00Z".to_owned();
        let blocked = Input::BlackoutBlocked {
            until: until.clone(),
        };
        assert_eq!(step(blocked), [Action::WaitForBlackout { until }]);
        let clear = step(Input::BlackoutClear);
        assert_eq!(clear, [Action::CheckTreesSinceOffer]);
        // The trees moved: offered again, never spawned on the old answer.
        let changed = Input::TreesChecked { changed: true };
        let again = Action::AskFinally {
            tree_changed: true,
            again: true,
        };
        assert_eq!(step(changed), [again]);
        assert_eq!(step(Input::FinallyAccepted), [Action::CheckBlackout]);
        let clear = step(Input::BlackoutClear);
        assert_eq!(clear, [Action::CheckTreesSinceOffer]);
        // Unchanged since the second offer: it is not offered a third time.
        assert_eq!(step(checked()), [Action::StartStep]);
        assert!(!all.contains(&Action::ReleaseStepLocks), "{all:?}");
        let end = r.input(exited(true, &[])).unwrap_or_default();
        assert_eq!(end[0], Action::ReleaseStepLocks);
    }

    /// A run whose step 0 (main) and step 1 (finally, always) need the terminal, both with
    /// locks of their own.
    fn sharing() -> Run {
        let mut plan = plan(&[LOCKED], &[(true, true)]);
        plan.terminal = BTreeSet::from([0, 1]);
        let mut r = Run::new(plan);
        feed(&mut r, vec![Input::Approved, Input::LocksAcquired]);
        r
    }

    #[test]
    fn a_tty_step_waits_unspawned_and_is_checked_again_with_the_terminal_d104_d123() {
        let mut r = sharing();
        let a = feed(&mut r, vec![Input::LocksAcquired, checked()]);
        assert_eq!(a, [Action::CheckTrees, Action::AwaitTerminal]);
        assert_eq!(r.state(), S::WaitingHuman);
        assert!(!r.spawned());
        let mut step = |i: Input| r.input(i).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(step(Input::TerminalGranted), [Action::CheckBlackout]);
        // A window gives the terminal back before the wait, and asks for it again after it.
        let until = "x".to_owned();
        let blocked = step(Input::BlackoutBlocked {
            until: until.clone(),
        });
        assert_eq!(
            blocked,
            [Action::ReleaseTerminal, Action::WaitForBlackout { until }]
        );
        assert_eq!(step(Input::BlackoutClear), [Action::CheckTrees]);
        assert_eq!(step(checked()), [Action::AwaitTerminal]);
        let a = feed(
            &mut r,
            vec![Input::TerminalGranted, checked(), exited(true, &[])],
        );
        assert_eq!(
            a,
            [
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseTerminal,
                Action::ReleaseStepLocks,
                Action::AcquireStepLocks
            ]
        );
    }

    #[test]
    fn trees_that_moved_during_the_terminal_wait_fail_a_main_step_and_offer_a_finally_step() {
        let moved = || Input::TreesChecked { changed: true };
        let mut r = sharing();
        feed(&mut r, vec![Input::LocksAcquired, checked()]);
        let a = feed(&mut r, vec![Input::TerminalGranted, moved()]);
        assert_eq!(a[..2], [Action::CheckTrees, Action::ReleaseTerminal]);
        assert_eq!(r.main_result(), Some(S::Failed));

        let mut r = sharing();
        feed(
            &mut r,
            vec![
                Input::LocksAcquired,
                checked(),
                Input::TerminalGranted,
                checked(),
                exited(true, &[]),
                Input::LocksAcquired,
                checked(),
            ],
        );
        let a = feed(&mut r, vec![Input::TerminalGranted, moved()]);
        let offer = |again| Action::AskFinally {
            tree_changed: true,
            again,
        };
        assert_eq!(
            a,
            [Action::CheckTrees, Action::ReleaseTerminal, offer(false)]
        );
        // Accepted, the offer covers those trees, also after the wait that follows.
        let a = feed(
            &mut r,
            vec![
                Input::FinallyAccepted,
                checked(),
                Input::TerminalGranted,
                checked(),
            ],
        );
        assert_eq!(
            a,
            [
                Action::CheckTreesSinceOffer,
                Action::AwaitTerminal,
                Action::CheckTreesSinceOffer,
                Action::StartStep
            ]
        );
    }

    #[test]
    fn a_cancel_at_the_terminal_wait_is_one_at_a_step_lock_wait() {
        let mut r = sharing();
        feed(&mut r, vec![Input::LocksAcquired, checked()]);
        let a = feed(&mut r, vec![Input::Cancel]);
        assert_eq!(a[0], Action::ReleaseStepLocks);
        assert_eq!(r.state(), S::Cancelled);
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
        let mut r = sharing();
        feed(
            &mut r,
            vec![
                Input::LocksAcquired,
                checked(),
                Input::TerminalGranted,
                checked(),
                exited(false, &[]),
                Input::LocksAcquired,
                checked(),
                Input::Cancel,
            ],
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
        assert_eq!(r.state(), S::Failed, "the main phase had its result");
    }

    #[test]
    fn a_cancel_in_the_wait_after_an_accepted_offer_skips_the_step_d123() {
        let mut r = at_offer();
        for i in [
            Input::FinallyAccepted,
            Input::BlackoutBlocked { until: "x".into() },
        ] {
            r.input(i).unwrap_or_else(|e| panic!("{e}"));
        }
        let a = r.input(Input::Cancel).unwrap_or_default();
        assert_eq!(a[0], Action::ReleaseStepLocks);
        assert_eq!(r.outcome(1), Some(StepOutcome::Skipped));
    }

    #[test]
    fn a_lock_error_fails_the_run_and_never_reads_as_a_cancel() {
        let busy = || Input::LocksBusy { holder: "l".into() };
        let failed = |reason| Action::End {
            state: S::Failed,
            reason: Some(reason),
        };
        // Pipeline locks, at the first try and while waiting: nothing ran, nothing to clean up.
        for waits in [false, true] {
            let mut r = Run::new(plan(&[RUN], &[(true, false)]));
            let mut inputs = vec![Input::Approved, Input::LocksFailed];
            if waits {
                inputs.insert(1, busy());
            }
            let a = feed(&mut r, inputs);
            assert_eq!(a.last(), Some(&failed("lock-failed")), "{a:?}");
        }
        // A main step's own locks: the finally steps follow, and one whose locks fail too is
        // failed itself; the next one still runs.
        let mut r = Run::new(plan(&[RUN, LOCKED], &[(true, true), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                busy(),
                Input::LocksFailed,
                Input::LocksFailed,
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(a.last(), Some(&failed("lock-failed")), "{a:?}");
        assert_eq!(r.outcome(1), None);
        assert_eq!(r.reason(2), Some("lock-failed"));
        assert_eq!(r.outcome(3), Some(StepOutcome::Passed));
        assert!(!a.contains(&Action::ReleaseStepLocks), "{a:?}");
    }

    #[test]
    fn a_run_of_a_refresh_waits_for_nothing_before_its_finally_steps_d151() {
        let busy = || Input::LocksBusy { holder: "l".into() };
        let order = || Input::LockOrder { runs: "r".into() };
        let blackout = || Input::BlackoutBlocked { until: "x".into() };
        let failed = |reason| Action::End {
            state: S::Failed,
            reason: Some(reason),
        };
        let run = || Run::refreshed(plan(&[LOCKED], &[(true, true)]));
        for (input, reason) in [(busy(), "lock-busy"), (order(), "lock-order")] {
            let mut r = run();
            let a = feed(&mut r, vec![Input::Approved, input]);
            assert_eq!(a, [Action::AcquireLocks, failed(reason)]);
            assert_eq!(
                r.outcome(1),
                None,
                "no finally step without the run's locks"
            );
        }
        let mut r = run();
        let a = feed(&mut r, vec![Input::Approved, Input::LocksAcquired, busy()]);
        assert_eq!(a[2..], [Action::ReleaseLocks, failed("lock-busy")]);
        // The step's locks are given back too.
        let mut r = run();
        for i in [Input::Approved, Input::LocksAcquired, Input::LocksAcquired] {
            r.input(i).unwrap_or_else(|e| panic!("{e}"));
        }
        let a = r.input(blackout()).unwrap_or_default();
        let last = [
            Action::ReleaseStepLocks,
            Action::ReleaseLocks,
            failed("blackout"),
        ];
        assert_eq!(a, last);

        // Its finally step waits for both.
        let mut r = run();
        let ran = vec![
            Input::Approved,
            Input::LocksAcquired,
            Input::LocksAcquired,
            checked(),
            exited(true, &[]),
        ];
        feed(&mut r, ran);
        let a = r.input(busy()).unwrap_or_default();
        assert!(matches!(a[..], [Action::WaitForLocks { .. }]), "{a:?}");
        r.input(Input::LocksAcquired)
            .unwrap_or_else(|e| panic!("{e}"));
        let a = r.input(blackout()).unwrap_or_default();
        assert!(matches!(a[..], [Action::WaitForBlackout { .. }]), "{a:?}");
        // Every other run waits for a refused order as for a busy lock.
        let mut r = Run::new(plan(&[RUN], &[]));
        r.input(Input::Approved).unwrap_or_else(|e| panic!("{e}"));
        let a = r.input(order()).unwrap_or_default();
        assert!(matches!(a[..], [Action::WaitForLocks { .. }]), "{a:?}");
    }

    #[test]
    fn a_cancel_in_the_finally_phase_of_a_succeeded_run_ends_it_cancelled_d95() {
        // Main phase passed; the first finally step is killed; the offered second one passes.
        let mut r = Run::new(plan(&[RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                Input::Cancel,
                ended(Cause::Cancelled),
                checked(),
                Input::FinallyAccepted,
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Cancelled,
                reason: Some("finally-cancelled")
            })
        );
        // A finally step that failed before the cancel keeps the run failed.
        let mut r = Run::new(plan(&[RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                exited(false, &[]),
                checked(),
                Input::Cancel,
                ended(Cause::Cancelled),
            ],
        );
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("finally-failed")
            })
        );
        // A failed main phase stays failed (D66).
        let mut r = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(false, &[]),
                checked(),
                Input::Cancel,
                ended(Cause::Cancelled),
            ],
        );
        assert!(
            matches!(
                a.last(),
                Some(Action::End {
                    state: S::Failed,
                    ..
                })
            ),
            "{a:?}"
        );
    }

    #[test]
    fn an_offer_after_a_cancelled_finally_step_can_be_accepted_d66() {
        let mut r = Run::new(plan(&[RUN], &[(true, false), (true, false)]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[]),
                checked(),
                ended(Cause::Cancelled),
                checked(),
                Input::FinallyAccepted,
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(r.outcome(1), Some(StepOutcome::Cancelled));
        assert_eq!(r.outcome(2), Some(StepOutcome::Passed));
        assert!(matches!(a.last(), Some(Action::End { .. })), "{a:?}");
    }

    #[test]
    fn a_step_that_fails_before_spawn_is_not_spawned_and_finally_follows() {
        for (cause, reason) in [
            (Cause::Preamble, "preamble-failed"),
            (Cause::Journal, "journal-failed"),
            (Cause::Artifact, "artifact-missing"),
        ] {
            let mut r = Run::new(plan(&[RUN, RUN], &[(true, false)]));
            let a = feed(
                &mut r,
                vec![
                    Input::Approved,
                    Input::LocksAcquired,
                    checked(),
                    exited(true, &[]),
                    checked(),
                    ended(cause),
                    checked(),
                ],
            );
            assert_eq!(r.outcome(1), Some(StepOutcome::Failed));
            assert_eq!(r.reason(1), Some(reason));
            assert_eq!(
                a.last(),
                Some(&Action::StartStep),
                "{reason}: the always step runs"
            );
        }
        let mut first = Run::new(plan(&[RUN], &[(true, false)]));
        let a = feed(
            &mut first,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                ended(Cause::Preamble),
            ],
        );
        assert_eq!(
            first.outcome(1),
            Some(StepOutcome::Skipped),
            "nothing was spawned"
        );
        assert!(matches!(a.last(), Some(Action::End { .. })));
    }

    #[test]
    fn waivers_in_a_main_step_continue_the_run() {
        let mut r = Run::new(plan(&[RUN, RUN], &[]));
        let a = feed(
            &mut r,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[("a", true)]),
                Input::Waived { gate: "a".into() },
                checked(),
                exited(true, &[]),
            ],
        );
        assert_eq!(r.outcome(0), Some(StepOutcome::Waived));
        assert_eq!(
            a.last(),
            Some(&Action::End {
                state: S::Succeeded,
                reason: None
            })
        );
        let mut no = Run::new(plan(&[RUN, RUN], &[]));
        feed(
            &mut no,
            vec![
                Input::Approved,
                Input::LocksAcquired,
                checked(),
                exited(true, &[("a", true)]),
                Input::WaiverDeclined,
            ],
        );
        assert_eq!((no.state(), no.reason(0)), (S::Failed, Some("gate")));
        assert!(no.input(Input::StepApproved).is_err());
    }
}
