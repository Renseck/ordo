//! ordo-config: discovery and two-pass loading of the user config, the project config and
//! submissions (spec section 6.1, decision D6).
//!
//! Pass 1 is lenient: it reads only `schema` (required) and `min_ordo` (optional) from an untyped
//! table, so a version mismatch is reported before any unknown-field error. Pass 2 deserializes
//! into the typed model, which denies unknown fields.

pub mod blackout;
pub mod check;
pub mod defs;
pub mod display;
pub mod inputs;
pub mod pipeline;

use std::path::{Path, PathBuf};

use ordo_model::view::ViewConfig;
use ordo_model::{Pipeline, ProjectConfig, SCHEMA_MAJORS, StartRequest, Submission, UserConfig};
use serde::de::DeserializeOwned;

/// The version of this binary, compared with `min_ordo`.
pub const ORDO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A load failure. Every variant maps to exit 10 (invalid definition, config or submission).
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The text does not parse as TOML or JSON at all.
    #[error("{what}: not valid {format}: {detail}")]
    Syntax {
        /// What was being read.
        what: String,
        /// `TOML` or `JSON`.
        format: &'static str,
        /// The parser's message.
        detail: String,
    },
    /// `schema` is missing or not an integer.
    #[error("{what}: `schema` (an integer) is required")]
    SchemaMissing {
        /// What was being read.
        what: String,
    },
    /// `schema` names a major this binary does not read.
    #[error("{what}: schema {found} is not read by ordo {running}; it reads {supported}")]
    SchemaUnsupported {
        /// What was being read.
        what: String,
        /// The declared major.
        found: i64,
        /// This binary's version.
        running: &'static str,
        /// The majors it reads.
        supported: String,
    },
    /// `min_ordo` is not a semver version.
    #[error("{what}: `min_ordo` {found:?} is not a semver version")]
    MinOrdoInvalid {
        /// What was being read.
        what: String,
        /// The declared value.
        found: String,
    },
    /// `min_ordo` is above this binary's version.
    #[error("{what}: needs ordo {needed} or later; this is ordo {running}")]
    MinOrdo {
        /// What was being read.
        what: String,
        /// The declared minimum.
        needed: String,
        /// This binary's version.
        running: &'static str,
    },
    /// The strict pass failed (unknown field, wrong type, missing field).
    #[error("{what}: {detail}")]
    Invalid {
        /// What was being read.
        what: String,
        /// The deserializer's message.
        detail: String,
    },
}

impl LoadError {
    /// The stable diagnostic code.
    pub fn code(&self) -> &'static str {
        match self {
            LoadError::Syntax { .. } => "syntax",
            LoadError::SchemaMissing { .. } => "schema-missing",
            LoadError::SchemaUnsupported { .. } => "schema-unsupported",
            LoadError::MinOrdoInvalid { .. } => "min-ordo-invalid",
            LoadError::MinOrdo { .. } => "min-ordo",
            LoadError::Invalid { .. } => "invalid",
        }
    }
}

/// Pass 1 on an untyped value: `schema` and `min_ordo`.
fn lenient(what: &str, schema: Option<i64>, min_ordo: Option<&str>) -> Result<(), LoadError> {
    let Some(found) = schema else {
        return Err(LoadError::SchemaMissing { what: what.into() });
    };
    let known = SCHEMA_MAJORS.iter().any(|m| i64::from(*m) == found);
    if !known {
        let supported = SCHEMA_MAJORS
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(LoadError::SchemaUnsupported {
            what: what.into(),
            found,
            running: ORDO_VERSION,
            supported,
        });
    }
    let Some(min) = min_ordo else {
        return Ok(());
    };
    let invalid = |found: &str| LoadError::MinOrdoInvalid {
        what: what.into(),
        found: found.into(),
    };
    let needed = semver::Version::parse(min).map_err(|_| invalid(min))?;
    let running = semver::Version::parse(ORDO_VERSION).map_err(|_| invalid(ORDO_VERSION))?;
    if needed > running {
        return Err(LoadError::MinOrdo {
            what: what.into(),
            needed: min.into(),
            running: ORDO_VERSION,
        });
    }
    Ok(())
}

/// Loads a TOML file's text into `T` with both passes.
pub fn from_toml<T: DeserializeOwned>(what: &str, text: &str) -> Result<T, LoadError> {
    let table: toml::Table = toml::from_str(text).map_err(|e| LoadError::Syntax {
        what: what.into(),
        format: "TOML",
        detail: e.message().to_owned(),
    })?;
    let schema = table.get("schema").and_then(toml::Value::as_integer);
    let min_ordo = table.get("min_ordo").and_then(toml::Value::as_str);
    lenient(what, schema, min_ordo)?;
    toml::from_str(text).map_err(|e| LoadError::Invalid {
        what: what.into(),
        detail: e.message().to_owned(),
    })
}

