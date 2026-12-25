//! ordo-engine: the run state machine (spec section 11). Events in, actions out; no I/O, no
//! clock. [`Run`] drives pipelines: stages of run and approve steps, waivers, finally steps,
//! locks and the tree re-check before every run step. A block is a run of one run step
//! ([`BlockRun`]).
//!
//! Order for a block (spec 11.1, 11.2): approved, then locks (all or nothing; `blocked` while
//! busy), then the tree re-check at the actual start, then the step. A failed gate that is
//! waivable asks the human; any other failure ends the run.

mod run;

pub use run::{FinallyPlan, Plan, Planned, Run};

use ordo_model::record::{RunState, StepOutcome};

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The human approved the document.
    Approved,
    /// The human declined at approval.
    Declined,
    /// The run's locks were acquired.
    LocksAcquired,
    /// A lock is held by someone else.
    LocksBusy {
        /// The holder, for the operator.
        holder: String,
    },
    /// Taking the pipeline locks now could deadlock with other runs (D103).
    LockOrder {
        /// Those runs, for the operator.
        runs: String,
    },
    /// The locks could not be tried (an I/O error, not a busy lock).
    LocksFailed,
    /// The trees were re-checked at the actual start.
    TreesChecked {
        /// Whether HEAD or dirty status changed since approval.
        changed: bool,
    },
    /// The step ended.
    StepEnded(StepEnd),
    /// The human waived a failed waivable gate (the note is the caller's to record).
    Waived {
        /// The gate.
        gate: String,
    },
    /// The human declined to waive.
    WaiverDeclined,
    /// The human confirmed a cancel.
    Cancel,
    /// The human approved an approve step's document (D29).
    StepApproved,
    /// The human declined at an approve step (D29): handled as a cancel, the run is rejected.
    StepDeclined,
    /// The human accepted an offered finally step (D46).
    FinallyAccepted,
    /// The human did not accept an offered finally step: it is skipped.
    FinallyDeclined,
    /// No blackout window applies to the step now, or the human overrode it with a note
    /// (D49, D88).
    BlackoutClear,
    /// A blackout window applies to the step: it waits as `blocked`, reason `blackout`.
    BlackoutBlocked {
        /// When the window ends (RFC 3339 UTC).
        until: String,
    },
    /// The human gave the run the terminal (D104).
    TerminalGranted,
}

/// How a step ended, as the executor and the gate evaluation report it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepEnd {
    /// How the process ended.
    pub cause: Cause,
    /// Whether the executor is remote (a kill leaves the outcome unknown on the target).
    pub remote: bool,
    /// Whether rc matched `rc_expected`.
    pub rc_ok: bool,
    /// Failed gates, in declaration order.
    pub failed: Vec<FailedGate>,
    /// A step-level failure that is not a gate and not rc: a `::set` value (`value-has-cr`,
    /// `value-has-nul`) or a produced artifact (`artifact-missing`, D42). Never waivable.
    pub failure: Option<&'static str>,
}

/// How the step's process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// It exited by itself.
    Exited,
    /// The timeout killed it.
    Timeout,
    /// A cancel killed it.
    Cancelled,
    /// The hand-off failed; nothing ran.
    Handoff,
    /// The spawn failed; nothing ran.
    Spawn,
    /// The step text could not be filled or quoted at step start; nothing ran (D28).
    Preamble,
    /// The `step-started` journal event could not be written; nothing ran (section 12.1).
    Journal,
    /// A consumed artifact is missing or no longer hashes as produced; nothing ran (spec 11.8).
    Artifact,
}

/// A failed gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedGate {
    /// Its name.
    pub name: String,
    /// Whether the human may waive it.
    pub waivable: bool,
}

