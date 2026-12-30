//! `record.json`, record_schema 1 (spec section 12.3).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::{GateSpec, ParsedValue};
use crate::pipeline::ParserKind;
use crate::project::Handoff;

/// What a run executes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    /// A pipeline run (P1).
    Pipeline,
    /// An ad-hoc block.
    Block,
    /// A probe run (P3).
    Probe,
}

/// Run states (spec section 11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Submitted, not yet taken by the human.
    Queued,
    /// Approved, waiting for its start.
    AwaitingStart,
    /// Approved with a refresh, and nothing of it started yet. A reading of the journal only: no
    /// record has it, so a record with it is refused and the schema does not list it (D161).
    #[serde(skip_deserializing)]
    #[schemars(skip)]
    Waiting,
    /// Waiting for a lock or a blackout window.
    Blocked,
    /// A step is running.
    Running,
    /// Waiting for the human (approve step, waiver stop, finally offer).
    WaitingHuman,
    /// Every step passed or was waived.
    Succeeded,
    /// A step failed.
    Failed,
    /// The human cancelled it.
    Cancelled,
    /// The operator client died during the run.
    Interrupted,
    /// The human declined it.
    Rejected,
    /// The agent withdrew it before it started.
    Withdrawn,
}

impl RunState {
    /// Every state, in the order of a run.
    pub const ALL: [RunState; 12] = [
        RunState::Queued,
        RunState::AwaitingStart,
        RunState::Waiting,
        RunState::Blocked,
        RunState::Running,
        RunState::WaitingHuman,
        RunState::Succeeded,
        RunState::Failed,
        RunState::Cancelled,
        RunState::Interrupted,
        RunState::Rejected,
        RunState::Withdrawn,
    ];

    /// Whether the state is terminal.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunState::Succeeded
                | RunState::Failed
                | RunState::Cancelled
                | RunState::Interrupted
                | RunState::Rejected
                | RunState::Withdrawn
        )
    }

    /// The state's name as written in records.
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::AwaitingStart => "awaiting_start",
            RunState::Waiting => "waiting",
            RunState::Blocked => "blocked",
            RunState::Running => "running",
            RunState::WaitingHuman => "waiting_human",
            RunState::Succeeded => "succeeded",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
            RunState::Interrupted => "interrupted",
            RunState::Rejected => "rejected",
            RunState::Withdrawn => "withdrawn",
        }
    }
}

/// Step outcomes (spec section 11.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepOutcome {
    /// rc matched and every gate passed.
    Passed,
    /// rc or a gate failed, or the step could not start.
    Failed,
    /// A failed gate was waived.
    Waived,
    /// Not run.
    Skipped,
    /// Killed by the human.
    Cancelled,
    /// The operator client died while it ran.
    Interrupted,
    /// A remote step was killed or interrupted: the outcome on the target is unknown.
    UnknownOnTarget,
}

impl StepOutcome {
    /// The outcome's name as written in records.
    pub fn as_str(self) -> &'static str {
        match self {
            StepOutcome::Passed => "passed",
            StepOutcome::Failed => "failed",
            StepOutcome::Waived => "waived",
            StepOutcome::Skipped => "skipped",
            StepOutcome::Cancelled => "cancelled",
            StepOutcome::Interrupted => "interrupted",
            StepOutcome::UnknownOnTarget => "unknown_on_target",
        }
    }
}

/// Where the definition came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DefinitionSource {
    /// Blobs at the policy ref (P1).
    Ref,
    /// The working tree (P1).
    Worktree,
    /// A queued submission.
    Submission,
    /// The stored approval document of an interrupted run (spec 11.6, D47).
    Recovery,
}

/// The definition a run executed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    /// The source.
    pub source: DefinitionSource,
    /// The policy ref.
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    /// The commit at the ref.
    pub commit: Option<String>,
    /// Blob ids per definition file.
    pub blobs: BTreeMap<String, String>,
    /// The sha256 of the submission file as queued.
    pub submission_sha256: Option<String>,
    /// The submission's `submitted_by`.
    pub submitted_by: Option<String>,
    /// The submission's `context`.
    pub context: Option<String>,
    /// The interrupted run a recovery run recovers (D47).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovers: Option<String>,
}

/// Whether an executor has an execution tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TreeKind {
    /// A git working tree, checked at approval and start.
    Git,
    /// No execution tree: only the step text is pinned.
    None,
}

