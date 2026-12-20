//! Semantic checks (spec section 6.8) of the project config and of block submissions, forbid
//! patterns, and approval lints. Any error refuses the whole document (exit 10); a forbid match
//! is a policy refusal (exit 11).

use std::collections::BTreeSet;
use std::time::Duration;

use ordo_model::project::{Dialect, Executor, Handoff, LintSeverity, ProjectConfig, Target};
use ordo_model::record::ApprovalLint;
use ordo_model::submission::Submission;
use ordo_store::locks::{pattern_matches, valid_name};
use regex::Regex;

/// Why a block was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlockError {
    /// Semantic errors (exit 10).
    #[error("invalid: {}", .0.join("; "))]
    Invalid(Vec<String>),
    /// Forbid patterns matched (exit 11).
    #[error("forbid: {}", .0.join("; "))]
    Forbidden(Vec<String>),
}

/// Parses a duration in the grammar `<int>(s|m|h)` (spec 7.1); zero is refused.
pub fn parse_duration(text: &str) -> Result<Duration, String> {
    let bad = || format!("duration {text:?}: expected <int>(s|m|h), above zero");
    let (digits, unit) = text.split_at(text.len().saturating_sub(1));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let n: u64 = digits.parse().map_err(|_| bad())?;
    let secs = match unit {
        "s" => Some(n),
        "m" => n.checked_mul(60),
        "h" => n.checked_mul(3600),
        _ => None,
    };
    match secs {
        Some(s) if s > 0 => Ok(Duration::from_secs(s)),
        _ => Err(bad()),
    }
}

fn ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `pattern` is a lock-name pattern (`*` for one segment of name characters).
pub fn valid_pattern(pattern: &str) -> bool {
    !pattern.is_empty()
        && pattern
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'*'))
}

fn lock_errors(what: &str, locks: &[String], allowed: &[String], errors: &mut Vec<String>) {
    for lock in locks {
        if !valid_name(lock) {
            errors.push(format!(
                "{what}: lock {lock:?} is not a valid name ([A-Za-z0-9._:-]+, at most 128)"
            ));
            continue;
        }
        if !allowed.iter().any(|p| pattern_matches(p, lock)) {
            errors.push(format!(
                "{what}: lock {lock:?} matches no pattern in resources.allowed"
            ));
        }
    }
}

fn executor_errors(name: &str, e: &Executor, allowed: &[String], errors: &mut Vec<String>) {
    let what = format!("executors.{name}");
    if !ident(name) {
        errors.push(format!("{what}: names match [a-z][a-z0-9-]*"));
    }
    match (e.handoff, &e.file) {
        (Handoff::File, None) => errors.push(format!("{what}: handoff = \"file\" needs [file]")),
        (Handoff::Stdin, Some(_)) => {
            errors.push(format!("{what}: [file] is only for handoff = \"file\""));
        }
        _ => {}
    }
    let pwsh_file = e.dialect == Dialect::Pwsh && e.handoff == Handoff::File;
    if pwsh_file && e.file.as_ref().is_some_and(|f| f.encoding.is_none()) {
        errors.push(format!(
            "{what}: a pwsh file hand-off needs file.encoding (\"utf8\" or \"utf8-bom\")"
        ));
    }
    if e.handoff == Handoff::Stdin && e.args.iter().any(|a| a.contains("{script}")) {
        errors.push(format!("{what}: {{script}} is only for handoff = \"file\""));
    }
    if e.workdir.is_some() != e.git.is_some() {
        errors.push(format!("{what}: workdir and git go together"));
    }
    if e.target == Target::Remote && e.artifacts.is_some() {
        errors.push(format!(
            "{what}: a remote executor has no [artifacts] (D83)"
        ));
    }
    artifact_errors(&what, e, errors);
    match (&e.check, &e.check_timeout) {
        (Some(_), None) => errors.push(format!("{what}: check needs check_timeout (D34)")),
        (None, Some(_)) => errors.push(format!("{what}: check_timeout without check")),
        (Some(argv), Some(t)) => {
            if argv.is_empty() {
                errors.push(format!("{what}: check is empty"));
            }
            if let Err(e) = parse_duration(t) {
                errors.push(format!("{what}: check_timeout: {e}"));
            }
        }
        (None, None) => {}
    }
    let remote_only_local = e.argv_prefix.is_some() || e.workdir.is_some() || e.check.is_some();
    if e.target == Target::Remote && remote_only_local {
        errors.push(format!(
            "{what}: a remote executor has no argv_prefix, workdir or check"
        ));
    }
    if e.program.is_empty() {
        errors.push(format!("{what}: program is empty"));
    }
    lock_errors(&what, &e.locks, allowed, errors);
}

