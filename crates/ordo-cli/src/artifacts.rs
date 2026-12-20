//! A run step's artifacts (spec 11.8, D42, D43, D83, D84): the run directory, the preamble
//! paths, hashing what a step produced, and re-hashing what a step consumes before it runs.

use std::collections::BTreeMap;

use ordo_config::check::parse_duration;
use ordo_exec::artifacts::{self, DirError, HashCommand, HashError};
use ordo_exec::env::{child_env, resolve_program};
use ordo_model::pipeline::Produce;
use ordo_model::project::Executor;
use ordo_model::record::{ArtifactRecord, Warning};

use crate::ctx::var;

/// The reason of a run that fails before its first step because `<run-id>` exists (D84).
pub const DIR_EXISTS: &str = "artifact-dir-exists";
/// The reason of a run whose artifact directory could not be created for another reason
/// (`console_root` vanished or became a symlink after the run was prepared).
pub const DIR_FAILED: &str = "artifact-dir-failed";
/// The step reason and warning code of an artifact that could not be hashed (D42).
pub const MISSING: &str = "artifact-missing";

/// One artifact of a step: its name and path relative to `<root>/<run-id>/`.
#[derive(Debug, Clone)]
pub struct Named {
    /// The artifact's name.
    pub name: String,
    /// Its path.
    pub path: String,
}

/// What a step does with artifacts, ready to hash.
#[derive(Debug, Clone)]
pub struct StepArtifacts {
    /// `console_root` of the step's executor.
    pub console_root: String,
    /// `root` of the step's executor (its namespace).
    pub root: String,
    /// The run id.
    pub run_id: String,
    /// `hash_command`, when set.
    pub hash_command: Option<Vec<String>>,
    /// `[artifacts] timeout`, when set (required with `hash_command`, D99).
    pub timeout: Option<String>,
    /// `argv_prefix`, when set.
    pub argv_prefix: Option<Vec<String>>,
    /// `workdir`, when set.
    pub workdir: Option<String>,
    /// Artifacts the step produces.
    pub produces: Vec<Named>,
    /// Artifacts the step consumes, with the sha256 their producer recorded (`None` when the
    /// producer did not record one).
    pub consumes: Vec<(Named, Option<String>)>,
}

impl StepArtifacts {
    /// The step's artifacts on `executor`; `None` when the executor has no `[artifacts]`.
    pub fn new(
        executor: &Executor,
        run_id: &str,
        produces: Vec<Named>,
        consumes: Vec<(Named, Option<String>)>,
    ) -> Option<StepArtifacts> {
        let a = executor.artifacts.as_ref()?;
        Some(StepArtifacts {
            console_root: a.console_root.clone(),
            root: a.root.clone(),
            run_id: run_id.to_owned(),
            hash_command: a.hash_command.clone(),
            timeout: a.timeout.clone(),
            argv_prefix: executor.argv_prefix.clone(),
            workdir: executor.workdir.clone(),
            produces,
            consumes,
        })
    }

    /// Hashes one artifact: the per-component check through `console_root`, then the file or
    /// the `hash_command` (D43, D59).
    pub fn hash(&self, rel: &str) -> Result<String, HashError> {
        let Some(command) = &self.hash_command else {
            return artifacts::hash(&self.console_root, &self.run_id, rel, None);
        };
        let timeout = self
            .timeout
            .as_deref()
            .ok_or_else(|| HashError("artifacts.timeout is missing (D99)".into()))
            .and_then(|t| parse_duration(t).map_err(HashError))?;
        let path = artifacts::executor_path(&self.root, &self.run_id, rel);
        let argv = artifacts::hash_argv(
            self.argv_prefix.as_deref(),
            self.workdir.as_deref(),
            command,
            &path,
        );
        let (first, rest) = argv
            .split_first()
            .ok_or_else(|| HashError("hash_command is empty".into()))?;
        let program = resolve_program(first, var("PATH").as_deref(), var("PATHEXT").as_deref())
            .ok_or_else(|| HashError(format!("{first:?} does not resolve")))?;
        let lookup = |k: &str| var(k);
        let env = child_env(None, &lookup);
        let cmd = HashCommand {
            program,
            args: rest.to_vec(),
            env: &env,
            timeout,
        };
        artifacts::hash(&self.console_root, &self.run_id, rel, Some(&cmd))
    }

