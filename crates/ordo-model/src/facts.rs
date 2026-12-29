//! What the read commands know (D101, spec 13.1): the facts of `status`, `doctor`, `wait`,
//! `runs`, `executors` and `pipelines` as types. The command line and the console show the same
//! values; `--json` prints them as serialised here. Fields that are not serialised carry read
//! errors which the JSON does not have.

use schemars::JsonSchema;
use serde::Serialize;

use crate::claude::ClaudeFacts;
use crate::pipeline::{InputType, PipelineKind};
use crate::project::{Dialect, Handoff, Os, Target};
use crate::record::RunState;

/// The schema major of the JSON these types make.
pub const SCHEMA: u32 = 1;

/// A sensitive artifact that is not known to be deleted (spec 11.8, D85).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Leftover {
    /// The run.
    pub run: String,
    /// The producing step's number.
    pub n: u32,
    /// The artifact's name.
    pub name: String,
    /// Why it is left: the last attempt's detail.
    pub detail: Option<String>,
}

/// A run, or the runs directory, that could not be read: its sensitive artifacts are unknown,
/// so it is listed, never taken as clean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Unreadable {
    /// The run; `None` when the runs directory itself could not be listed.
    pub run: Option<String>,
    /// What could not be read, and why.
    pub detail: String,
}

impl Unreadable {
    /// The line `status`, `doctor` and the start's recovery report print.
    pub fn line(&self) -> String {
        match &self.run {
            Some(run) => format!("run unreadable: {run}: {}", self.detail),
            None => format!("runs unreadable: {}", self.detail),
        }
    }
}

/// A run whose recovery deleted nothing, because its targets could not be verified (D85).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Unverified {
    /// The run; `None` when the runs directory itself could not be listed.
    pub run: Option<String>,
    /// Why.
    pub reason: String,
}

/// An open obligation (spec 11.7): its name, who opened it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OpenObligation {
    /// The name.
    pub name: Option<String>,
    /// The run that opened it.
    pub run: Option<String>,
    /// The step that opened it.
    pub step: Option<String>,
    /// When.
    pub opened_at: Option<String>,
}

/// The open obligations; a directory that cannot be read is shown as such, never as none open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Obligations {
    /// The open ones, by name.
    Open(Vec<OpenObligation>),
    /// They could not be read.
    Unreadable {
        /// Why.
        error: String,
    },
}

/// Whether an operator client runs, as its lock says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub enum OperatorClient {
    /// The lock is held.
    #[serde(rename = "running")]
    Running,
    /// The lock is free.
    #[serde(rename = "not running")]
    NotRunning,
    /// Lock state cannot be read here (D15).
    #[serde(rename = "unknown")]
    Unknown,
}

impl OperatorClient {
    /// The name as serialised.
    pub fn as_str(self) -> &'static str {
        match self {
            OperatorClient::Running => "running",
            OperatorClient::NotRunning => "not running",
            OperatorClient::Unknown => "unknown",
        }
    }
}

/// A run that has not ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ActiveRun {
    /// The run.
    pub run: String,
    /// Its state.
    pub state: RunState,
    /// Its title.
    pub title: String,
    /// While a blackout window blocks it: when that ends (D88).
    pub blackout_until: Option<String>,
}

/// The title of a queued entry, as submitted (D187).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct QueuedTitle {
    /// The submission.
    pub id: String,
    /// The title of a block, or of the pipeline that a start request names.
    pub title: Option<String>,
    /// The pipeline of a start request.
    pub pipeline: Option<String>,
    /// Why there is no title.
    pub error: Option<String>,
}

/// `ordo status`: the project's queue and active runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Status {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The project id.
    pub project: String,
    /// Whether an operator client runs.
    pub operator_client: OperatorClient,
    /// The queued submissions, oldest first.
    pub queued: Vec<String>,
    /// Their titles, in the same order.
    pub queued_titles: Vec<QueuedTitle>,
    /// The runs that have not ended.
    pub active: Vec<ActiveRun>,
    /// Sensitive artifacts not known to be deleted.
    pub sensitive_leftovers: Vec<Leftover>,
    /// Runs that could not be read.
    pub unreadable_runs: Vec<Unreadable>,
    /// Runs whose recovery could not be verified.
    pub unverified_recovery: Vec<Unverified>,
    /// The open obligations.
    pub obligations: Obligations,
    /// The queue could not be read: `queued` is then empty and says nothing.
    #[serde(skip)]
    pub queue_error: Option<String>,
    /// The operator client's lock could not be probed: `operator_client` is then a guess.
    #[serde(skip)]
    pub lock_error: Option<String>,
    /// Runs that `active` leaves out because they could not be read.
    #[serde(skip)]
    pub active_unreadable: Vec<Unreadable>,
}

/// What `wait` and `status <id>` say only of an id that has a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ObservedRun {
    /// Why it ended, when it did.
    pub reason: Option<String>,
    /// The record carries a release whose hash no longer matches.
    pub release_mismatch: bool,
    /// The run that recovers it (D91).
    pub recovered_by: Option<String>,
}

