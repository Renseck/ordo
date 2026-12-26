//! The exit-code table (spec section 13.3, decision D12). Gaps are reserved; a code is never
//! reused for another meaning.

use std::process::ExitCode;

/// Every exit code ordo uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Done; `wait`/`approve`: the run succeeded.
    Ok = 0,
    /// `wait`/`approve`: the run failed.
    Failed = 1,
    /// Usage error.
    Usage = 2,
    /// `wait`/`approve`: the run was cancelled.
    Cancelled = 3,
    /// `wait`/`approve`: interrupted, `unknown_on_target`, or the operator client died.
    Interrupted = 4,
    /// `wait`/`approve`: rejected (the human declined) or withdrawn.
    Rejected = 5,
    /// `wait`: timeout before the condition held.
    Timeout = 6,
    /// Output withheld (not released).
    Withheld = 8,
    /// Invalid definition, config or submission.
    Invalid = 10,
    /// Policy refusal (ref, dirty, forbid, git filter, executor check, definitions).
    Policy = 11,
    /// Not found; `dismiss`: the obligation is not open.
    NotFound = 12,
    /// Project or state error.
    State = 13,
    /// Operator command refused in an agent context.
    AgentContext = 14,
    /// Internal error.
    Internal = 70,
}

impl Exit {
    /// The numeric code.
    pub fn code(self) -> u8 {
        self as u8
    }

    /// What `ordo help exit-codes` says of the codes that are not in the table.
    pub const GAPS: &'static str =
        "Gaps (7, 9, 15-69, 71 and up) are reserved; codes are never reused.";

    /// Every code with its meaning, in order: the table `ordo help exit-codes` prints.
    pub const TABLE: &'static [(Exit, &'static str)] = &[
        (Exit::Ok, "done; wait/approve: run succeeded"),
        (
            Exit::Failed,
            "wait/approve: run failed; refresh: a run failed or was cancelled, or a probe was not prepared",
        ),
        (Exit::Usage, "usage error"),
        (
            Exit::Cancelled,
            "wait/approve: run cancelled; refresh: all of it was cancelled",
        ),
        (
            Exit::Interrupted,
            "wait/approve: interrupted, unknown_on_target, or the operator client died during the run",
        ),
        (
            Exit::Rejected,
            "wait/approve: rejected (the human declined) or withdrawn; after a decline at an approve step, earlier steps may have run and the record lists them (D29); dismiss: no note, nothing dismissed (D90); refresh: declined",
        ),
        (Exit::Timeout, "wait: timeout before the condition held"),
        (Exit::Withheld, "output withheld (not released)"),
        (
            Exit::Invalid,
            "invalid definition, config or submission; wait/approve: the block was invalid when taken",
        ),
        (
            Exit::Policy,
            "policy refusal (ref, dirty, forbid, git filter, HEAD not at the definitions commit (D31), failed executor check (D34), definitions not from a ref (D33), a choices command with definitions that did not pass the policy); wait/approve: the policy refused the run when it was taken",
        ),
        (
            Exit::NotFound,
            "not found; dismiss: the obligation is not open (D90)",
        ),
        (
            Exit::State,
            "project or state error (no project, state dir unreachable, read-only state dir for a write, WSL without state_dir, collision, second operator client, release refused on a raw-file hash mismatch (D54)); wait/approve: a tty block refused without the operator client's own job (D27)",
        ),
        (
            Exit::AgentContext,
            "operator command refused in an agent context",
        ),
        (Exit::Internal, "internal error"),
    ];
}

impl From<Exit> for ExitCode {
    fn from(e: Exit) -> ExitCode {
        ExitCode::from(e.code())
    }
}

/// A command's failure: an exit code and one diagnostic line (printed `ordo: <message>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    /// The exit code.
    pub exit: Exit,
    /// The message.
    pub message: String,
}

impl Fail {
    /// A failure with `exit` and `message`.
    pub fn new(exit: Exit, message: impl Into<String>) -> Fail {
        Fail {
            exit,
            message: message.into(),
        }
    }
}

/// A command's result: the exit code on success (`wait` maps outcomes to codes).
pub type CmdResult = Result<Exit, Fail>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_lists_each_code_once_in_order_and_skips_the_reserved_gaps() {
        let codes: Vec<u8> = Exit::TABLE.iter().map(|(e, _)| e.code()).collect();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 70]);
    }
}
