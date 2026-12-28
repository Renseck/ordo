//! The dirty check of one execution tree (spec section 9.6, D16): tracked changes through
//! `git diff HEAD` on a private copy of the index, untracked non-ignored files, filter detection
//! at every config level, `dirty_ignore` globs, the refused keys (`core.splitIndex`, and D63:
//! `core.ignoreStat`, `core.checkStat`), and the tree's gitlinks (D61). A check that fails for
//! any reason never reads as clean.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ordo_model::project::DirtyMode;
use ordo_model::record::PolicyOutcome;

use crate::git::{Git, GitError, Global, Place, split_z};

/// The reason code of a failed check.
pub const FAILED: &str = "dirty-check-failed";

/// The reason code of a refused filter driver.
pub const FILTER: &str = "git-filter";

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// HEAD, when it could be read.
    pub head: Option<String>,
    /// Dirty paths after `dirty_ignore`, sorted; meaningful only when `error` is `None`.
    pub dirty: Vec<String>,
    /// Gitlinks (submodule entries, mode 160000) as `<path> <commit>`: listed, not pinned
    /// (D61).
    pub gitlinks: Vec<String>,
    /// Filter drivers the check ran.
    pub filters_ran: Vec<String>,
    /// Filter drivers referenced by tracked paths but defined at no config level.
    pub filters_undefined: Vec<String>,
    /// Whether global config applied.
    pub global_config: bool,
    /// The outcome under the policy.
    pub outcome: PolicyOutcome,
    /// The reason code of a refusal that is not "dirty" (`dirty-check-failed`, `git-filter`).
    pub reason: Option<&'static str>,
    /// git's message, or ordo's, when the check failed or a filter was refused.
    pub error: Option<String>,
}

/// The policy for one tree.
#[derive(Debug, Clone)]
pub struct Policy<'a> {
    /// What a dirty tree does.
    pub mode: DirtyMode,
    /// Globs of repo-relative paths that do not count.
    pub ignore: &'a [String],
    /// Filter drivers the check may run.
    pub allowed_filters: &'a [String],
}

/// Where the private index copy goes.
#[derive(Debug, Clone)]
pub enum CopyPlace {
    /// A directory on the console (native git): the project's `tmp/`.
    Native(PathBuf),
    /// In the executor's namespace: made with `mktemp`, copied with `cp`, removed with `rm`,
    /// each a fixed argv through the prefix.
    Namespace,
}

fn failed(head: Option<String>, message: String) -> Check {
    Check {
        head,
        dirty: Vec::new(),
        gitlinks: Vec::new(),
        filters_ran: Vec::new(),
        filters_undefined: Vec::new(),
        global_config: false,
        outcome: PolicyOutcome::Refuse,
        reason: Some(FAILED),
        error: Some(message),
    }
}

/// Runs the check. `git.global` is ignored: the check decides it from the filters. In an
/// executor namespace the user's `HOME` and `XDG_CONFIG_HOME` are resolved first, so global
/// config is found as git would find it there.
pub fn check(git: &Git, policy: &Policy<'_>, copy: &CopyPlace) -> Check {
    let mut git = git.clone();
    git.global = Global::Excluded;
    if let Place::Namespace { prefix, env, .. } = &git.place {
        let found = match namespace_user(prefix, env) {
            Ok(found) => found,
            Err(e) => return failed(None, e),
        };
        if let Place::Namespace { user, .. } = &mut git.place {
            *user = found;
        }
    }
    let head = match git.head() {
        Ok(h) => h,
        Err(e) => return failed(None, e.to_string()),
    };
    let filters = match filters(&git, policy.allowed_filters) {
        Ok(f) => f,
        Err(e) => return failed(Some(head), e.to_string()),
    };
    let (ran, undefined, global) = match filters {
        Filters::Refused(message) => {
            let mut c = failed(Some(head), message);
            c.reason = Some(FILTER);
            return c;
        }
        Filters::Run {
            ran,
            undefined,
            global,
        } => (ran, undefined, global),
    };
    if global {
        git.global = Global::Included;
    }
    let mut c = match changed(&git, copy) {
        Ok(paths) => outcome(Some(head), paths, policy),
        Err(message) => failed(Some(head), message),
    };
    if c.error.is_none() {
        match gitlinks(&git) {
            Ok(links) => c.gitlinks = links,
            Err(e) => c = failed(c.head.take(), e),
        }
    }
    c.filters_ran = ran;
    c.filters_undefined = undefined;
    c.global_config = global;
    c
}

