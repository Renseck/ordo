//! The closed parser set (spec section 10.7, D8): bytes or normalised lines in, named values or a
//! parser error out; no other I/O. Each parser is a pure function over what the step produced.

pub mod ansible;
pub mod tfapply;
pub mod tfplan;

use std::collections::BTreeMap;

use ordo_model::ParsedValue;
use ordo_model::pipeline::ParserKind;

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

/// Whether `parser` can expose a value named `name` (D39, D40).
pub fn valid_value_name(parser: ParserKind, name: &str) -> bool {
    match parser {
        ParserKind::AnsibleRecap => ansible::valid_value_name(name),
        ParserKind::TerraformPlan => tfplan::VALUE_NAMES.contains(&name),
        ParserKind::TerraformApply => tfapply::VALUE_NAMES.contains(&name),
    }
}

/// Whether the value `name` is a set (D78).
pub fn is_set_value(name: &str) -> bool {
    ansible::is_set_value(name) || tfplan::is_set_value(name)
}

/// Whether the parser reads the step's own output and needs no script (D42: it runs whether or
/// not rc matched).
pub fn is_scriptless(parser: ParserKind) -> bool {
    !matches!(parser, ParserKind::TerraformPlan)
}

/// Runs a scriptless parser over the step's normalised stream. `with_changed_tasks`: compute
/// `ansible.changed_tasks` (only when a gate or reference names it, spec 10.7).
pub fn run_scriptless(
    parser: ParserKind,
    lines: &[String],
    with_changed_tasks: bool,
) -> Result<Values, ParserError> {
    match parser {
        ParserKind::AnsibleRecap => ansible::parse(lines, with_changed_tasks),
        ParserKind::TerraformApply => tfapply::parse(lines),
        ParserKind::TerraformPlan => {
            err("terraform-plan reads its script's output, not the step's")
        }
    }
}

/// Runs a parser that reads its script's stdout, held in memory only (spec 10.7).
pub fn run_script_parser(parser: ParserKind, stdout: &[u8]) -> Result<Values, ParserError> {
    match parser {
        ParserKind::TerraformPlan => tfplan::parse(stdout),
        ParserKind::AnsibleRecap | ParserKind::TerraformApply => {
            err("this parser reads the step's output, not a script's")
        }
    }
}