/// D99: `[artifacts] timeout` is required with `hash_command` or `argv_prefix`, and must parse.
fn artifact_errors(what: &str, e: &Executor, errors: &mut Vec<String>) {
    let Some(a) = &e.artifacts else {
        return;
    };
    match &a.timeout {
        Some(t) => {
            if let Err(m) = parse_duration(t) {
                errors.push(format!("{what}.artifacts.timeout: {m}"));
            }
        }
        None if a.hash_command.is_some() || e.argv_prefix.is_some() => errors.push(format!(
            "{what}.artifacts: timeout is required with hash_command or argv_prefix (D99)"
        )),
        None => {}
    }
}

fn regex_errors(what: &str, pattern: &str, errors: &mut Vec<String>) {
    if let Err(e) = Regex::new(pattern) {
        errors.push(format!("{what}: {e}"));
    }
}

/// The project config's semantic errors; empty when it is valid.
pub fn check_project(p: &ProjectConfig) -> Vec<String> {
    let mut errors = Vec::new();
    if !ident(&p.id) {
        errors.push(format!("id {:?}: ids match [a-z][a-z0-9-]*", p.id));
    }
    let allowed: Vec<String> = p
        .resources
        .as_ref()
        .map(|r| r.allowed.clone())
        .unwrap_or_default();
    for pattern in &allowed {
        if !valid_pattern(pattern) {
            errors.push(format!(
                "resources.allowed: {pattern:?} is not a lock-name pattern"
            ));
        }
    }
    for (name, e) in &p.executors {
        executor_errors(name, e, &allowed, &mut errors);
    }
    let windows = p.resources.as_ref().map(|r| r.blackout.as_slice());
    for (i, b) in windows.unwrap_or_default().iter().enumerate() {
        errors.extend(crate::blackout::errors(i, b));
    }
    for clone in &p.clones {
        if !std::path::Path::new(&clone.path).is_absolute() {
            errors.push(format!("clones: {:?} is not absolute", clone.path));
        }
    }
    for l in &p.policy.lint {
        regex_errors("policy.lint", &l.pattern, &mut errors);
    }
    for f in &p.policy.forbid {
        regex_errors("policy.forbid", &f.pattern, &mut errors);
    }
    let mut redact_names = BTreeSet::new();
    for r in &p.policy.redact {
        regex_errors(
            &format!("policy.redact.{}", r.name),
            &r.pattern,
            &mut errors,
        );
        if !ident(&r.name) || !redact_names.insert(r.name.as_str()) {
            errors.push(format!(
                "policy.redact: name {:?} is invalid or repeated",
                r.name
            ));
        }
    }
    for (what, tree) in [
        ("definitions", &p.policy.definitions),
        ("adhoc", &p.policy.adhoc),
    ] {
        if let Err(e) = crate::globs(&tree.dirty_ignore) {
            errors.push(format!("policy.{what}.dirty_ignore: {e}"));
        }
    }
    if p.policy.approval.max_lines == 0 {
        errors.push("policy.approval.max_lines: above zero".into());
    }
    errors
}

