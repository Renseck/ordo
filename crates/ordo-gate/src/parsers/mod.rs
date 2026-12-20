//! The closed parser set (spec section 10.7, D8): bytes or normalised lines in, named values or a
//! parser error out; no other I/O. Each parser is a pure function over what the step produced.

pub mod ansible;
pub mod tfapply;
pub mod tfplan;

use std::collections::BTreeMap;

use ordo_model::ParsedValue;

/// The values a parser exposes, by name (`ansible.alpha.ok`, `tf.add`, ...).
pub type Values = BTreeMap<String, ParsedValue>;

/// Why a parser produced no values. The message never quotes the parsed input beyond the line
/// number and the form expected, so a parser error carries none of the tool's output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("parser-error: {0}")]
pub struct ParserError(pub String);

fn err<T>(msg: impl Into<String>) -> Result<T, ParserError> {
    Err(ParserError(msg.into()))
}