/// The dirty-policy outcome for a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PolicyOutcome {
    /// Clean, or dirty under `allow`.
    Pass,
    /// Dirty under `flag`.
    Flag,
    /// Dirty under `refuse`.
    Refuse,
}

/// One execution tree's state at approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeRecord {
    /// The executor.
    pub executor: String,
    /// Whether there is a tree.
    pub tree: TreeKind,
    /// The workdir.
    pub workdir: Option<String>,
    /// HEAD's commit id.
    pub head: Option<String>,
    /// Whether the tree was dirty; `None` when not checked.
    pub dirty: Option<bool>,
    /// The ignore globs applied.
    pub dirty_ignore: Vec<String>,
    /// Filter drivers the check ran.
    pub filters_ran: Vec<String>,
    /// Filter drivers a tracked path references through `.gitattributes` but no config level
    /// defines; git runs no filter for them.
    pub filters_undefined: Vec<String>,
    /// Whether global git config applied to the check.
    pub global_config: bool,
    /// The policy outcome; `None` when not checked.
    pub policy: Option<PolicyOutcome>,
    /// git's message (or ordo's) when the dirty check failed or refused a filter (D16).
    pub error: Option<String>,
    /// The tree's gitlinks as `<path> <commit>`: listed at approval, not pinned (D61).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gitlinks: Vec<String>,
}

/// A lint shown at approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalLint {
    /// `info` or `warn`.
    pub severity: String,
    /// The message.
    pub message: String,
    /// The script line, 1-based, when the lint is per line.
    pub line: Option<u32>,
}

/// One human approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// `run`, `step:<id>`, `waiver:<step>/<gate>`, `finally:<id>`, `override:<step>`,
    /// `choices:<input>` or `override:choices:<input>`.
    pub what: String,
    /// The OS user and the client.
    pub by: String,
    /// When.
    pub at: String,
    /// The approval document's sha256.
    pub sha256: String,
    /// Lints shown.
    pub lints: Vec<ApprovalLint>,
    /// The human's note: a blackout override's (`override:<step>`, D49).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// An executor as snapshotted at approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutorRecord {
    /// The sha256 of the executor table as loaded.
    pub snapshot_sha256: String,
    /// Whether its check ran and passed.
    pub verified: bool,
    /// The executor check's result (D34, D87).
    #[serde(default)]
    pub check: CheckState,
    /// The check's exit code, when it exited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_rc: Option<i32>,
    /// The check's stdout then stderr, redacted; withheld from the agent (D93).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_output: Option<String>,
    /// Why the check failed or did not run (timeout, spawn error, busy lock, policy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_detail: Option<String>,
}

/// An executor check's result (D34, D87).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    /// The check exited 0.
    Passed,
    /// The check exited non-zero, timed out, did not spawn or found a lock busy.
    Failed,
    /// No check ran: the executor has none, or the definitions did not pass the policy (D33).
    #[default]
    None,
}

impl CheckState {
    /// The wire form.
    pub fn as_str(self) -> &'static str {
        match self {
            CheckState::Passed => "passed",
            CheckState::Failed => "failed",
            CheckState::None => "none",
        }
    }
}

/// A gate's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GateResult {
    /// Passed.
    Pass,
    /// Failed.
    Fail,
    /// Failed and waived.
    Waived,
}

/// One evaluated gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GateRecord {
    /// The value's name.
    pub name: String,
    /// `contract` or `parser:<name>`.
    pub source: String,
    /// The gate as declared.
    pub declared: GateSpec,
    /// The gate with references resolved; `None` when a reference did not resolve.
    pub resolved: Option<GateSpec>,
    /// The actual value (redacted; a parser set as an array, each element redacted, D78);
    /// `None` when missing.
    pub actual: Option<ParsedValue>,
    /// The result.
    pub result: GateResult,
    /// Why it failed, when it did.
    pub reason: Option<String>,
    /// The line in the normalised stream, 1-based.
    pub line: Option<u64>,
    /// Whether an input of the operand was a waived gate.
    pub input_waived: bool,
    /// The waiver, when waived.
    pub waiver: Option<Waiver>,
}

/// A waiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    /// The mandatory note.
    pub note: String,
    /// Who.
    pub by: String,
    /// When.
    pub at: String,
}

/// A name and a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NameValue {
    /// The name.
    pub name: String,
    /// The value (redacted).
    pub value: String,
}

/// A warning with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Warning {
    /// The kebab-case code, e.g. `foreign-nonce`.
    pub code: String,
    /// Detail.
    pub detail: String,
}