/// What the caller does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Acquire the run's locks, all or nothing.
    AcquireLocks,
    /// Show the holder; retry when the lock frees.
    WaitForLocks {
        /// The holder.
        holder: String,
    },
    /// Check the blackout windows for the step's resources (spec 11.2, D88).
    CheckBlackout,
    /// Wait as `blocked` until the window ends, then check again; the human may override with
    /// a note or cancel.
    WaitForBlackout {
        /// When the window ends (RFC 3339 UTC).
        until: String,
    },
    /// Re-check HEAD and dirty status of every execution tree against the approval.
    CheckTrees,
    /// Re-check them against what the finally offer just accepted showed (D123).
    CheckTreesSinceOffer,
    /// Wait, with nothing of the step started, until the human gives the run the terminal
    /// (D104).
    AwaitTerminal,
    /// The run gives the terminal back.
    ReleaseTerminal,
    /// Start the step.
    StartStep,
    /// Kill the running step's tree.
    KillStep,
    /// Ask the human to waive these gates (each with a note) or stop.
    AskWaiver {
        /// The failed waivable gates.
        gates: Vec<String>,
    },
    /// Release the run's locks.
    ReleaseLocks,
    /// Acquire the current step's own locks (step and executor locks the run does not hold
    /// yet), all or nothing (D48).
    AcquireStepLocks,
    /// Release the current step's own locks.
    ReleaseStepLocks,
    /// Show the current approve step's document and ask the human (D29).
    AskApproval,
    /// Offer the current finally step to the human (D46).
    AskFinally {
        /// Whether the tree re-check before it found a change (highlighted).
        tree_changed: bool,
        /// Whether it was accepted before, and the trees changed since (D123).
        again: bool,
    },
    /// The run is over.
    End {
        /// The terminal state.
        state: RunState,
        /// The run's reason code, when it did not succeed.
        reason: Option<&'static str>,
    },
}

/// An input the current state does not take.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("engine-unexpected: {input:?} in state {state:?}")]
pub struct Unexpected {
    /// The state.
    pub state: RunState,
    /// The input.
    pub input: Input,
}

/// A block run: a [`Run`] of one run step whose locks are all run-level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRun(Run);

impl Default for BlockRun {
    fn default() -> Self {
        BlockRun::new()
    }
}

impl BlockRun {
    /// A run whose document is shown to the human.
    pub fn new() -> BlockRun {
        BlockRun(Run::new(Plan::block()))
    }

    /// The same for a block whose step waits for the terminal before its spawn (D104).
    pub fn sharing_terminal() -> BlockRun {
        let mut plan = Plan::block();
        plan.terminal.insert(0);
        BlockRun(Run::new(plan))
    }

    /// The run's state.
    pub fn state(&self) -> RunState {
        self.0.state()
    }

    /// The step's outcome, once known.
    pub fn step_outcome(&self) -> Option<StepOutcome> {
        self.0.outcome(0)
    }

