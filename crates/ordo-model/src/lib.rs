//! ordo-model: serde types for the user config, project config, pipelines, submissions and
//! records, and the JSON Schemas generated from them (spec sections 5, 6, 7, 12.3; decision D6).
//!
//! Every type that is read from a file denies unknown fields. The schema files under
//! `schema/v1/` are generated from these types by [`schema_json`] and checked by a drift test.

pub mod claude;
pub mod facts;
pub mod gate;
pub mod names;
pub mod pipeline;
pub mod project;
pub mod record;
pub mod refresh;
pub mod submission;
pub mod user;
pub mod view;

pub use gate::{
    GateSpec, IntBounds, IntOperand, ParsedValue, Rotation, SetOperand, SetSpec, TimeBounds,
};
pub use pipeline::{Pipeline, StartRequest, Step};
pub use project::{Dialect, DirtyMode, Executor, Handoff, Os, ProjectConfig, ReleaseMode, Target};
pub use record::{RunRecord, RunState, StepOutcome, StepRecord};
pub use submission::{AnySubmission, Submission, SubmissionKind};
pub use user::UserConfig;

/// The file-format majors this binary reads (`schema = <major>`).
pub const SCHEMA_MAJORS: &[u32] = &[1];

/// The record format version this binary writes.
pub const RECORD_SCHEMA: u32 = 1;

/// The schemas ordo generates, by name: the file is `schema/v1/<name>.json`.
pub const SCHEMA_NAMES: &[&str] = &["pipeline", "project", "record", "submission"];

/// The JSON Schema for `name` (one of [`SCHEMA_NAMES`]), pretty-printed with a trailing newline;
/// `None` for an unknown name.
pub fn schema_json(name: &str) -> Option<String> {
    let schema = match name {
        "pipeline" => schemars::schema_for!(Pipeline),
        "project" => schemars::schema_for!(ProjectConfig),
        "record" => schemars::schema_for!(RunRecord),
        "submission" => schemars::schema_for!(AnySubmission),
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
        assert!(schema_json("nope").is_none());
    }
}
