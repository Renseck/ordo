//! Refreshes of the probes (spec section 16; D146): the document the human approves for all runs
//! of a refresh at once.

use serde::{Deserialize, Serialize};

use crate::facts::{Obligations, OperatorClient, Unreadable};
use crate::record::GateResult;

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

/// What became of a refresh that got as far as its document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefreshOutcome {
    /// The human typed the hash; written before the first run is created.
    Approved,
    /// The human declined: no result changes.
    Declined,
    /// No run could be prepared, so no hash was asked.
    NothingPrepared,
}

/// A line of the history, `refreshes.jsonl` (D146).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefreshLine {
    /// [`REFRESH_SCHEMA`].
    pub schema: u32,
    /// The refresh id.
    pub id: String,
    /// When.
    pub at: String,
    /// Who.
    pub by: String,
    /// The sha256 of the document.
    pub sha256: String,
    /// What became of it.
    pub outcome: RefreshOutcome,
    /// As in the document.
    pub runs: Vec<RefreshRun>,
    /// As in the document.
    pub not_prepared: Vec<NotPrepared>,
}

/// Why the history cannot be used. The human moves the file aside; ordo never repairs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryError {
    /// The file.
    pub path: String,
    /// The line, 1-based; null when it is not about one line.
    pub line: Option<u64>,
    /// What is wrong, without anything from the file.
    pub problem: String,
}

impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(n) => write!(f, "{}, line {n}: {}", self.path, self.problem),
            None => write!(f, "{}: {}", self.path, self.problem),
        }
    }
}

/// What the newest attempt of a probe and value came to (section 16.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProbeState {
    /// It succeeded.
    Succeeded,
    /// It failed.
    Failed,
    /// It was cancelled in a step.
    Cancelled,
    /// It was interrupted in a step.
    Interrupted,
    /// It was cancelled or interrupted before a step started.
    NotRun,
    /// It runs now.
    Running,
    /// Its refresh runs, and it has not started.
    Waiting,
    /// It did not end and its operator client is gone.
    ClientDied,
    /// It did not end, and whether its operator client lives cannot be seen here (D15).
    ClientUnknown,
    /// It could not be prepared.
    NotPrepared,
    /// An approved refresh names a run that does not exist.
    NoRecord,
    /// Its journal or record cannot be read.
    Unreadable,
}

impl ProbeState {
    /// The state for a human.
    pub fn text(self) -> &'static str {
        match self {
            ProbeState::Succeeded => "succeeded",
            ProbeState::Failed => "failed",
            ProbeState::Cancelled => "cancelled",
            ProbeState::Interrupted => "interrupted",
            ProbeState::NotRun => "not run",
            ProbeState::Running => "running",
            ProbeState::Waiting => "waiting",
            ProbeState::ClientDied => {
                "the operator client died; the outcome is recorded at the next start"
            }
            ProbeState::ClientUnknown => "operator client status unknown",
            ProbeState::NotPrepared => "not prepared",
            ProbeState::NoRecord => "no record of this attempt",
            ProbeState::Unreadable => "its journal or record cannot be read",
        }
    }
}

/// Why a result is stale (section 16.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stale {
    /// The history cannot be read, or is missing.
    HistoryUnreadable,
    /// There is no attempt.
    NoAttempt,
    /// No line of the history names its refresh.
    NotInHistory,
    /// It did not end and its operator client is gone.
    ClientDied,
    /// It did not end and nobody can tell whether its operator client lives.
    ClientUnknown,
    /// Its journal or record cannot be read.
    RunUnreadable,
    /// It did not start.
    NotStarted,
    /// It started in the future.
    FutureStart,
    /// It is as old as `stale_after`, or older.
    Age,
    /// The definition changed since.
    DefinitionChanged,
    /// The value is not found any more.
    NotListed,
    /// The probe is not defined any more.
    NotDefined,
}

