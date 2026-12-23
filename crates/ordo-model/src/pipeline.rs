//! Pipeline files, `.ordo/pipelines/*.toml` (spec section 7.1), and pipeline start requests
//! (section 7.4).
//!
//! Steps are tagged by `type`: a `run` step executes a script, an `approve` step waits for the
//! human. Rules that serde cannot express (exactly one of `file` and `script`, `when` only on
//! finally steps, references, names) are semantic checks in `ordo-config`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::GateSpec;
use crate::project::ReleaseMode;

/// A pipeline definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    /// The file-format major.
    pub schema: u32,
    /// The pipeline id, `[a-z][a-z0-9-]*`, unique in the project.
    pub id: String,
    /// A pipeline or a probe.
    pub kind: PipelineKind,
    /// The title; display templating (`{{ inputs.<n> }}`, `{{ run.id }}`) allowed.
    pub title: String,
    /// Overrides `policy.release.default` for this pipeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ReleaseMode>,
    /// Pipeline-level locks, held from run start to the end; display templating allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Probes only: run once per discovered value of this choice input (P3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_each: Option<String>,
    /// Probes only, required there: the age after which a probe result is stale (P3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_after: Option<String>,
    /// The inputs, by name; every input is required (D35).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, InputSpec>,
    /// The stages, run in order.
    pub stages: Vec<Stage>,
    /// Finally steps, run after the main steps (section 11.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finally: Vec<Step>,
}

/// The kind of a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PipelineKind {
    /// Started by the human, from a start request or `ordo start`.
    Pipeline,
    /// Started by the console's refresh (P3).
    Probe,
}

/// One input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    /// The value's type.
    #[serde(rename = "type")]
    pub input_type: InputType,
    /// Where a choice's values come from; required for `choice`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Choices>,
    /// A choice that takes a set of values (D37).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multi: bool,
    /// The regex a string must fully match; required for `string`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// The type of an input (section 7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InputType {
    /// One of the discovered values (or a set of them with `multi`).
    Choice,
    /// Text that fully matches `pattern`.
    String,
    /// `true` or `false`.
    Bool,
    /// An i64.
    Int,
}

impl InputType {
    /// The name as serialised.
    pub fn as_str(self) -> &'static str {
        match self {
            InputType::Choice => "choice",
            InputType::String => "string",
            InputType::Bool => "bool",
            InputType::Int => "int",
        }
    }
}

/// Where a choice's values come from: exactly one of `glob` and `command`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    /// A glob relative to the definitions tree; the value is the basename (D32).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// A script on an executor, one value per output line (D36).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<ChoicesCommand>,
}

/// A choices command (D36): run only from the operator client's input form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChoicesCommand {
    /// The executor that runs it.
    pub executor: String,
    /// The script file under `.ordo/`; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The script text; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The timeout, `<int>(s|m|h)`; required.
    pub timeout: String,
}

/// One stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    /// The stage id, unique in the pipeline.
    pub id: String,
    /// The steps, run in order.
    pub steps: Vec<Step>,
}

/// A step: `type = "run"` or `type = "approve"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Step {
    /// Executes a script.
    Run(Box<RunStep>),
    /// Waits for the human (D29).
    Approve(ApproveStep),
}

impl Step {
    /// The step's id.
    pub fn id(&self) -> &str {
        match self {
            Step::Run(r) => &r.id,
            Step::Approve(a) => &a.id,
        }
    }

    /// The run step, if it is one.
    pub fn as_run(&self) -> Option<&RunStep> {
        match self {
            Step::Run(r) => Some(r),
            Step::Approve(_) => None,
        }
    }
}

/// A run step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunStep {
    /// The step id, unique in the pipeline (finally steps included).
    pub id: String,
    /// Finally steps only, required there: `always` or `offer` (section 11.4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<FinallyWhen>,
    /// The executor's name.
    pub executor: String,
    /// The script file under `.ordo/`, read with the definitions; exactly one of `file` and
    /// `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The script text; exactly one of `file` and `script`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Whether the step needs a terminal (file hand-off executors only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tty: bool,
    /// A timeout, `<int>(s|m|h)`; none when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// The expected duration, used by the blackout margin check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_duration: Option<String>,
    /// The expected rc (default 0, shown at approval).
    #[serde(default)]
    pub rc: i32,
    /// Step-level locks; display templating allowed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Artifacts this step produces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub produces: Vec<Produce>,
    /// Artifacts this step consumes, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumes: Vec<String>,
    /// The obligation this step opens when it passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// The obligation this step closes when it passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closes: Option<String>,
    /// The reason the step has no gates and no parsers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_gates: Option<String>,
    /// The `::set` names this step declares (D38); exported to later steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    /// Contract gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
    /// Parsers, in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parsers: Vec<ParserSpec>,
}

/// When a finally step runs (section 11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FinallyWhen {
    /// After success, failure and cancel.
    Always,
    /// After success; offered to the human after failure or cancel.
    Offer,
}

/// An approve step (D29).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveStep {
    /// The step id, unique in the pipeline.
    pub id: String,
    /// What the approve-step view shows: `<step>.gates`, `<step>.output` or `<step>.infos` of
    /// an earlier run step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub show: Vec<String>,
}

/// A produced artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Produce {
    /// The artifact's name, unique in the pipeline.
    pub name: String,
    /// Its path relative to `<artifacts.root>/<run-id>/`.
    pub path: String,
    /// Deleted after the run on every exit path; never readable through the agent CLI.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sensitive: bool,
}

/// The closed parser set (section 10.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ParserKind {
    /// The `PLAY RECAP` block of the step's output.
    AnsibleRecap,
    /// `terraform show -json` of a plan, from the parser's script.
    TerraformPlan,
    /// The `Apply complete!` line of the step's output.
    TerraformApply,
}

impl ParserKind {
    /// The parser's name as written in definitions.
    pub fn as_str(self) -> &'static str {
        match self {
            ParserKind::AnsibleRecap => "ansible-recap",
            ParserKind::TerraformPlan => "terraform-plan",
            ParserKind::TerraformApply => "terraform-apply",
        }
    }
}

/// A parser of a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParserSpec {
    /// Which parser.
    pub parser: ParserKind,
    /// The artifact the parser's script reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<String>,
    /// The parser's script file under `.ordo/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The parser's script text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The parser script's timeout; none when absent (D45).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Parser gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
}

/// The kind of a start request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StartKind {
    /// A pipeline start request.
    Start,
}

/// An input value as an agent or the command line gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum InputValue {
    /// A bool input.
    Bool(bool),
    /// An int input.
    Int(i64),
    /// A string or single choice (or any value given as text).
    Text(String),
    /// A multi choice.
    List(Vec<String>),
}

/// A pipeline start request (section 7.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    /// The file-format major.
    pub schema: u32,
    /// `start`.
    pub kind: StartKind,
    /// The pipeline id.
    pub pipeline: String,
    /// The inputs the agent fixes; missing ones are asked for at take time (D35).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, InputValue>,
    /// Where the request comes from; shown and recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Who submitted it, as claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_by: Option<String>,
}
