//! Submissions in the queue: blocks (spec section 7.3) and pipeline start requests (section 7.4,
//! [`crate::pipeline::StartRequest`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::GateSpec;
use crate::pipeline::{ParserSpec, StartRequest};

/// The submission kinds this binary reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SubmissionKind {
    /// An ad-hoc block: one run step.
    Block,
}

/// One row of the decision table shown to the human; never acted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// The condition.
    pub when: String,
    /// What the human does.
    pub action: String,
}

/// A block submission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    /// The file-format major.
    pub schema: u32,
    /// The submission kind.
    pub kind: SubmissionKind,
    /// A one-line title.
    pub title: String,
    /// Where the block comes from (e.g. a plan step); shown and recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Who submitted it, as claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_by: Option<String>,
    /// The executor's name.
    pub executor: String,
    /// Whether the step needs a terminal.
    #[serde(default)]
    pub tty: bool,
    /// The script, without the preamble.
    pub script: String,
    /// The expected rc (default 0, shown at approval).
    #[serde(default)]
    pub rc: i32,
    /// A timeout, `<int>(s|m|h)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Step-level locks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Contract gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateSpec>,
    /// The reason the step has no gates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_gates: Option<String>,
    /// Parsers that need no artifact (`ansible-recap`, `terraform-apply`), in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parsers: Vec<ParserSpec>,
    /// The decision table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<Outcome>,
}

/// Any queued submission, by its `kind`: the schema `submission.json` describes this type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AnySubmission {
    /// `kind = "block"`.
    Block(Submission),
    /// `kind = "start"`.
    Start(StartRequest),
}