    /// Re-hashes every consumed artifact before the step runs (spec 11.8): the records, or the
    /// first failure's detail (the step fails, nothing is spawned).
    pub fn verify_consumed(&self) -> Result<Vec<ArtifactRecord>, String> {
        let mut out = Vec::new();
        for (a, expected) in &self.consumes {
            let Some(expected) = expected else {
                return Err(format!("{}: its producer recorded no sha256", a.name));
            };
            let actual = self.hash(&a.path).map_err(|e| format!("{}: {e}", a.name))?;
            if &actual != expected {
                return Err(format!(
                    "{}: the sha256 changed since it was produced",
                    a.name
                ));
            }
            out.push(ArtifactRecord {
                name: a.name.clone(),
                sha256: actual,
                role: "consumed".into(),
                deleted: false,
            });
        }
        Ok(out)
    }

    /// Hashes every produced artifact at step end (D42): the records of those hashed and a
    /// warning per failure; the step fails when any failed.
    pub fn hash_produced(&self) -> (Vec<ArtifactRecord>, Vec<Warning>) {
        let mut records = Vec::new();
        let mut warnings = Vec::new();
        for a in &self.produces {
            match self.hash(&a.path) {
                Ok(sha256) => records.push(ArtifactRecord {
                    name: a.name.clone(),
                    sha256,
                    role: "produced".into(),
                    deleted: false,
                }),
                Err(e) => warnings.push(Warning {
                    code: MISSING.into(),
                    detail: format!("{}: {e}", a.name),
                }),
            }
        }
        (records, warnings)
    }
}

/// The preamble's artifact values for a step on `executor` (spec 8.1): `ORDO_ARTIFACTS` when
/// the executor has `[artifacts]`, and `ORDO_ARTIFACT_<NAME>` per artifact the step names.
pub fn preamble_values(
    executor: &Executor,
    run_id: &str,
    named: &[Named],
) -> (Option<String>, Vec<(String, String)>) {
    let Some(a) = &executor.artifacts else {
        return (None, Vec::new());
    };
    let paths = named
        .iter()
        .map(|n| {
            (
                n.name.clone(),
                artifacts::executor_path(&a.root, run_id, &n.path),
            )
        })
        .collect();
    (Some(artifacts::executor_dir(&a.root, run_id)), paths)
}

/// The artifacts a step names, produced first, then consumed (paths from their producer).
pub fn named_for(
    produces: &[Produce],
    consumes: &[String],
    produced: &BTreeMap<String, Produce>,
) -> (Vec<Named>, Vec<Named>) {
    let own = produces
        .iter()
        .map(|p| Named {
            name: p.name.clone(),
            path: p.path.clone(),
        })
        .collect();
    let used = consumes
        .iter()
        .filter_map(|c| produced.get(c))
        .map(|p| Named {
            name: p.name.clone(),
            path: p.path.clone(),
        })
        .collect();
    (own, used)
}

/// Checks each `console_root` the run will use before approval (D84): it must exist and must
/// not be a symlink.
pub fn check_roots<'a>(executors: impl Iterator<Item = &'a Executor>) -> Result<(), String> {
    for e in executors {
        let Some(a) = &e.artifacts else { continue };
        let meta = std::fs::symlink_metadata(&a.console_root)
            .map_err(|_| format!("console_root {} does not exist", a.console_root))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(format!(
                "console_root {} is not a directory (or is a symlink)",
                a.console_root
            ));
        }
    }
    Ok(())
}

/// Creates `<console_root>/<run-id>/` for every distinct `console_root` the run uses (D84);
/// on failure, the run's reason.
pub fn create_dirs<'a>(
    executors: impl Iterator<Item = &'a Executor>,
    run_id: &str,
) -> Result<(), (&'static str, String)> {
    let mut roots: Vec<&str> = executors
        .filter_map(|e| e.artifacts.as_ref())
        .map(|a| a.console_root.as_str())
        .collect();
    roots.sort_unstable();
    roots.dedup();
    for root in roots {
        match artifacts::create_run_dir(root, run_id) {
            Ok(_) => {}
            Err(e @ DirError::Exists(_)) => return Err((DIR_EXISTS, e.to_string())),
            Err(e) => return Err((DIR_FAILED, e.to_string())),
        }
    }
    Ok(())
}