/// Checks a block against the project: semantic errors first (exit 10), then forbid patterns
/// (exit 11).
pub fn check_block(p: &ProjectConfig, s: &Submission) -> Result<(), BlockError> {
    let mut errors = Vec::new();
    if s.title.trim().is_empty() {
        errors.push("title is empty".into());
    }
    if s.script.trim().is_empty() {
        errors.push("script is empty".into());
    }
    if s.script.contains('\0') {
        errors.push("script contains NUL".into());
    }
    match p.executors.get(&s.executor) {
        None => {
            let known: Vec<&str> = p.executors.keys().map(String::as_str).collect();
            errors.push(format!(
                "executor {:?} is not defined; known: {}",
                s.executor,
                known.join(", ")
            ));
        }
        Some(e) if s.tty && e.handoff != Handoff::File => {
            errors.push(format!(
                "tty blocks need a file hand-off executor; {} uses stdin",
                s.executor
            ));
        }
        Some(_) => {}
    }
    if let Some(t) = &s.timeout
        && let Err(e) = parse_duration(t)
    {
        errors.push(format!("timeout: {e}"));
    }
    let allowed: Vec<String> = p
        .resources
        .as_ref()
        .map(|r| r.allowed.clone())
        .unwrap_or_default();
    lock_errors("locks", &s.locks, &allowed, &mut errors);
    let mut names = BTreeSet::new();
    for g in &s.gates {
        if let Err(e) = ordo_gate::check_contract_gate(g) {
            errors.push(e);
        }
        if !names.insert(g.name.as_str()) {
            errors.push(format!("gate {} is declared twice", g.name));
        }
    }
    for parser in &s.parsers {
        let kind = parser.parser.as_str();
        // Blocks take only the parsers that read the step's output (spec 10.7, D78).
        if !ordo_gate::parsers::is_scriptless(parser.parser) {
            errors.push(format!("parser {kind} is not available to blocks"));
        }
        if parser.artifact.is_some()
            || parser.file.is_some()
            || parser.script.is_some()
            || parser.timeout.is_some()
        {
            errors.push(format!(
                "parser {kind} reads the block's output: no artifact, file, script or timeout"
            ));
        }
        for g in &parser.gates {
            if let Err(e) = ordo_gate::check_parser_gate(parser.parser, g) {
                errors.push(e);
            }
            if !names.insert(g.name.as_str()) {
                errors.push(format!("gate {} is declared twice", g.name));
            }
            errors.extend(
                crate::pipeline::set_site_errors(g)
                    .into_iter()
                    .map(|e| format!("gate {}: {e}", g.name)),
            );
        }
    }
    let reason = s.no_gates.as_deref().map(str::trim).unwrap_or_default();
    if s.gates.is_empty() && s.parsers.is_empty() && reason.is_empty() {
        errors.push("a block needs at least one gate or a no_gates reason".into());
    }
    if !errors.is_empty() {
        return Err(BlockError::Invalid(errors));
    }
    let hits = forbid_hits(p, &s.script);
    if hits.is_empty() {
        return Ok(());
    }
    Err(BlockError::Forbidden(hits))
}

/// Forbid matches in `script`, one message per pattern and line.
pub fn forbid_hits(p: &ProjectConfig, script: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for f in &p.policy.forbid {
        let Ok(re) = Regex::new(&f.pattern) else {
            continue;
        };
        for (i, line) in script.lines().enumerate() {
            if re.is_match(line) {
                hits.push(format!("line {}: {} ({})", i + 1, f.reason, f.pattern));
            }
        }
    }
    hits
}