/// One observation of a submission or a run: `wait` and `status <id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Observation {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The id asked for: a submission stays named by its own id.
    pub id: String,
    /// The run, once there is one.
    pub run: Option<String>,
    /// The state.
    pub state: RunState,
    /// The worst step outcome.
    pub outcome: Option<String>,
    /// The gates that failed.
    pub failed_gates: Vec<String>,
    /// Whether the record was released.
    pub released: bool,
    /// What is waited for.
    pub next: String,
    /// What else there is to say.
    pub note: Option<String>,
    /// What only a run has.
    #[serde(flatten)]
    pub of_run: Option<ObservedRun>,
    /// The operator client's lock could not be probed; the observation then takes it as held.
    #[serde(skip)]
    pub lock_error: Option<String>,
}

/// One row of `ordo runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RunRow {
    /// The run.
    pub run: String,
    /// Its state.
    pub state: RunState,
    /// Its title.
    pub title: String,
    /// Whether it was released.
    pub released: bool,
}

/// `ordo runs`, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Runs {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The rows.
    pub runs: Vec<RunRow>,
    /// Runs left out because they could not be read, as far as the list went.
    #[serde(skip)]
    pub unreadable: Vec<Unreadable>,
}

/// Whether an executor's workdir is a git tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TreeKind {
    /// It has a workdir in a git tree.
    Git,
    /// It has none.
    None,
}

/// One executor, as `ordo executors` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ExecutorFacts {
    /// Its name.
    pub name: String,
    /// The preamble's dialect.
    pub dialect: Dialect,
    /// Where the program runs.
    pub os: Os,
    /// Local or remote.
    pub target: Target,
    /// How a step's text reaches it.
    pub handoff: Handoff,
    /// Whether it can run tty steps.
    pub tty: bool,
    /// Its tree.
    pub tree: TreeKind,
    /// The locks each of its steps takes.
    pub locks: Vec<String>,
    /// Whether the project routes its program through ordo: an agent never runs it itself.
    pub routed: bool,
    /// Whether its program resolves here; `None` for one of another OS.
    pub program_resolves: Option<bool>,
}

/// `ordo executors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Executors {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The executors, by name.
    pub executors: Vec<ExecutorFacts>,
}

/// One input of a pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct InputFacts {
    /// Its name.
    pub name: String,
    /// Its type.
    #[serde(rename = "type")]
    pub input_type: InputType,
    /// Whether it takes a set of values (D37).
    pub multi: bool,
    /// The regex a string must match.
    pub pattern: Option<String>,
    /// The discovered values of a glob choice.
    pub choices: Option<Vec<String>>,
}

/// One pipeline, as `ordo pipelines` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PipelineFacts {
    /// Its id.
    pub id: String,
    /// Its kind.
    pub kind: PipelineKind,
    /// Its title, untemplated.
    pub title: String,
    /// Its file, relative to the definitions tree.
    pub path: String,
    /// Its inputs.
    pub inputs: Vec<InputFacts>,
    /// It has a choices command, which needs a definitions ref, and there is none (D33).
    pub needs_definitions_ref: bool,
}

/// `ordo pipelines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Pipelines {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The pipelines, by id.
    pub pipelines: Vec<PipelineFacts>,
}

/// Where the definitions came from and what the policy said when they were loaded (D121).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct DefinitionsFacts {
    /// `ref` or `worktree`.
    pub source: String,
    /// The ref.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// The commit it named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// `passed`, `refused` or `no ref`.
    pub policy: String,
    /// Why the policy refused them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether an executor can be verified (D121).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ExecutorReadiness {
    /// Its name.
    pub name: String,
    /// Whether its program resolves here; `None` for one of another OS.
    pub program_resolves: Option<bool>,
    /// Whether it declares a check.
    pub check_declared: bool,
    /// Whether the operator client can run that check.
    pub can_be_verified: bool,
    /// Why not.
    pub why_not: Option<String>,
}

/// Where a shell was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ShellFacts {
    /// The shell.
    pub shell: String,
    /// Its path; `None` when it is not there.
    pub path: Option<String>,
}

/// What `doctor` says of the project's state dir, once both are known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StoreFacts {
    /// Why a command that writes refuses this folder for the project id (exit 13); `None` when none does.
    pub root_error: Option<String>,
    /// Whether lock state can be read here (D15).
    pub locks_observable: bool,
    /// Whether an operator client runs; `None` when that cannot be known.
    pub operator_client_running: Option<bool>,
    /// Read-only or not; `None` while the project has no state dir.
    pub mode: Option<String>,
    /// Sensitive artifacts not known to be deleted.
    pub sensitive_leftovers: Vec<Leftover>,
    /// Runs that could not be read.
    pub unreadable_runs: Vec<Unreadable>,
    /// Runs whose recovery could not be verified.
    pub unverified_recovery: Vec<Unverified>,
    /// The open obligations.
    pub obligations: Obligations,
    /// The operator client's lock could not be probed.
    #[serde(skip)]
    pub lock_error: Option<String>,
}