impl Stale {
    /// The reason for a human.
    pub fn text(self) -> &'static str {
        match self {
            Stale::HistoryUnreadable => "the refresh history cannot be read",
            Stale::NoAttempt => "never refreshed",
            Stale::NotInHistory => "not in the refresh history",
            Stale::ClientDied => "its operator client died",
            Stale::ClientUnknown => "operator client status unknown",
            Stale::RunUnreadable => "its journal or record cannot be read",
            Stale::NotStarted => "it did not start",
            Stale::FutureStart => "dated in the future: check the clock",
            Stale::Age => "older than stale_after",
            Stale::DefinitionChanged => "the definition changed since",
            Stale::NotListed => "no longer listed",
            Stale::NotDefined => "no longer defined",
        }
    }
}

/// Whether a value is still one of its probe's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Listed {
    /// It is.
    Yes,
    /// It is not.
    No,
    /// Only a command can tell, or the values cannot be found.
    Unknown,
}

/// A gate of a probe's run, as the agent may see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeGate {
    /// The step.
    pub step: String,
    /// The gate.
    pub name: String,
    /// Whether it passed.
    pub result: GateResult,
    /// Its actual value; null when withheld or missing.
    pub actual: Option<serde_json::Value>,
}

/// An info of a probe's run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeInfo {
    /// The step.
    pub step: String,
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
}

/// One attempt at a probe and value, as the agent may see it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProbeAttempt {
    /// Its run; null when none was made for it.
    pub run: Option<String>,
    /// Its refresh.
    pub refresh: Option<String>,
    /// What it came to; null when there is no attempt.
    pub state: Option<ProbeState>,
    /// Why, as a code.
    pub reason: Option<String>,
    /// When it started.
    pub started: Option<String>,
    /// When it ended.
    pub ended: Option<String>,
    /// Whether `gates` has the actual values and `infos` is what the run told. Else they are withheld,
    /// or there is no record.
    pub released: bool,
    /// The gates.
    pub gates: Vec<ProbeGate>,
    /// The infos.
    pub infos: Vec<ProbeInfo>,
}

/// The result of one probe and value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResultFacts {
    /// The value; null without `for_each`, or when no value is known.
    pub value: Option<String>,
    /// Whether it is still a value of the probe.
    pub listed: Listed,
    /// For a value of a command: when a refresh found it last.
    pub last_seen: Option<String>,
    /// How long ago the newest attempt started.
    pub age_seconds: Option<i64>,
    /// Whether it is stale.
    pub stale: bool,
    /// Why.
    pub stale_because: Vec<Stale>,
    /// The newest attempt, which counts.
    #[serde(flatten)]
    pub newest: ProbeAttempt,
    /// The one before it.
    pub previous: Option<ProbeAttempt>,
}

/// One probe on the status page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeFacts {
    /// Its pipeline id.
    pub id: String,
    /// Its title; null for one that is no longer defined.
    pub title: Option<String>,
    /// Whether it is still defined.
    pub defined: bool,
    /// Its `stale_after`.
    pub stale_after: Option<String>,
    /// Why its values cannot be found, when they cannot.
    pub values_error: Option<String>,
    /// Per value.
    pub results: Vec<ResultFacts>,
}

/// `ordo status --probes` (section 16.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbesPage {
    /// [`crate::facts::SCHEMA`].
    pub schema: u32,
    /// The project id.
    pub project: String,
    /// Always false: ordo cannot verify that a probe only reads (D10).
    pub read_only_verified: bool,
    /// Whether an operator client runs.
    pub operator_client: OperatorClient,
    /// Why the history cannot be used; null when it can.
    pub history_error: Option<HistoryError>,
    /// The probes that are defined, then the others.
    pub probes: Vec<ProbeFacts>,
    /// Runs that cannot be read, of a probe or not: that cannot be read either.
    pub unreadable_runs: Vec<Unreadable>,
    /// The open obligations.
    pub obligations: Obligations,
    /// The operator client's lock could not be probed: `operator_client` is then a guess.
    #[serde(skip)]
    pub lock_error: Option<String>,
    /// Releases and outputs that no longer match their hash.
    #[serde(skip)]
    pub warnings: Vec<String>,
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