/// Loads a JSON document's text into `T` with both passes.
pub fn from_json<T: DeserializeOwned>(what: &str, text: &str) -> Result<T, LoadError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| LoadError::Syntax {
        what: what.into(),
        format: "JSON",
        detail: e.to_string(),
    })?;
    let schema = value.get("schema").and_then(serde_json::Value::as_i64);
    let min_ordo = value.get("min_ordo").and_then(serde_json::Value::as_str);
    lenient(what, schema, min_ordo)?;
    serde_json::from_value(value).map_err(|e| LoadError::Invalid {
        what: what.into(),
        detail: e.to_string(),
    })
}

/// Loads a project config.
pub fn project_from_toml(text: &str) -> Result<ProjectConfig, LoadError> {
    from_toml(".ordo/project.toml", text)
}

/// Loads a user config.
pub fn user_config_from_toml(text: &str) -> Result<UserConfig, LoadError> {
    from_toml("user config", text)
}

/// Loads a `console.toml` (D108).
pub fn view_config_from_toml(text: &str) -> Result<ViewConfig, LoadError> {
    from_toml("console.toml", text)
}

/// Loads a block submission.
pub fn submission_from_json(text: &str) -> Result<Submission, LoadError> {
    from_json("submission", text)
}

/// Loads a pipeline file; `what` names it (its path) in errors.
pub fn pipeline_from_toml(what: &str, text: &str) -> Result<Pipeline, LoadError> {
    from_toml(what, text)
}

/// Loads a pipeline start request.
pub fn start_from_json(text: &str) -> Result<StartRequest, LoadError> {
    from_json("start request", text)
}

/// Whether TOML `text` has the top-level key `key`; `None` when the text is not TOML (D53:
/// `validate` tells a pipeline from a project config this way).
pub fn toml_has_key(text: &str, key: &str) -> Option<bool> {
    text.parse::<toml::Table>()
        .ok()
        .map(|t| t.contains_key(key))
}

/// A queued submission's kind, read leniently from its JSON: `Some("block")`, `Some("start")`,
/// or whatever string `kind` holds; `None` when the text is not a JSON object with a string
/// `kind`.
pub fn submission_kind(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.get("kind")?.as_str().map(str::to_owned)
}

/// The `dirty_ignore` (and later `choices.glob`, `pipelines`) globs: globset syntax, `/` as the
/// separator on every OS, case-insensitive on Windows and case-sensitive on Linux (spec 3).
pub fn globs(patterns: &[String]) -> Result<globset::GlobSet, String> {
    globs_with(patterns, cfg!(windows))
}

/// Globs with an explicit case rule: git tree paths at the policy ref match case-sensitively on
/// every OS (D32).
pub fn globs_with(patterns: &[String], case_insensitive: bool) -> Result<globset::GlobSet, String> {
    let mut set = globset::GlobSetBuilder::new();
    for p in patterns {
        let glob = globset::GlobBuilder::new(p)
            .literal_separator(true)
            .case_insensitive(case_insensitive)
            .build()
            .map_err(|e| format!("{p:?}: {e}"))?;
        set.add(glob);
    }
    set.build().map_err(|e| e.to_string())
}

/// The definitions tree: the first directory at or above `start` that holds
/// `.ordo/project.toml` (spec section 6.7).
pub fn discover(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".ordo").join("project.toml").is_file())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = r#"
schema = 1
id = "example"
name = "Example"

[executors.sh]
program = "sh"
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "linux"
target = "local"

[policy.definitions]
dirty = "refuse"

[policy.adhoc]
dirty = "flag"

[policy.approval]
max_lines = 80