/// `ordo doctor`: what this ordo sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Doctor {
    /// [`SCHEMA`].
    pub schema: u32,
    /// The version.
    pub version: String,
    /// The state dir's root.
    pub state_dir: Option<String>,
    /// How it was resolved.
    pub state_dir_how: Option<String>,
    /// Why it was not.
    pub state_dir_error: Option<String>,
    /// `ORDO_STATE_DIR`.
    #[serde(rename = "override")]
    pub override_dir: Option<String>,
    /// Whether this is a WSL distribution.
    pub in_wsl: bool,
    /// The user config's path.
    pub user_config: Option<String>,
    /// The project id.
    pub project: Option<String>,
    /// Why the project did not load.
    pub project_error: Option<String>,
    /// The definitions; `None` when they were not reached.
    pub definitions: Option<DefinitionsFacts>,
    /// The executors; `None` without a project.
    pub executors: Option<Vec<ExecutorReadiness>>,
    /// The shells.
    pub shells: Vec<ShellFacts>,
    /// Whether this process runs in an agent's context.
    pub agent_context: bool,
    /// Whether the operator client can put itself in its own job (D27).
    pub outer_job: String,
    /// Claude Code: the permission rules ordo expects, and which settings files have them (D164).
    pub claude: ClaudeFacts,
    /// The state dir's facts; none without a project and a state dir.
    #[serde(flatten)]
    pub store: Option<StoreFacts>,
}

/// The names of the top-level fields and, as `<field>.<name>`, of the fields below them that
/// `name` can have, the conditional ones included: what `status`, `doctor`, `wait`, `runs`,
/// `executors` or `pipelines` prints with `--json`, or a `record`. The keys of a map are left
/// out: `executors.check` is of every executor in a record.
pub fn field_names(name: &str) -> Vec<String> {
    let schema = match name {
        "status" => schemars::schema_for!(Status),
        "doctor" => schemars::schema_for!(Doctor),
        "wait" => schemars::schema_for!(Observation),
        "runs" => schemars::schema_for!(Runs),
        "executors" => schemars::schema_for!(Executors),
        "pipelines" => schemars::schema_for!(Pipelines),
        "record" => schemars::schema_for!(crate::record::RunRecord),
        _ => return Vec::new(),
    };
    let root = schema.to_value();
    let mut out = Vec::new();
    collect(&root, &root, "", &mut out);
    out.sort();
    out.dedup();
    out
}

/// Adds the fields `at` can have under `prefix`: its own properties and those of whatever it
/// refers to, combines or lists.
fn collect(root: &serde_json::Value, at: &serde_json::Value, prefix: &str, out: &mut Vec<String>) {
    if let Some(name) = at["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
        collect(root, &root["$defs"][name], prefix, out);
    }
    for part in ["anyOf", "oneOf", "allOf"] {
        for one in at[part].as_array().into_iter().flatten() {
            collect(root, one, prefix, out);
        }
    }
    for part in ["items", "additionalProperties"] {
        if at[part].is_object() {
            collect(root, &at[part], prefix, out);
        }
    }
    for (name, below) in at["properties"].as_object().into_iter().flatten() {
        let path = format!("{prefix}{name}");
        collect(root, below, &format!("{path}."), out);
        out.push(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_names_include_the_conditional_ones_and_not_the_read_errors() {
        let has = |of: &str, name: &str| field_names(of).iter().any(|f| f == name);
        for name in [
            "obligations.error",
            "obligations.opened_at",
            "active.blackout_until",
            "sensitive_leftovers.detail",
        ] {
            assert!(has("status", name), "{name}: {:?}", field_names("status"));
        }
        for name in [
            "state_dir_error",
            "root_error",
            "override",
            "definitions.error",
            "definitions.ref",
            "obligations.error",
            "operator_client_running",
            "executors.why_not",
            "claude.rules.project.misplaced",
            "claude.settings.why",
        ] {
            assert!(has("doctor", name), "{name}: {:?}", field_names("doctor"));
        }
        for name in ["recovered_by", "release_mismatch", "note", "failed_gates"] {
            assert!(has("wait", name), "{name}: {:?}", field_names("wait"));
        }
        assert!(!has("status", "queue_error") && !has("wait", "lock_error"));
        assert!(has("record", "executors.check_rc") && has("record", "finally.gates.name"));
        assert!(field_names("nope").is_empty());
    }

    #[test]
    fn a_submission_without_a_run_has_no_run_fields() {
        let o = Observation {
            schema: SCHEMA,
            id: "s".into(),
            run: None,
            state: RunState::Queued,
            outcome: None,
            failed_gates: Vec::new(),
            released: false,
            next: "start".into(),
            note: None,
            of_run: None,
            lock_error: Some("x".into()),
        };
        let v = serde_json::to_value(o).unwrap_or_default();
        let names: Vec<_> = v.as_object().into_iter().flat_map(|o| o.keys()).collect();
        let want = [
            "failed_gates",
            "id",
            "next",
            "note",
            "outcome",
            "released",
            "run",
            "schema",
            "state",
        ];
        assert_eq!(names, want);
    }
}
