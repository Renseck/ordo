//! The project config, `.ordo/project.toml` (spec section 6).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The whole project config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    /// The file-format major.
    pub schema: u32,
    /// The lowest ordo version that reads this file (semver).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ordo: Option<String>,
    /// The project id, `[a-z][a-z0-9-]*`; keys the state dir.
    pub id: String,
    /// A display name.
    pub name: String,
    /// Pipeline file globs, relative to the definitions tree (P1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pipelines: Vec<String>,
    /// Other roots of this project allowed by the collision check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clones: Vec<Clone>,
    /// The executors, by name.
    pub executors: BTreeMap<String, Executor>,
    /// Resource locks and blackout windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Resources>,
    /// Policies.
    pub policy: Policy,
    /// Retention rules; without them nothing is offered for pruning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
}

/// A declared clone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clone {
    /// The clone's absolute root.
    pub path: String,
}

/// How the step text reaches the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Handoff {
    /// Written to the program's stdin.
    Stdin,
    /// Written to a per-run file passed as `{script}`.
    File,
}

/// The quoting dialect of the preamble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    /// GNU bash.
    Bash,
    /// POSIX sh.
    Sh,
    /// PowerShell 7.
    Pwsh,
}

/// Where the program runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    /// Windows.
    Windows,
    /// Linux.
    Linux,
}

/// Local or remote target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// The command runs where it is spawned.
    Local,
    /// The command runs on another host; its outcome after a kill is unknown.
    Remote,
}

/// One executor (spec section 6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Executor {
    /// A path, or a bare name looked up on PATH at console start.
    pub program: String,
    /// Fixed arguments; may contain `{script}` (file hand-off only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The hand-off.
    pub handoff: Handoff,
    /// The preamble's dialect.
    pub dialect: Dialect,
    /// Where `program` runs.
    pub os: Os,
    /// Local or remote.
    pub target: Target,
    /// Whether the project routes this program through ordo.
    #[serde(default)]
    pub routed: bool,
    /// Locks taken by every step on this executor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Runs a fixed argv in the executor's namespace without a shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argv_prefix: Option<Vec<String>>,
    /// The execution tree, in the executor's namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    /// The git program in the executor's namespace; required with `workdir`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    /// A fixed argv run through `argv_prefix` at console start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Vec<String>>,
    /// The time limit of `check`, `<int>(s|m|h)`; required when `check` is set (D34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_timeout: Option<String>,
    /// A snippet in the executor's dialect, part of the preamble.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<String>,
    /// The file hand-off directories; required with `handoff = "file"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileHandoff>,
    /// The artifact roots (P1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Artifacts>,
    /// The environment allowlist additions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Env>,
}

/// File hand-off directories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileHandoff {
    /// The directory in the executor's namespace.
    pub dir: String,
    /// The same directory as the operator client sees it.
    pub console_dir: String,
    /// The hand-off file extension, with its dot.
    pub ext: String,
    /// The hand-off file's encoding (D26): required for dialect pwsh, `utf8` when absent for
    /// bash and sh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<FileEncoding>,
}

/// How a hand-off file is encoded (D26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FileEncoding {
    /// UTF-8, no byte order mark.
    #[serde(rename = "utf8")]
    Utf8,
    /// UTF-8 after the byte order mark EF BB BF (Windows PowerShell 5.1 reads a file without
    /// it as ANSI, V32).
    #[serde(rename = "utf8-bom")]
    Utf8Bom,
}

impl FileHandoff {
    /// The encoding in effect: the configured one, `utf8` when absent.
    pub fn encoding(&self) -> FileEncoding {
        self.encoding.unwrap_or(FileEncoding::Utf8)
    }
}

/// Artifact roots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Artifacts {
    /// The root in the executor's namespace.
    pub root: String,
    /// The same root as the operator client sees it.
    pub console_root: String,
    /// A fixed argv that hashes `{path}`, run through `argv_prefix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_command: Option<Vec<String>>,
    /// The time limit of `hash_command` and of `rm` through `argv_prefix` (`<int>(s|m|h)`);
    /// required when the executor has either (D99).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
}

/// Environment additions to the OS minimum.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Env {
    /// Names copied from the operator client's environment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inherit: Vec<String>,
    /// Fixed values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, String>,
}

/// Lock names and blackout windows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    /// Allowed lock-name patterns; `*` matches `[A-Za-z0-9._-]+`.
    #[serde(default)]
    pub allowed: Vec<String>,
    /// Blackout windows (P1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blackout: Vec<Blackout>,
}

/// One blackout window (P1; spec section 6.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Blackout {
    /// A lock-name pattern.
    pub resource: String,
    /// Weekdays, `Mon`..`Sun`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weekdays: Vec<String>,
    /// A day-of-month range, `a-b`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<String>,
    /// Window start, `HH:MM`.
    pub from: String,
    /// Window end, `HH:MM`.
    pub to: String,
    /// The IANA time zone.
    pub tz: String,
    /// Minutes before `from` in which no step starts.
    pub margin_minutes: u32,
}

/// What a dirty execution tree does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DirtyMode {
    /// The run is refused (exit 11).
    Refuse,
    /// Shown highlighted at approval and recorded.
    Flag,
    /// Recorded.
    Allow,
}

/// A dirty policy for one source of definitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreePolicy {
    /// The policy ref (definitions only; P1).
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// What a dirty tree does.
    pub dirty: DirtyMode,
    /// Globs of paths that do not count as dirty.
    #[serde(default)]
    pub dirty_ignore: Vec<String>,
}

/// The built-in approval lint threshold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPolicy {
    /// Script lines per step above which the length lint warns.
    pub max_lines: u32,
}

/// A lint severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LintSeverity {
    /// Informational.
    Info,
    /// A warning.
    Warn,
}

/// One project lint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lint {
    /// A regex over each script line.
    pub pattern: String,
    /// Its severity.
    pub severity: LintSeverity,
    /// The message shown.
    pub message: String,
}

/// One forbid pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Forbid {
    /// A regex over the script.
    pub pattern: String,
    /// Why it is forbidden.
    pub reason: String,
}

/// One redaction rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Redact {
    /// The rule's name, shown in `[REDACTED:<name>]`.
    pub name: String,
    /// A regex.
    pub pattern: String,
}

/// Whether records need a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseMode {
    /// A human releases each record before the agent reads its output.
    Required,
    /// Records are readable at once.
    None,
}

/// The release policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleasePolicy {
    /// The project default.
    pub default: ReleaseMode,
}

/// The git policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GitPolicy {
    /// Filter drivers the dirty check may run.
    #[serde(default)]
    pub allowed_filters: Vec<String>,
}

/// All policies (spec section 6.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// The definitions policy (P1).
    pub definitions: TreePolicy,
    /// The dirty policy for ad-hoc blocks.
    pub adhoc: TreePolicy,
    /// The approval lint threshold.
    pub approval: ApprovalPolicy,
    /// Project lints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lint: Vec<Lint>,
    /// Forbid patterns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbid: Vec<Forbid>,
    /// Redaction rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redact: Vec<Redact>,
    /// The release policy.
    pub release: ReleasePolicy,
    /// The git policy.
    #[serde(default)]
    pub git: GitPolicy,
}

/// Retention rules (spec section 6.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Retention {
    /// Days a succeeded run is kept.
    pub keep_days: u32,
    /// Days a failed run is kept.
    pub keep_failed_days: u32,
    /// Runs always kept, newest first.
    pub keep_min_runs: u32,
}