    /// The step's reason code, once known.
    pub fn step_reason(&self) -> Option<&'static str> {
        self.0.reason(0)
    }

    /// Takes one input; returns the actions to perform in order.
    pub fn input(&mut self, input: Input) -> Result<Vec<Action>, Unexpected> {
        self.0.input(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RunState as S;

    fn run(inputs: Vec<Input>) -> (BlockRun, Vec<Action>) {
        let mut r = BlockRun::new();
        let all = crate::run::tests::feed(&mut r.0, inputs);
        (r, all)
    }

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

    fn start() -> Vec<Input> {
        vec![
            Input::Approved,
            Input::LocksAcquired,
            Input::TreesChecked { changed: false },
        ]
    }

    #[test]
    fn a_passing_block_acquires_checks_runs_and_releases() {
        let mut inputs = start();
        inputs.push(exited(true, &[]));
        let (r, actions) = run(inputs);
        assert_eq!(
            actions,
            [
                Action::AcquireLocks,
                Action::CheckTrees,
                Action::StartStep,
                Action::ReleaseLocks,
                Action::End {
                    state: S::Succeeded,
                    reason: None
                },
            ]
        );
        assert_eq!(r.step_outcome(), Some(StepOutcome::Passed));
    }

    #[test]
    fn busy_locks_block_and_the_tree_check_follows_the_actual_start() {
        let (r, actions) = run(vec![
            Input::Approved,
            Input::LocksBusy {
                holder: "r-x".into(),
            },
            Input::LocksAcquired,
            Input::TreesChecked { changed: true },
        ]);
        assert_eq!(r.state(), S::Failed);
        assert_eq!(
            actions[1],
            Action::WaitForLocks {
                holder: "r-x".into()
            }
        );
        assert_eq!(
            actions.last(),
            Some(&Action::End {
                state: S::Failed,
                reason: Some("tree-changed")
            })
        );
        assert!(!actions.contains(&Action::StartStep));
    }

    #[test]
    fn rc_and_unwaivable_gates_fail_waivable_ones_ask() {
        let mut rc = start();
        rc.push(exited(false, &[("a", true)]));
        let (r, _) = run(rc);
        assert_eq!((r.state(), r.step_reason()), (S::Failed, Some("rc")));
        let mut hard = start();
        hard.push(exited(true, &[("a", true), ("b", false)]));
        assert_eq!(run(hard).0.step_reason(), Some("gate"));
        let mut soft = start();
        soft.push(exited(true, &[("a", true), ("b", true)]));
        soft.push(Input::Waived { gate: "a".into() });
        let (r, actions) = run(soft.clone());
        assert_eq!(r.state(), S::WaitingHuman);
        assert!(actions.contains(&Action::AskWaiver {
            gates: vec!["a".into(), "b".into()]
        }));
        soft.push(Input::Waived { gate: "b".into() });
        let (r, _) = run(soft);
        assert_eq!(
            (r.state(), r.step_outcome()),
            (S::Succeeded, Some(StepOutcome::Waived))
        );
    }

    #[test]
    fn cancel_and_timeout_on_a_remote_executor_leave_the_outcome_unknown() {
        let mut inputs = start();
        inputs.push(Input::Cancel);
        inputs.push(Input::StepEnded(StepEnd {
            cause: Cause::Cancelled,
            remote: true,
            rc_ok: false,
            failed: Vec::new(),
            failure: None,
        }));
        let (r, actions) = run(inputs);
        assert!(actions.contains(&Action::KillStep));
        assert_eq!(
            (r.state(), r.step_outcome()),
            (S::Cancelled, Some(StepOutcome::UnknownOnTarget))
        );
        let mut timeout = start();
        timeout.push(Input::StepEnded(StepEnd {
            cause: Cause::Timeout,
            remote: false,
            rc_ok: false,
            failed: Vec::new(),
            failure: None,
        }));
        let (r, _) = run(timeout);
        assert_eq!(
            (r.state(), r.step_outcome(), r.step_reason()),
            (S::Failed, Some(StepOutcome::Failed), Some("timeout"))
        );
    }

    #[test]
    fn a_set_value_with_cr_fails_the_step_even_when_rc_and_gates_pass() {
        let mut inputs = start();
        inputs.push(Input::StepEnded(StepEnd {
            cause: Cause::Exited,
            remote: false,
            rc_ok: true,
            failed: Vec::new(),
            failure: Some("value-has-cr"),
        }));
        let (r, _) = run(inputs);
        assert_eq!(
            (r.state(), r.step_reason()),
            (S::Failed, Some("value-has-cr"))
        );
    }

    #[test]
    fn declining_rejects_and_unexpected_inputs_are_errors() {
        let (r, actions) = run(vec![Input::Declined]);
        assert_eq!(r.state(), S::Rejected);
        assert_eq!(actions.len(), 1);
        let mut fresh = BlockRun::new();
        assert!(fresh.input(Input::Waived { gate: "x".into() }).is_err());
        assert!(
            fresh
                .input(Input::StepEnded(StepEnd {
                    cause: Cause::Exited,
                    remote: false,
                    rc_ok: true,
                    failed: Vec::new(),
                    failure: None,
                }))
                .is_err()
        );
    }
}