/// An artifact produced or consumed by a step (P1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRecord {
    /// The artifact name.
    pub name: String,
    /// Its sha256; absent when it was not hashed (D194).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// `produced` or `consumed`.
    pub role: String,
    /// Whether it was deleted.
    pub deleted: bool,
    /// Whether it is sensitive: deleted after the finally steps (spec 11.8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sensitive: bool,
    /// How the deletion went, when it was attempted: `already-absent` (D85), or why it
    /// failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// How a parser of a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ParserOutcome {
    /// It produced values.
    Parsed,
    /// It failed: its gates failed with `parser-error`.
    ParserError,
    /// It did not run (D42): its gates failed with `parser-not-run`.
    ParserNotRun,
}

/// One parser of a step (spec 12.3, D45).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParserRecord {
    /// Which parser.
    pub parser: ParserKind,
    /// How it ended.
    pub outcome: ParserOutcome,
    /// The parser error, when it failed (never quotes the parsed input).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A parser script's final text (redacted, D82); absent for a scriptless parser and for one
    /// that did not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A parser script's rc; absent when it did not exit by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rc: Option<i32>,
    /// A parser script's stored stderr, `steps/<n>/parser-<k>.err.raw` (D45); its stdout is
    /// never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<OutputSummary>,
}

/// The tz database version (D94).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TzdbRecord {
    /// The IANA version, e.g. `2026f`; absent when the bundle does not state it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iana: Option<String>,
    /// The jiff-tzdb crate version.
    pub crate_version: String,
}

/// One `choices.command` run (D36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChoicesRecord {
    /// The input.
    pub input: String,
    /// The executor that ran it.
    pub executor: String,
    /// The approved text: preamble (helpers, `init`, `ORDO_RUN_ID`) and script.
    pub text: String,
    /// The rc; absent when it did not exit by itself or did not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rc: Option<i32>,
    /// Why it failed, as a stable code; absent when it gave values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Its normalised stdout, redacted; withheld from the agent before release (D93).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Its stored stderr, `choices/<input>/err.raw`; withheld before release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<OutputSummary>,
    /// The values it gave (they are inputs: never withheld).
    pub values: Vec<String>,
}

/// One stored stream's summary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutputSummary {
    /// Stored bytes.
    pub bytes: u64,
    /// LF count.
    pub lines: u64,
    /// The sha256 of the stored file.
    pub sha256: String,
}

/// The stored streams of a step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outputs {
    /// `out.raw` (stdout, or the merged tty stream).
    pub out: OutputSummary,
    /// `err.raw`.
    pub err: OutputSummary,
}

/// How a step's I/O was connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Io {
    /// Pipes.
    Pipe,
    /// ConPTY.
    Conpty,
    /// A Unix PTY.
    UnixPty,
}

/// The step types (closed set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StepType {
    /// Executes a script.
    Run,
    /// Waits for the human (P1).
    Approve,
}

/// One step of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepRecord {
    /// 1-based step number.
    pub n: u32,
    /// The stage (pipelines).
    pub stage: Option<String>,
    /// The step id.
    pub id: String,
    /// The step type.
    #[serde(rename = "type")]
    pub step_type: StepType,
    /// The executor; absent when no process ran (approve steps, steps never spawned; D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executor: Option<String>,
    /// The hand-off used; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Handoff>,
    /// The sha256 of the hand-off file's bytes as written, byte order mark included (file
    /// hand-off).
    pub handoff_sha256: Option<String>,
    /// The hand-off file's encoding (file hand-off, D26).
    pub handoff_encoding: Option<crate::project::FileEncoding>,
    /// The I/O mode; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub io: Option<Io>,
    /// The step text, preamble plus script (redacted).
    pub text: String,
    /// When it started.
    pub started: Option<String>,
    /// When it ended.
    pub ended: Option<String>,
    /// The expected rc.
    pub rc_expected: i32,
    /// The actual rc; `None` when killed or not run.
    pub rc: Option<i32>,
    /// Whether ordo killed it; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killed: Option<bool>,
    /// The outcome.
    pub outcome: Option<StepOutcome>,
    /// Why it failed, when it did: a stable code (`rc`, `gate`, `timeout`, `spawn`, ...).
    pub reason: Option<String>,
    /// The locks it held.
    pub locks: Vec<String>,
    /// The normaliser version; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normaliser: Option<u32>,
    /// The no-gates reason, when declared.
    pub no_gates: Option<String>,
    /// Gates.
    pub gates: Vec<GateRecord>,
    /// Values parsers exposed (redacted; sets as arrays, D78).
    pub parsed: BTreeMap<String, ParsedValue>,
    /// The step's parsers in declaration order (D42, D45); absent when it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parsers: Vec<ParserRecord>,
    /// `::info` values.
    pub infos: Vec<NameValue>,
    /// `::set` values.
    pub vars: Vec<NameValue>,
    /// Warnings.
    pub warnings: Vec<Warning>,
    /// Redaction counts per rule.
    pub redactions: BTreeMap<String, u64>,
    /// Replacement characters from lossy decoding; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lossy_chars: Option<u64>,
    /// Artifacts.
    pub artifacts: Vec<ArtifactRecord>,
    /// The stored streams; absent when no process ran (D72).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Outputs>,
}

