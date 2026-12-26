//! Refreshes of the probes (spec section 16; D146): the document the human approves for all runs
//! of a refresh at once.

use serde::{Deserialize, Serialize};

/// The format version of the refresh document and of a line in the history.
pub const REFRESH_SCHEMA: u32 = 1;

/// What the human approves: its sha256, over its canonical JSON, is what they type. It pins the
/// approval document of every run by that document's own sha256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshDocument {
    /// [`REFRESH_SCHEMA`].
    pub schema: u32,
    /// The refresh id.
    pub id: String,
    /// The runs, in the order they run: by probe id, then by value.
    pub runs: Vec<RefreshRun>,
    /// What was chosen and could not be prepared, in the same order.
    pub not_prepared: Vec<NotPrepared>,
}

/// One run of a refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshRun {
    /// The run.
    pub run: String,
    /// The probe's pipeline id.
    pub probe: String,
    /// The value of its `for_each`; null without one.
    pub value: Option<String>,
    /// The sha256 of the run's own approval document.
    pub approval_sha256: String,
}

/// A probe, or one value of it, that could not be prepared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotPrepared {
    /// The probe's pipeline id.
    pub probe: String,
    /// The value; null when the reason holds for the whole probe.
    pub value: Option<String>,
    /// Why. The details are shown to the operator and are in no file (D146).
    pub reason: WhyNot,
}

/// Why a probe could not be prepared: a closed set (section 16.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhyNot {
    /// The glob or the command gave no value.
    NoValues,
    /// The command failed or could not start.
    ChoicesFailed,
    /// The command timed out.
    ChoicesTimeout,
    /// The human cancelled the command.
    ChoicesCancelled,
    /// A duplicate, a `-`, or a value that a redaction rule changes.
    ChoicesInvalid,
    /// The command's output was not complete (D147).
    StreamLeftOpen,
    /// A lock of the command's executor is busy.
    LockBusy,
    /// The command's executor is in a blackout window.
    Blackout,
    /// The definitions did not pass the policy (D33).
    PolicyDefinitions,
    /// HEAD is not at the definitions commit (D31).
    PolicyHead,
    /// A tree is dirty.
    PolicyDirty,
    /// The dirty check failed.
    PolicyDirtyCheckFailed,
    /// git would run a filter.
    PolicyFilter,
    /// An executor check failed (D34).
    PolicyExecutorCheck,
    /// A lock name or a value that cannot be used.
    Invalid,
    /// Anything else.
    PrepareFailed,
}

impl WhyNot {
    /// Every reason.
    pub const ALL: [WhyNot; 16] = [
        WhyNot::NoValues,
        WhyNot::ChoicesFailed,
        WhyNot::ChoicesTimeout,
        WhyNot::ChoicesCancelled,
        WhyNot::ChoicesInvalid,
        WhyNot::StreamLeftOpen,
        WhyNot::LockBusy,
        WhyNot::Blackout,
        WhyNot::PolicyDefinitions,
        WhyNot::PolicyHead,
        WhyNot::PolicyDirty,
        WhyNot::PolicyDirtyCheckFailed,
        WhyNot::PolicyFilter,
        WhyNot::PolicyExecutorCheck,
        WhyNot::Invalid,
        WhyNot::PrepareFailed,
    ];

    /// The code, as every file and the page have it.
    pub fn as_str(self) -> &'static str {
        match self {
            WhyNot::NoValues => "no-values",
            WhyNot::ChoicesFailed => "choices-failed",
            WhyNot::ChoicesTimeout => "choices-timeout",
            WhyNot::ChoicesCancelled => "choices-cancelled",
            WhyNot::ChoicesInvalid => "choices-invalid",
            WhyNot::StreamLeftOpen => "stream-left-open",
            WhyNot::LockBusy => "lock-busy",
            WhyNot::Blackout => "blackout",
            WhyNot::PolicyDefinitions => "policy-definitions",
            WhyNot::PolicyHead => "policy-head",
            WhyNot::PolicyDirty => "policy-dirty",
            WhyNot::PolicyDirtyCheckFailed => "policy-dirty-check-failed",
            WhyNot::PolicyFilter => "policy-filter",
            WhyNot::PolicyExecutorCheck => "policy-executor-check",
            WhyNot::Invalid => "invalid",
            WhyNot::PrepareFailed => "prepare-failed",
        }
    }

    /// The reason for a refusal with this code; [`WhyNot::PrepareFailed`] for one that has no code
    /// of its own here.
    pub fn of(code: &str) -> WhyNot {
        let known = WhyNot::ALL.into_iter().find(|w| w.as_str() == code);
        known.unwrap_or(WhyNot::PrepareFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_is_written_as_its_code_and_an_unknown_one_is_the_rest() {
        for w in WhyNot::ALL {
            let json = serde_json::to_string(&w).unwrap_or_default();
            assert_eq!(json, format!("\"{}\"", w.as_str()));
            assert_eq!(WhyNot::of(w.as_str()), w);
        }
        assert_eq!(WhyNot::of("policy-refused"), WhyNot::PrepareFailed);
    }
}