/// The namespace user's `HOME` and `XDG_CONFIG_HOME`, each through the fixed argv
/// `<prefix> printenv <name>` (exit 1: not set there). Anything else fails the check.
fn namespace_user(
    prefix: &[String],
    env: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    let mut user = Vec::new();
    for name in ["HOME", "XDG_CONFIG_HOME"] {
        let mut argv: Vec<String> = prefix.to_vec();
        argv.extend(["printenv".to_owned(), name.to_owned()]);
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .env_clear()
            .envs(
                env.iter()
                    .filter(|(k, _)| !crate::git::is_git_var(k))
                    .cloned(),
            )
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{}: {e}", argv[0]))?;
        match out.status.code() {
            Some(0) => {}
            Some(1) => continue,
            rc => {
                return Err(format!(
                    "printenv {name} exited {rc:?}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        let value = String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        if value.is_empty() || value.contains(['\n', '\0']) {
            return Err(format!("printenv {name} gave {value:?}"));
        }
        user.push((name.to_owned(), value));
    }
    Ok(user)
}

fn outcome(head: Option<String>, paths: BTreeSet<String>, policy: &Policy<'_>) -> Check {
    let globs = match ordo_config::globs(policy.ignore) {
        Ok(g) => g,
        Err(e) => return failed(head, e),
    };
    let dirty: Vec<String> = paths.into_iter().filter(|p| !globs.is_match(p)).collect();
    let outcome = match (dirty.is_empty(), policy.mode) {
        (true, _) | (false, DirtyMode::Allow) => PolicyOutcome::Pass,
        (false, DirtyMode::Flag) => PolicyOutcome::Flag,
        (false, DirtyMode::Refuse) => PolicyOutcome::Refuse,
    };
    Check {
        head,
        dirty,
        gitlinks: Vec::new(),
        filters_ran: Vec::new(),
        filters_undefined: Vec::new(),
        global_config: false,
        outcome,
        reason: None,
        error: None,
    }
}

enum Filters {
    Run {
        ran: Vec<String>,
        undefined: Vec<String>,
        global: bool,
    },
    Refused(String),
}

/// Filter detection (spec 9.6 requirement 5): the drivers tracked paths reference through
/// `.gitattributes`, against where each is defined.
fn filters(git: &Git, allowed: &[String]) -> Result<Filters, GitError> {
    let mut all = git.clone();
    all.global = Global::Included;
    let listing = all.run(
        &[
            "config",
            "--show-scope",
            "--null",
            "--get-regexp",
            r"^filter\.",
        ],
        None,
        None,
        &[1],
    )?;
    let defined = defined_drivers(&listing.stdout);
    let tracked = git.run(&["ls-files", "-z", "--full-name"], None, None, &[])?;
    if tracked.stdout.is_empty() {
        return Ok(Filters::Run {
            ran: Vec::new(),
            undefined: Vec::new(),
            global: false,
        });
    }
    let attrs = git.run(
        &["check-attr", "-z", "--stdin", "filter"],
        None,
        Some(&tracked.stdout),
        &[],
    )?;
    let referenced = referenced_drivers(&attrs.stdout);
    let mut ran = Vec::new();
    let mut undefined = Vec::new();
    let mut global = false;
    for driver in referenced {
        let Some(scopes) = defined.get(&driver) else {
            undefined.push(driver);
            continue;
        };
        let is_allowed = allowed.contains(&driver);
        let global_only = scopes.iter().all(|s| s == "global");
        if !is_allowed && global_only {
            return Ok(Filters::Refused(format!(
                "filter driver {driver:?} is defined only in global git config, which the check \
                 excludes; list it in policy.git.allowed_filters to run it with global config"
            )));
        }
        if !is_allowed {
            return Ok(Filters::Refused(format!(
                "filter driver {driver:?} ({}) is not in policy.git.allowed_filters",
                scopes.join(", ")
            )));
        }
        global |= global_only;
        ran.push(driver);
    }
    Ok(Filters::Run {
        ran,
        undefined,
        global,
    })
}

/// `config --show-scope --null --get-regexp`: `<scope>\0<key>\n<value>\0` per entry; the driver
/// name is what lies between `filter.` and the last dot.
fn defined_drivers(bytes: &[u8]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let items: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    for pair in items.chunks(2) {
        let [scope, entry] = pair else { continue };
        let entry = String::from_utf8_lossy(entry);
        let key = entry.split('\n').next().unwrap_or_default();
        let Some(rest) = key.strip_prefix("filter.") else {
            continue;
        };
        let Some((name, _var)) = rest.rsplit_once('.') else {
            continue;
        };
        let scope = String::from_utf8_lossy(scope).into_owned();
        let scopes = out.entry(name.to_owned()).or_default();
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    out
}

/// `check-attr -z`: `<path>\0filter\0<value>\0` triples; `unspecified`, `unset` and `set` name
/// no driver.
fn referenced_drivers(bytes: &[u8]) -> BTreeSet<String> {
    let items: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    items
        .chunks(3)
        .filter_map(|t| match t {
            [_, _, value] => Some(String::from_utf8_lossy(value).into_owned()),
            _ => None,
        })
        .filter(|v| !matches!(v.as_str(), "unspecified" | "unset" | "set" | ""))
        .collect()
}

/// D63: keys that hide edits from both git and ordo, refused at any applying level.
fn hiding_keys(git: &Git) -> Result<(), String> {
    // `--type=bool` makes git read each value as it would (`2` is true); a value git cannot
    // read as a boolean fails the check.
    let values = |key: &str, typed: &[&str]| -> Result<Vec<String>, String> {
        let mut args = vec!["config"];
        args.extend_from_slice(typed);
        args.extend_from_slice(&["--get-all", key]);
        let out = git
            .run(&args, None, None, &[1])
            .map_err(|e| format!("{key}: {e} (D63)"))?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_ascii_lowercase())
            .collect())
    };
    if values("core.ignoreStat", &["--type=bool"])?
        .iter()
        .any(|v| v == "true")
    {
        return Err("core.ignoreStat is true: it hides edits from the dirty check (D63)".into());
    }
    if values("core.checkStat", &[])?
        .iter()
        .any(|v| v == "minimal")
    {
        return Err("core.checkStat is minimal: it hides edits from the dirty check (D63)".into());
    }
    Ok(())
}

/// D61: the gitlinks of the index (`ls-files -s -z`, mode 160000), as `<path> <commit>`.
fn gitlinks(git: &Git) -> Result<Vec<String>, String> {
    let out = git
        .run(&["ls-files", "-s", "-z"], None, None, &[])
        .map_err(|e| e.to_string())?;
    let mut links = Vec::new();
    for item in split_z(&out.stdout) {
        let text = String::from_utf8_lossy(item);
        let Some((meta, path)) = text.split_once('\t') else {
            continue;
        };
        let mut parts = meta.split(' ');
        if parts.next() != Some("160000") {
            continue;
        }
        let id = parts.next().unwrap_or_default();
        links.push(format!("{path} {id}"));
    }
    Ok(links)
}

/// The changed paths: tracked (on the private index copy) and untracked non-ignored.
fn changed(git: &Git, copy: &CopyPlace) -> Result<BTreeSet<String>, String> {
    let split = git
        .run(
            &["config", "--type=bool", "core.splitIndex"],
            None,
            None,
            &[1],
        )
        .map_err(|e| e.to_string())?;
    if String::from_utf8_lossy(&split.stdout).trim() == "true" {
        return Err("core.splitIndex is set: split indexes are refused until verified".into());
    }
    hiding_keys(git)?;
    let format = git
        .run(&["rev-parse", "--show-object-format"], None, None, &[])
        .map_err(|e| e.to_string())?;
    let oid_len = match String::from_utf8_lossy(&format.stdout).trim() {
        "sha1" => 20,
        "sha256" => 32,
        other => return Err(format!("unknown object format {other:?}")),
    };
    let index = git
        .run(&["rev-parse", "--git-path", "index"], None, None, &[])
        .map_err(|e| e.to_string())?;
    let index = String::from_utf8_lossy(&index.stdout).trim().to_owned();
    let private = PrivateIndex::make(git, copy, &index, oid_len)?;
    let path = private.path();
    let diff = git
        .run(
            &[
                "diff",
                "--name-only",
                "-z",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                "HEAD",
                "--",
            ],
            Some(&path),
            None,
            &[],
        )
        .map_err(|e| e.to_string())?;
    let others = git
        .run(
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--full-name",
            ],
            Some(&path),
            None,
            &[],
        )
        .map_err(|e| e.to_string())?;
    drop(private);
    Ok(split_z(&diff.stdout)
        .chain(split_z(&others.stdout))
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect())
}

/// The private copy of the index, deleted on drop (every exit path).
enum PrivateIndex {
    Native(PathBuf),
    Namespace(Git, String),
}

impl PrivateIndex {
    fn make(git: &Git, copy: &CopyPlace, index: &str, oid_len: usize) -> Result<Self, String> {
        match (copy, &git.place) {
            (CopyPlace::Native(dir), Place::Native { .. }) => {
                let source = Path::new(&git.workdir).join(index);
                // Before the bytes: when git replaces the index in between, the older time only
                // makes git compare more files.
                let written = std::fs::metadata(&source).and_then(|m| m.modified());
                let written = written.map_err(|e| format!("{index}: {e}"))?;
                let bytes = std::fs::read(&source).map_err(|e| format!("{index}: {e}"))?;
                if has_link_extension(&bytes, oid_len)? {
                    return Err("the index has a link extension: split indexes are refused \
                                until verified"
                        .into());
                }
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let target = dir.join(format!("index-{}", crate::random_suffix()));
                let guard = PrivateIndex::Native(target.clone());
                std::fs::write(&target, &bytes)
                    .map_err(|e| format!("{}: {e}", target.display()))?;
                // git compares a file by its content when it is not older than the index: a
                // copy with a time of its own would hide an edit of the same second and size.
                std::fs::File::options()
                    .write(true)
                    .open(&target)
                    .and_then(|f| f.set_modified(written))
                    .map_err(|e| format!("{}: {e}", target.display()))?;
                Ok(guard)
            }
            (CopyPlace::Namespace, Place::Namespace { .. }) => {
                let made = fixed(git, &["mktemp"])?;
                let target = String::from_utf8_lossy(&made).trim().to_owned();
                let guard = PrivateIndex::Namespace(git.clone(), target.clone());
                let source = if index.starts_with('/') {
                    index.to_owned()
                } else {
                    format!("{}/{index}", git.workdir.trim_end_matches('/'))
                };
                let bytes = fixed(git, &["cat", "--", &source])?;
                if has_link_extension(&bytes, oid_len)? {
                    return Err("the index has a link extension: split indexes are refused \
                                until verified"
                        .into());
                }
                fixed(git, &["cp", "-p", "--", &source, &target])?;
                Ok(guard)
            }
            _ => Err("the index copy place does not match the git place".into()),
        }
    }

    fn path(&self) -> String {
        match self {
            PrivateIndex::Native(p) => p.to_string_lossy().into_owned(),
            PrivateIndex::Namespace(_, p) => p.clone(),
        }
    }
}

impl Drop for PrivateIndex {
    fn drop(&mut self) {
        match self {
            PrivateIndex::Native(p) => {
                let _ = std::fs::remove_file(p);
            }
            PrivateIndex::Namespace(git, p) => {
                let _ = fixed(git, &["rm", "-f", "--", p]);
            }
        }
    }
}

/// Runs a fixed argv in the namespace: `<prefix> env -i PATH=/usr/bin:/bin <argv>`.
fn fixed(git: &Git, argv: &[&str]) -> Result<Vec<u8>, String> {
    let Place::Namespace { prefix, env, .. } = &git.place else {
        return Err("not an executor namespace".into());
    };
    let mut all: Vec<String> = prefix.clone();
    all.extend(["env", "-i", "PATH=/usr/bin:/bin"].map(str::to_owned));
    all.extend(argv.iter().map(|a| (*a).to_owned()));
    let out = std::process::Command::new(&all[0])
        .args(&all[1..])
        .env_clear()
        .envs(
            env.iter()
                .filter(|(k, _)| !crate::git::is_git_var(k))
                .cloned(),
        )
        .output()
        .map_err(|e| format!("{}: {e}", all[0]))?;
    if !out.status.success() {
        return Err(format!(
            "{} exited {:?}: {}",
            argv.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Whether an index file carries the split-index `link` extension. Walks the entries of a
/// version 2, 3 or 4 index to find where the extensions start; a malformed index is an error.
pub fn has_link_extension(bytes: &[u8], oid_len: usize) -> Result<bool, String> {
    let bad = |what: &str| Err(format!("the index copy is malformed: {what}"));
    if bytes.len() < 12 + oid_len || &bytes[..4] != b"DIRC" {
        return bad("header");
    }
    let be32 = |at: usize| -> Option<u32> {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(version), Some(count)) = (be32(4), be32(8)) else {
        return bad("header");
    };
    if !(2..=4).contains(&version) {
        return bad("version");
    }
    let end = bytes.len() - oid_len;
    let mut at = 12usize;
    for _ in 0..count {
        let Some(next) = entry_end(bytes, at, version, oid_len) else {
            return bad("entry");
        };
        at = next;
    }
    while at + 8 <= end {
        let signature = &bytes[at..at + 4];
        if signature == b"link" {
            return Ok(true);
        }
        let Some(size) = be32(at + 4) else {
            return bad("extension");
        };
        at = at + 8 + size as usize;
    }
    if at != end {
        return bad("extensions");
    }
    Ok(false)
}

fn entry_end(bytes: &[u8], start: usize, version: u32, oid_len: usize) -> Option<usize> {
    let flags_at = start + 40 + oid_len;
    let flags = u16::from_be_bytes([*bytes.get(flags_at)?, *bytes.get(flags_at + 1)?]);
    let mut at = flags_at + 2;
    if version >= 3 && flags & 0x4000 != 0 {
        at += 2;
    }
    if version == 4 {
        loop {
            let b = *bytes.get(at)?;
            at += 1;
            if b & 0x80 == 0 {
                break;
            }
        }
        let nul = bytes.get(at..)?.iter().position(|b| *b == 0)?;
        return Some(at + nul + 1);
    }
    let nul = bytes.get(at..)?.iter().position(|b| *b == 0)?;
    let len = at + nul - start;
    let padded = len + (8 - len % 8);
    let end = start + padded;
    (end <= bytes.len()).then_some(end)
}

#[cfg(test)]
#[path = "dirty_tests.rs"]
mod tests;
