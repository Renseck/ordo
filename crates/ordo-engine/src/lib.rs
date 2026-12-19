//! ordo-engine: the run state machine (spec section 11). Events in, actions out; no I/O, no
//! clock. P0 drives block runs: one run step, its gates and waivers, locks and the tree re-check.
//!
//! Order for a block (spec 11.1, 11.2): approved, then locks (all or nothing; `blocked` while
//! busy), then the tree re-check at the actual start, then the step. A failed gate that is
//! waivable asks the human; any other failure ends the run.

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
    /// A `::set` value that fails the step (`value-has-cr`, `value-has-nul`).
    pub bad_value: Option<&'static str>,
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
    /// Re-check HEAD and dirty status of every execution tree.
    CheckTrees,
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

/// A block run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRun {
    state: RunState,
    locked: bool,
    step: Option<StepOutcome>,
    step_reason: Option<&'static str>,
    pending: Vec<String>,
    cancelling: bool,
}

impl Default for BlockRun {
    fn default() -> Self {
        BlockRun::new()
    }
}

impl BlockRun {
    /// A run whose document is shown to the human.
    pub fn new() -> BlockRun {
        BlockRun {
            state: RunState::AwaitingStart,
            locked: false,
            step: None,
            step_reason: None,
            pending: Vec::new(),
            cancelling: false,
        }
    }

    /// The run's state.
    pub fn state(&self) -> RunState {
        self.state
    }

    /// The step's outcome, once known.
    pub fn step_outcome(&self) -> Option<StepOutcome> {
        self.step
    }

    /// The step's reason code, once known.
    pub fn step_reason(&self) -> Option<&'static str> {
        self.step_reason
    }

    fn end(&mut self, state: RunState, reason: Option<&'static str>) -> Vec<Action> {
        self.state = state;
        let mut actions = Vec::new();
        if self.locked {
            self.locked = false;
            actions.push(Action::ReleaseLocks);
        }
        actions.push(Action::End { state, reason });
        actions
    }

    fn step_ended(&mut self, end: StepEnd) -> Vec<Action> {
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
            Cause::Exited if end.bad_value.is_some() => {
                (StepOutcome::Failed, end.bad_value.unwrap_or("value"))
            }
            Cause::Exited if !end.rc_ok => (StepOutcome::Failed, "rc"),
            Cause::Exited if end.failed.iter().any(|g| !g.waivable) => {
                (StepOutcome::Failed, "gate")
            }
            Cause::Exited if !end.failed.is_empty() => {
                self.state = RunState::WaitingHuman;
                self.pending = end.failed.into_iter().map(|g| g.name).collect();
                return vec![Action::AskWaiver {
                    gates: self.pending.clone(),
                }];
            }
            Cause::Exited => {
                self.step = Some(StepOutcome::Passed);
                return self.end(RunState::Succeeded, None);
            }
        };
        self.step = Some(outcome);
        self.step_reason = Some(reason);
        let state = if end.cause == Cause::Cancelled {
            RunState::Cancelled
        } else {
            RunState::Failed
        };
        self.end(state, Some(reason))
    }

    /// Takes one input; returns the actions to perform in order.
    pub fn input(&mut self, input: Input) -> Result<Vec<Action>, Unexpected> {
        use RunState as S;
        let actions = match (self.state, &input) {
            (S::AwaitingStart, Input::Approved) => vec![Action::AcquireLocks],
            (S::AwaitingStart, Input::Declined) => self.end(S::Rejected, Some("declined")),
            (S::AwaitingStart | S::Blocked, Input::LocksBusy { holder }) => {
                self.state = S::Blocked;
                vec![Action::WaitForLocks {
                    holder: holder.clone(),
                }]
            }
            (S::AwaitingStart | S::Blocked, Input::LocksAcquired) => {
                self.locked = true;
                self.state = S::Running;
                vec![Action::CheckTrees]
            }
            (S::Blocked, Input::Cancel) => self.end(S::Cancelled, Some("cancelled")),
            (S::Running, Input::TreesChecked { changed: true }) if self.step.is_none() => {
                self.end(S::Failed, Some("tree-changed"))
            }
            (S::Running, Input::TreesChecked { changed: false }) if self.step.is_none() => {
                vec![Action::StartStep]
            }
            (S::Running, Input::Cancel) if !self.cancelling => {
                self.cancelling = true;
                vec![Action::KillStep]
            }
            (S::Running, Input::StepEnded(end)) => self.step_ended(end.clone()),
            (S::WaitingHuman, Input::Waived { gate }) if self.pending.contains(gate) => {
                self.pending.retain(|g| g != gate);
                if !self.pending.is_empty() {
                    return Ok(Vec::new());
                }
                self.step = Some(StepOutcome::Waived);
                self.end(S::Succeeded, None)
            }
            (S::WaitingHuman, Input::WaiverDeclined) => {
                self.step = Some(StepOutcome::Failed);
                self.step_reason = Some("gate");
                self.end(S::Failed, Some("gate"))
            }
            (S::WaitingHuman, Input::Cancel) => {
                self.step = Some(StepOutcome::Failed);
                self.step_reason = Some("gate");
                self.end(S::Cancelled, Some("cancelled"))
            }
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
mod tests {
    use super::*;
    use RunState as S;

    fn run(inputs: Vec<Input>) -> (BlockRun, Vec<Action>) {
        let mut r = BlockRun::new();
        let mut all = Vec::new();
        for i in inputs {
            all.extend(r.input(i).unwrap_or_else(|e| panic!("{e}")));
        }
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
            bad_value: None,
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
            bad_value: None,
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
            bad_value: None,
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
            bad_value: Some("value-has-cr"),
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
                    bad_value: None,
                }))
                .is_err()
        );
    }
}