/// The approval lints of `script`: the built-in length lint, then every `policy.lint` match per
/// line. Advisory; they enforce nothing.
pub fn lints(p: &ProjectConfig, script: &str) -> Vec<ApprovalLint> {
    let mut out = Vec::new();
    let count = script.lines().count();
    let max = p.policy.approval.max_lines as usize;
    if count > max {
        out.push(ApprovalLint {
            severity: "warn".into(),
            message: format!("the script has {count} lines; policy.approval.max_lines is {max}"),
            line: None,
        });
    }
    for l in &p.policy.lint {
        let Ok(re) = Regex::new(&l.pattern) else {
            continue;
        };
        let severity = match l.severity {
            LintSeverity::Info => "info",
            LintSeverity::Warn => "warn",
        };
        for (i, line) in script.lines().enumerate() {
            if re.is_match(line) {
                out.push(ApprovalLint {
                    severity: severity.into(),
                    message: l.message.clone(),
                    line: u32::try_from(i + 1).ok(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use ordo_model::project::FileEncoding;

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
routed = false
locks = ["host:main"]

[executors.box]
program = "sh"
args = ["{script}"]
handoff = "file"
dialect = "sh"
os = "linux"
target = "local"
routed = false
[executors.box.file]
dir = "/tmp/h"
console_dir = "/tmp/h"
ext = ".sh"

[resources]
allowed = ["host:*"]

[policy.definitions]
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 3
[[policy.lint]]
pattern = '\|\|\s*true'
severity = "warn"
message = "'|| true' hides failures"
[[policy.forbid]]
pattern = 'sops\s+-d'
reason = "no decryption in ordo"
[policy.release]
default = "required"
"#;

    fn project() -> ProjectConfig {
        crate::project_from_toml(PROJECT).unwrap_or_else(|e| panic!("{e}"))
    }

    fn block(json: &str) -> Submission {
        crate::submission_from_json(json).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn durations_follow_the_grammar() {
        assert_eq!(parse_duration("10m"), Ok(Duration::from_secs(600)));
        assert_eq!(parse_duration("2h"), Ok(Duration::from_secs(7200)));
        for bad in ["", "m", "0s", "1d", "1.5m", "-1s", " 1s", "10M"] {
            assert!(parse_duration(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_example_project_is_valid_and_broken_executors_are_named() {
        assert!(check_project(&project()).is_empty());
        let mut p = project();
        if let Some(e) = p.executors.get_mut("box") {
            e.file = None;
            e.workdir = Some("/w".into());
            e.locks = vec!["db:main".into()];
        }
        let errors = check_project(&p);
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors.iter().all(|e| e.starts_with("executors.box")));
    }

    #[test]
    fn a_check_needs_a_valid_check_timeout_d34() {
        let mut p = project();
        let Some(e) = p.executors.get_mut("box") else {
            panic!("no box");
        };
        e.check = Some(vec!["true".into()]);
        e.check_timeout = None;
        let errors = check_project(&p);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("check needs check_timeout")),
            "{errors:?}"
        );
        if let Some(e) = p.executors.get_mut("box") {
            e.check_timeout = Some("0s".into());
        }
        assert!(
            check_project(&p)
                .iter()
                .any(|e| e.contains("check_timeout: duration")),
        );
        if let Some(e) = p.executors.get_mut("box") {
            e.check_timeout = Some("30s".into());
        }
        assert!(check_project(&p).is_empty(), "{:?}", check_project(&p));
        if let Some(e) = p.executors.get_mut("box") {
            e.check = None;
        }
        assert!(
            check_project(&p)
                .iter()
                .any(|e| e.contains("check_timeout without check"))
        );
    }

    #[test]
    fn a_remote_executor_has_no_artifacts_d83() {
        let mut p = project();
        let Some(e) = p.executors.values_mut().find(|e| e.argv_prefix.is_none()) else {
            panic!("the example project has an executor without argv_prefix");
        };
        e.target = Target::Remote;
        e.workdir = None;
        e.git = None;
        e.check = None;
        e.artifacts = Some(ordo_model::project::Artifacts {
            root: "/r".into(),
            console_root: "/r".into(),
            hash_command: None,
            timeout: None,
        });
        let errors = check_project(&p);
        assert!(errors.iter().any(|e| e.contains("(D83)")), "{errors:?}");
    }

    #[test]
    fn artifacts_need_a_timeout_with_hash_command_or_argv_prefix_d99() {
        let mut p = project();
        let Some(e) = p.executors.values_mut().find(|e| e.argv_prefix.is_none()) else {
            panic!("the example project has an executor without argv_prefix");
        };
        e.artifacts = Some(ordo_model::project::Artifacts {
            root: "/r".into(),
            console_root: "/r".into(),
            hash_command: None,
            timeout: None,
        });
        assert!(check_project(&p).is_empty(), "no hash_command, no prefix");
        let set = |p: &mut ProjectConfig, hash: Option<Vec<String>>, t: Option<&str>| {
            let a = p
                .executors
                .values_mut()
                .find_map(|e| e.artifacts.as_mut())
                .unwrap_or_else(|| panic!("artifacts"));
            a.hash_command = hash;
            a.timeout = t.map(str::to_owned);
        };
        set(
            &mut p,
            Some(vec!["sha256sum".into(), "{path}".into()]),
            None,
        );
        let errors = check_project(&p);
        assert!(errors.iter().any(|e| e.contains("(D99)")), "{errors:?}");
        set(
            &mut p,
            Some(vec!["sha256sum".into(), "{path}".into()]),
            Some("1x"),
        );
        let errors = check_project(&p);
        assert!(
            errors.iter().any(|e| e.contains("artifacts.timeout")),
            "{errors:?}"
        );
        set(
            &mut p,
            Some(vec!["sha256sum".into(), "{path}".into()]),
            Some("30s"),
        );
        assert!(check_project(&p).is_empty());
        set(&mut p, None, None);
        if let Some(e) = p.executors.values_mut().find(|e| e.artifacts.is_some()) {
            e.argv_prefix = Some(vec!["env".into()]);
        }
        let errors = check_project(&p);
        assert!(errors.iter().any(|e| e.contains("(D99)")), "{errors:?}");
    }

    #[test]
    fn a_pwsh_file_handoff_needs_an_encoding() {
        let mut p = project();
        if let Some(e) = p.executors.get_mut("box") {
            e.dialect = Dialect::Pwsh;
        }
        let errors = check_project(&p);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("file.encoding"), "{errors:?}");
        if let Some(f) = p.executors.get_mut("box").and_then(|e| e.file.as_mut()) {
            f.encoding = Some(FileEncoding::Utf8Bom);
        }
        assert!(check_project(&p).is_empty());
        let sh = project();
        let file = sh.executors.get("box").and_then(|e| e.file.as_ref());
        assert_eq!(file.map(|f| f.encoding()), Some(FileEncoding::Utf8));
    }

    #[test]
    fn blocks_are_checked_against_the_project() {
        let p = project();
        let ok = block(
            r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"echo hi",
                "locks":["host:main"],"gates":[{"name":"n","eq":"1"}]}"#,
        );
        assert_eq!(check_block(&p, &ok), Ok(()));
        let bad = block(
            r#"{"schema":1,"kind":"block","title":" ","executor":"nope","tty":true,"script":"x",
                "timeout":"5d","locks":["db:x"],"gates":[{"name":"tf.x","eq":"1"},{"name":"tf.x","eq":"2"}]}"#,
        );
        let Err(BlockError::Invalid(errors)) = check_block(&p, &bad) else {
            panic!("not invalid");
        };
        assert_eq!(errors.len(), 7, "{errors:?}");
        let tty = block(
            r#"{"schema":1,"kind":"block","title":"t","executor":"sh","tty":true,"script":"x",
                "no_gates":"read-only listing"}"#,
        );
        assert!(matches!(check_block(&p, &tty), Err(BlockError::Invalid(e)) if e.len() == 1));
        let none = block(r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"x"}"#);
        assert!(matches!(
            check_block(&p, &none),
            Err(BlockError::Invalid(_))
        ));
    }

    #[test]
    fn forbid_refuses_and_lints_advise() {
        let p = project();
        let s = block(
            r#"{"schema":1,"kind":"block","title":"t","executor":"sh",
                "script":"a\nsops  -d x\nb || true\nc","no_gates":"n"}"#,
        );
        let Err(BlockError::Forbidden(hits)) = check_block(&p, &s) else {
            panic!("not forbidden");
        };
        assert_eq!(hits, ["line 2: no decryption in ordo (sops\\s+-d)"]);
        let lints = lints(&p, &s.script);
        assert_eq!(lints.len(), 2);
        assert_eq!((lints[0].line, lints[1].line), (None, Some(3)));
    }
}
