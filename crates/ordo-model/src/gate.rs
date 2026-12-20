//! The one gate form (spec section 7.2): `{ name, <one comparator>, waivable? }`.
//!
//! The comparator keys are optional fields here so the type stays a plain table with
//! `deny_unknown_fields`; "exactly one comparator" is a semantic check ([`GateSpec::comparators`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One gate as declared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GateSpec {
    /// The value's name, `[a-z][a-z0-9_.]*`.
    pub name: String,
    /// Exact string equality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<String>,
    /// Exact string inequality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ne: Option<String>,
    /// The value as an i64, with one or two bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub int: Option<IntBounds>,
    /// The value as an RFC 3339 timestamp with offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeBounds>,
    /// The value as a set of whitespace-separated tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<SetSpec>,
    /// A regex the whole value must match.
    #[serde(default, rename = "match", skip_serializing_if = "Option::is_none")]
    pub matches: Option<String>,
    /// Whether the human may waive a failure of this gate (spec section 10.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waivable: Option<bool>,
}

impl GateSpec {
    /// The names of the comparator keys present, in declaration order of the type.
    pub fn comparators(&self) -> Vec<&'static str> {
        let present = [
            ("eq", self.eq.is_some()),
            ("ne", self.ne.is_some()),
            ("int", self.int.is_some()),
            ("time", self.time.is_some()),
            ("set", self.set.is_some()),
            ("match", self.matches.is_some()),
        ];
        present
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(name, _)| name)
            .collect()
    }

    /// Whether the gate is declared waivable.
    pub fn is_waivable(&self) -> bool {
        self.waivable == Some(true)
    }
}

/// An integer operand: a literal or a `${...}` reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum IntOperand {
    /// A literal.
    Int(i64),
    /// A string holding a `${...}` reference.
    Text(String),
}

/// Integer bounds; one or two of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntBounds {
    /// Equal to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<IntOperand>,
    /// Not equal to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ne: Option<IntOperand>,
    /// Less than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lt: Option<IntOperand>,
    /// Less than or equal to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub le: Option<IntOperand>,
    /// Greater than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gt: Option<IntOperand>,
    /// Greater than or equal to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ge: Option<IntOperand>,
}

/// Timestamp bounds (RFC 3339 with offset, or a reference); one or two of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeBounds {
    /// Equal to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<String>,
    /// Earlier than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lt: Option<String>,
    /// Not later than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub le: Option<String>,
    /// Later than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gt: Option<String>,
    /// Not earlier than.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ge: Option<String>,
}

/// A set operand: a list of tokens, or a string (tokens split on ASCII whitespace, or a
/// `${...}` reference).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SetOperand {
    /// Explicit tokens.
    List(Vec<String>),
    /// Whitespace-separated tokens or a reference.
    Text(String),
}

/// Set comparisons; exactly one key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSpec {
    /// The same set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<SetOperand>,
    /// The value is a subset of the operand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subset: Option<SetOperand>,
    /// The value is a superset of the operand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superset: Option<SetOperand>,
    /// `true`: the value is the empty set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<bool>,
    /// The rotation relation (spec section 10.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Rotation>,
}

/// `after = (base − removed) ∪ A`, `|A| = added`, A disjoint from base, every element of A
/// fully matching `added_match`; `removed ⊆ base`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rotation {
    /// The set before.
    pub base: SetOperand,
    /// The elements removed.
    pub removed: SetOperand,
    /// How many elements were added.
    pub added: u32,
    /// A regex every added element must fully match.
    pub added_match: String,
}

/// A value a parser exposes (D78): text, or a set of exact strings. In the record a set is a
/// JSON array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParsedValue {
    /// A count or other text.
    Text(String),
    /// A set of exact strings, compared element by element.
    Set(std::collections::BTreeSet<String>),
}

impl ParsedValue {
    /// The text, when the value is not a set.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ParsedValue::Text(t) => Some(t),
            ParsedValue::Set(_) => None,
        }
    }
}

impl std::fmt::Display for ParsedValue {
    /// Text as is; a set as a JSON array (D78).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParsedValue::Text(t) => f.write_str(t),
            ParsedValue::Set(s) => {
                let json = serde_json::to_string(s).map_err(|_| std::fmt::Error)?;
                f.write_str(&json)
            }
        }
    }
}
