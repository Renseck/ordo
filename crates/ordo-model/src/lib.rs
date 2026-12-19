//! ordo-model: serde types for the user config, project config, submissions and records, and
//! the JSON Schemas generated from them (spec sections 5, 6, 7.3, 12.3; decision D6).
//!
//! Every type that is read from a file denies unknown fields. The schema files under
//! `schema/v1/` are generated from these types by [`schema_json`] and checked by a drift test.

pub mod gate;
pub mod project;
pub mod record;
pub mod submission;
pub mod user;

pub use gate::{GateSpec, IntBounds, IntOperand, Rotation, SetOperand, SetSpec, TimeBounds};
pub use project::{Dialect, DirtyMode, Executor, Handoff, Os, ProjectConfig, ReleaseMode, Target};
pub use record::{RunRecord, RunState, StepOutcome, StepRecord};
pub use submission::{Submission, SubmissionKind};
pub use user::UserConfig;

/// The file-format majors this binary reads (`schema = <major>`).
pub const SCHEMA_MAJORS: &[u32] = &[1];

/// The record format version this binary writes.
pub const RECORD_SCHEMA: u32 = 1;

/// The schemas ordo generates, by name: the file is `schema/v1/<name>.json`.
pub const SCHEMA_NAMES: &[&str] = &["project", "record", "submission"];

/// The JSON Schema for `name` (one of [`SCHEMA_NAMES`]), pretty-printed with a trailing newline;
/// `None` for an unknown name.
pub fn schema_json(name: &str) -> Option<String> {
    let schema = match name {
        "project" => schemars::schema_for!(ProjectConfig),
        "record" => schemars::schema_for!(RunRecord),
        "submission" => schemars::schema_for!(Submission),
        _ => return None,
    };
    let mut text = serde_json::to_string_pretty(&schema).ok()?;
    text.push('\n');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_schema_is_generated_and_unknown_names_are_none() {
        for name in SCHEMA_NAMES {
            let text = schema_json(name).unwrap_or_default();
            assert!(text.starts_with('{'), "{name}");
        }
        assert!(schema_json("pipeline").is_none());
    }
}