[policy.release]
default = "required"
"#;

    fn code<T>(r: Result<T, LoadError>) -> Option<&'static str> {
        r.err().map(|e| e.code())
    }

    #[test]
    fn a_minimal_project_loads() {
        let p = project_from_toml(PROJECT).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.id, "example");
        assert_eq!(p.executors.len(), 1);
    }

    #[test]
    fn the_version_error_comes_before_the_unknown_field_error() {
        let future = format!(
            "{}\nfuture_key = 1\n",
            PROJECT.replace("schema = 1", "schema = 2")
        );
        assert_eq!(code(project_from_toml(&future)), Some("schema-unsupported"));
        let newer = format!("min_ordo = \"99.0.0\"\n{PROJECT}\nfuture_key = 1\n");
        assert_eq!(code(project_from_toml(&newer)), Some("min-ordo"));
        let older = format!("min_ordo = \"0.0.1\"\n{PROJECT}");
        assert_eq!(code(project_from_toml(&older)), None);
    }

    #[test]
    fn an_unknown_field_is_invalid_and_a_missing_schema_is_named() {
        let extra = format!("{PROJECT}\nextra = 1\n");
        assert_eq!(code(project_from_toml(&extra)), Some("invalid"));
        let unversioned = PROJECT.replace("schema = 1", "");
        assert_eq!(
            code(project_from_toml(&unversioned)),
            Some("schema-missing")
        );
        let bad_min = "schema = 1\nmin_ordo = \"one\"\n";
        assert_eq!(code(project_from_toml(bad_min)), Some("min-ordo-invalid"));
        assert_eq!(code(project_from_toml("schema = [")), Some("syntax"));
    }

    #[test]
    fn a_block_submission_loads_and_unknown_kinds_are_invalid() {
        let ok = r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"true","no_gates":"demo"}"#;
        let s = submission_from_json(ok).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((s.rc, s.tty, s.gates.len()), (0, false, 0));
        let start = ok.replace("\"block\"", "\"start\"");
        assert_eq!(code(submission_from_json(&start)), Some("invalid"));
        assert_eq!(code(submission_from_json("{")), Some("syntax"));
    }

    const PIPELINE: &str = r#"
schema = 1
id = "tf-apply"
kind = "pipeline"
title = "plan, approve, apply ({{ inputs.stack }})"
locks = ["tfstate:{{ inputs.stack }}"]

[inputs.stack]
type = "choice"
choices.glob = "terraform/*/"

[inputs.tags]
type = "string"
pattern = '^[a-z_,]*$'

[[stages]]
id = "plan"
  [[stages.steps]]
  id = "plan"
  type = "run"
  executor = "sh"
  file = ".ordo/scripts/plan.sh"
  timeout = "30m"
  produces = [{ name = "plan", path = "plan.bin", sensitive = true }]
  sets = ["count"]
  gates = [{ name = "plan_written", eq = "1" }]
    [[stages.steps.parsers]]
    parser = "terraform-plan"
    artifact = "plan"
    script = 'terraform show -json "$ORDO_ARTIFACT_PLAN"'
    gates = [{ name = "tf.destroy", int = { eq = 0 } }]

[[stages]]
id = "approve"
  [[stages.steps]]
  id = "approve"
  type = "approve"
  show = ["plan.gates", "plan.output"]

[[finally]]
id = "cleanup"
when = "always"
type = "run"
executor = "sh"
script = 'true'
no_gates = "cleanup"
"#;

    #[test]
    fn a_pipeline_loads_with_tagged_steps_and_unknown_step_fields_are_invalid() {
        let p = pipeline_from_toml("x.toml", PIPELINE).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(p.stages.len(), 2);
        assert_eq!(p.stages[0].steps[0].id(), "plan");
        assert!(p.stages[1].steps[0].as_run().is_none());
        assert_eq!(p.finally[0].as_run().map(|r| r.when.is_some()), Some(true));
        let approve_with_script = PIPELINE.replace(
            "show = [\"plan.gates\", \"plan.output\"]",
            "show = []\n  script = 'true'",
        );
        assert_eq!(
            code(pipeline_from_toml("x.toml", &approve_with_script)),
            Some("invalid")
        );
        let bad_type = PIPELINE.replace("type = \"approve\"", "type = \"wait\"");
        assert_eq!(
            code(pipeline_from_toml("x.toml", &bad_type)),
            Some("invalid")
        );
    }

    #[test]
    fn a_start_request_loads_and_the_kind_is_read_leniently() {
        let text = r#"{"schema":1,"kind":"start","pipeline":"tf-apply","inputs":{"stack":"network","n":3,"on":true,"many":["a","b"]}}"#;
        let s = start_from_json(text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.inputs.len(), 4);
        assert_eq!(submission_kind(text).as_deref(), Some("start"));
        assert_eq!(submission_kind("[1]"), None);
        let block = text.replace("\"start\"", "\"block\"");
        assert_eq!(code(start_from_json(&block)), Some("invalid"));
    }

    #[test]
    fn discovery_walks_up_to_the_first_project_file() {
        let root = std::env::temp_dir().join(format!("ordo-discover-{}", std::process::id()));
        let deep = root.join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join(".ordo")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join(".ordo").join("project.toml"), PROJECT)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(discover(&deep), Some(root.clone()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