/// Obligations opened and closed by the run (P1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObligationsRecord {
    /// Opened.
    pub opened: Vec<String>,
    /// Closed.
    pub closed: Vec<String>,
}

/// The human's release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// Who.
    pub by: String,
    /// When.
    pub at: String,
    /// The sha256 of `record.json` with `release` set to null.
    pub sha256: String,
}

/// Where a run's cancel came from (D107).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CancelSource {
    /// The operator client that ran it.
    Console,
    /// A request by `ordo cancel`.
    Request,
}

/// Who asked for a cancel from outside, as they said: nothing here is verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requester {
    /// The OS user.
    pub by: String,
    /// The process id.
    pub pid: u32,
    /// The terminal, when it has a name.
    pub tty: Option<String>,
    /// Always false: the labels are the requester's own.
    pub verified: bool,
}

/// How a run was cancelled (D107).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelRecord {
    /// The operator client or a request.
    pub source: CancelSource,
    /// When it was applied (UTC, RFC 3339).
    pub at: String,
    /// The operator, or the requester's label.
    pub by: String,
    /// The requester's labels, for a request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requester: Option<Requester>,
}

/// The refresh a run belongs to (D146).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshRef {
    /// The refresh id.
    pub id: String,
    /// The sha256 of the refresh document that the human approved.
    pub sha256: String,
}

/// The probe a run of kind `probe` ran (spec section 16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeRef {
    /// The probe's pipeline id.
    pub id: String,
    /// The value of its `for_each`; null without one.
    #[serde(default)]
    pub value: Option<String>,
    /// The sha256 over the pipeline file, its scripts and its executors as the run used them.
    pub definition_sha256: String,
}

/// The whole record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunRecord {
    /// The record format version.
    pub record_schema: u32,
    /// The ordo version that wrote it.
    pub ordo_version: String,
    /// The run id.
    pub run: String,
    /// The project id.
    pub project: String,
    /// The run kind.
    pub kind: RunKind,
    /// The title.
    pub title: String,
    /// The state.
    pub state: RunState,
    /// Why it ended this way, as a stable code.
    pub reason: Option<String>,
    /// Whether the record needs a release before the agent reads output.
    pub release_required: bool,
    /// Created (UTC, RFC 3339).
    pub created: String,
    /// Started.
    pub started: Option<String>,
    /// Ended.
    pub ended: Option<String>,
    /// Monotonic duration.
    pub duration_ms: Option<u64>,
    /// The definition.
    pub definition: Definition,
    /// Execution trees.
    pub trees: Vec<TreeRecord>,
    /// Approvals.
    pub approvals: Vec<Approval>,
    /// Inputs (P1).
    pub inputs: BTreeMap<String, String>,
    /// Executor snapshots.
    pub executors: BTreeMap<String, ExecutorRecord>,
    /// Steps.
    pub steps: Vec<StepRecord>,
    /// Finally steps (P1).
    pub finally: Vec<StepRecord>,
    /// The bundled tz database blackout windows were evaluated with (D94).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tzdb: Option<TzdbRecord>,
    /// The `choices.command` runs of the input form, in the order they ran (D36).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<ChoicesRecord>,
    /// Obligations (P1).
    pub obligations: ObligationsRecord,
    /// The run's first cancel, when it was cancelled (D107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<CancelRecord>,
    /// The refresh the run belongs to (D146).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<RefreshRef>,
    /// What a run of kind `probe` probed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeRef>,
    /// The run that holds the record of the choices command that gave the probe's value (D149).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices_run: Option<String>,
    /// The release, once released.
    pub release: Option<Release>,
}
