//! Artifacts on disk (spec 11.8, D43, D59, D83, D84, D85): the run's directory, the
//! per-component symlink check, hashing through `console_root` or `hash_command`, and deleting
//! one artifact.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::fixed::{Fixed, FixedEnd, run_fixed};

/// Why the run's artifact directory could not be created (D84).
#[derive(Debug, thiserror::Error)]
pub enum DirError {
    /// The run id is not a single plain path component.
    #[error("run id {0:?} is not a plain directory name")]
    RunId(String),
    /// `console_root` does not exist or is not a directory.
    #[error("console_root {0} does not exist or is not a directory")]
    RootMissing(String),
    /// `console_root` is a symlink.
    #[error("console_root {0} is a symlink")]
    RootSymlink(String),
    /// `<console_root>/<run-id>` already exists (reason `artifact-dir-exists`).
    #[error("{0} already exists")]
    Exists(String),
    /// Any other I/O error.
    #[error("{0}: {1}")]
    Io(String, io::Error),
}

/// Why an artifact could not be hashed: the step fails with reason `artifact-missing` (D42).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct HashError(pub String);

/// Whether `id` is a plain directory name: ASCII letters, digits, `-` and `_` only (D84).
pub fn valid_run_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Checks that `console_root` is an existing directory and not a symlink (D84).
fn check_root(console_root: &str) -> Result<PathBuf, DirError> {
    let root = PathBuf::from(console_root);
    let meta =
        fs::symlink_metadata(&root).map_err(|_| DirError::RootMissing(console_root.to_owned()))?;
    if meta.file_type().is_symlink() {
        return Err(DirError::RootSymlink(console_root.to_owned()));
    }
    if !meta.is_dir() {
        return Err(DirError::RootMissing(console_root.to_owned()));
    }
    Ok(root)
}

/// Creates `<console_root>/<run-id>/` with `create_dir`, never `create_dir_all` (D84).
pub fn create_run_dir(console_root: &str, run_id: &str) -> Result<PathBuf, DirError> {
    if !valid_run_id(run_id) {
        return Err(DirError::RunId(run_id.to_owned()));
    }
    let dir = check_root(console_root)?.join(run_id);
    match fs::create_dir(&dir) {
        Ok(()) => Ok(dir),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            Err(DirError::Exists(dir.display().to_string()))
        }
        Err(e) => Err(DirError::Io(dir.display().to_string(), e)),
    }
}

/// What the per-component check found at the final component.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Last {
    /// A regular file.
    File,
    /// A symlink (never followed).
    Symlink,
    /// Nothing.
    Absent,
}

/// Walks `<console_root>/<run-id>/<rel>` with `symlink_metadata` per component, `<run-id>`
/// included (D59, D84). Every component before the last must be a real directory; the result
/// says what the last one is. A symlinked or missing parent, or a last component that is a
/// directory or another non-file, is an error.
pub fn walk(console_root: &str, run_id: &str, rel: &str) -> Result<(PathBuf, Last), HashError> {
    if !valid_run_id(run_id) {
        return Err(HashError(format!(
            "run id {run_id:?} is not a plain directory name"
        )));
    }
    ordo_config::defs::check_path(rel, false).map_err(HashError)?;
    if rel.ends_with('/') {
        return Err(HashError(format!("{rel:?} names a directory")));
    }
    let root = check_root(console_root).map_err(|e| HashError(e.to_string()))?;
    let mut parts: Vec<&str> = vec![run_id];
    parts.extend(rel.split('/'));
    let mut path = root;
    let last = parts.len() - 1;
    for (i, part) in parts.iter().enumerate() {
        path.push(part);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            // Every earlier component was a real directory, so nothing was followed: a
            // missing `<run-id>` or subdirectory means the file is absent.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok((path, Last::Absent));
            }
            Err(e) => return Err(HashError(format!("{part}: {}", e.kind()))),
        };
        if meta.file_type().is_symlink() {
            if i == last {
                return Ok((path, Last::Symlink));
            }
            return Err(HashError(format!("{part} is a symlink")));
        }
        if i < last && !meta.is_dir() {
            return Err(HashError(format!("{part} is not a directory")));
        }
        if i == last && !meta.is_file() {
            return Err(HashError(format!("{rel} is not a regular file")));
        }
    }
    Ok((path, Last::File))
}

/// The sha256 of a file, read in chunks.
pub fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Parses `hash_command` output (D43): 64 hex digits, then whitespace or the end of the
/// output. The digest is returned in lower case.
pub fn parse_hash_output(out: &[u8]) -> Result<String, HashError> {
    let bad = || HashError("hash_command output does not start with a sha256".into());
    let head = out.get(..64).ok_or_else(bad)?;
    if !head.iter().all(u8::is_ascii_hexdigit) {
        return Err(bad());
    }
    if out.get(64).is_some_and(|b| !b.is_ascii_whitespace()) {
        return Err(bad());
    }
    Ok(String::from_utf8_lossy(head).to_ascii_lowercase())
}

/// The artifact's path in the executor's namespace: `<root>/<run-id>/<rel>` (spec 8.1).
pub fn executor_path(root: &str, run_id: &str, rel: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    format!("{root}/{run_id}/{rel}")
}

/// The run directory in the executor's namespace: `<root>/<run-id>` (`ORDO_ARTIFACTS`).
pub fn executor_dir(root: &str, run_id: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    format!("{root}/{run_id}")
}

/// How a `hash_command` runs: its fixed argv after `argv_prefix` (spec 6.3), with a minimal
/// environment, no shell, no stdin.
pub struct HashCommand<'a> {
    /// The resolved program of the first argv element.
    pub program: PathBuf,
    /// The remaining argv: the rest of `argv_prefix` (with `{workdir}`) and `hash_command`
    /// (with `{path}`).
    pub args: Vec<String>,
    /// The child's environment.
    pub env: &'a [(String, String)],
    /// `[artifacts] timeout` (D99): the whole tree is killed when it expires.
    pub timeout: Duration,
}

/// Builds the argv of a `hash_command` for one artifact: `argv_prefix`, then `hash_command`,
/// each element substituted on its own (spec 6.3): `{workdir}` when the executor has one, and
/// `{path}`. Returns the full argv; the caller resolves its first element.
pub fn hash_argv(
    prefix: Option<&[String]>,
    workdir: Option<&str>,
    command: &[String],
    path: &str,
) -> Vec<String> {
    let fill = |a: &String| {
        let a = a.replace("{path}", path);
        match workdir {
            Some(w) => a.replace("{workdir}", w),
            None => a,
        }
    };
    prefix
        .unwrap_or_default()
        .iter()
        .chain(command)
        .map(fill)
        .collect()
}

/// Runs a `hash_command` and parses its output (D43). A non-zero exit is an error.
/// It runs as a fixed argv within its timeout (D99); a timeout is an error.
pub fn run_hash_command(cmd: &HashCommand) -> Result<String, HashError> {
    let run = run_fixed(&Fixed {
        program: cmd.program.clone(),
        args: cmd.args.clone(),
        env: cmd.env.to_vec(),
        timeout: cmd.timeout,
    });
    match run.end {
        FixedEnd::Exited(Some(0)) => parse_hash_output(&run.stdout),
        FixedEnd::Exited(code) => Err(HashError(format!(
            "hash_command exited with {}",
            code.map_or("a signal".into(), |c| c.to_string())
        ))),
        FixedEnd::Timeout => Err(HashError("hash_command timed out".into())),
        FixedEnd::Spawn(e) | FixedEnd::LeftOpen(e) => Err(HashError(format!("hash_command: {e}"))),
    }
}

/// Hashes a produced or consumed artifact (D42, D43, D59): the per-component check through
/// `console_root` first, then either the file's own bytes or the `hash_command`.
pub fn hash(
    console_root: &str,
    run_id: &str,
    rel: &str,
    command: Option<&HashCommand>,
) -> Result<String, HashError> {
    let (path, last) = walk(console_root, run_id, rel)?;
    match last {
        Last::File => {}
        Last::Symlink => return Err(HashError(format!("{rel} is a symlink"))),
        Last::Absent => return Err(HashError(format!("{rel} does not exist"))),
    }
    match command {
        Some(c) => run_hash_command(c),
        None => hash_file(&path).map_err(|e| HashError(format!("{rel}: {}", e.kind()))),
    }
}

/// How deleting one artifact went (D59, D85).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deletion {
    /// It was deleted.
    Deleted,
    /// It was already absent: `deleted: true`, detail `already-absent`.
    AlreadyAbsent,
    /// It could not be deleted: `deleted: false` and a warning.
    Failed(String),
}

impl Deletion {
    /// Whether the file is gone.
    pub fn deleted(&self) -> bool {
        !matches!(self, Deletion::Failed(_))
    }

    /// The record's detail.
    pub fn detail(&self) -> Option<String> {
        match self {
            Deletion::Deleted => None,
            Deletion::AlreadyAbsent => Some("already-absent".into()),
            Deletion::Failed(e) => Some(e.clone()),
        }
    }
}

/// How a final-component symlink is removed when the executor has an `argv_prefix` (D59):
/// the fixed argv `rm -f -- <root>/<run-id>/<path>` after the prefix, no shell.
pub struct RmCommand<'a> {
    /// The resolved program of the prefix's first element.
    pub program: PathBuf,
    /// The rest of the prefix, with `{workdir}` filled.
    pub prefix_args: Vec<String>,
    /// The child's environment.
    pub env: &'a [(String, String)],
    /// The artifact root in the executor's namespace.
    pub root: String,
    /// `[artifacts] timeout` (D99): the whole tree is killed when it expires.
    pub timeout: Duration,
}

/// Deletes one artifact (D59, D84, D85): the per-component check, `<run-id>` included; never
/// through a symlinked parent, never `-r`, never through a shell. A regular file is removed
/// with `remove_file`; a final symlink with `rm` through the prefix, or `remove_file` without
/// one, and is looked at again after the `rm` (D194); an absent file is `already-absent`.
pub fn delete(console_root: &str, run_id: &str, rel: &str, rm: Option<&RmCommand>) -> Deletion {
    let (path, last) = match walk(console_root, run_id, rel) {
        Ok(w) => w,
        Err(e) => return Deletion::Failed(e.0),
    };
    let removed = match (last, rm) {
        (Last::Absent, _) => return Deletion::AlreadyAbsent,
        (Last::File, _) | (Last::Symlink, None) => {
            fs::remove_file(&path).map_err(|e| format!("{rel}: {}", e.kind()))
        }
        (Last::Symlink, Some(rm)) => {
            run_rm(rm, &executor_path(&rm.root, run_id, rel)).and_then(|()| gone(&path))
        }
    };
    match removed {
        Ok(()) => Deletion::Deleted,
        Err(e) => Deletion::Failed(e),
    }
}

/// Whether `<console_root>/<run-id>` is there: `None` when it is absent. A root or run directory
/// that is missing its parent, a symlink, or not a directory is an error, never "absent".
pub fn run_dir(console_root: &str, run_id: &str) -> Result<Option<PathBuf>, HashError> {
    if !valid_run_id(run_id) {
        return Err(HashError(format!(
            "run id {run_id:?} is not a plain directory name"
        )));
    }
    let dir = check_root(console_root)
        .map_err(|e| HashError(e.to_string()))?
        .join(run_id);
    let meta = match fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(HashError(format!("{}: {}", dir.display(), e.kind()))),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(HashError(format!(
            "{} is a symlink or not a directory",
            dir.display()
        )));
    }
    Ok(Some(dir))
}

/// Deletes `<console_root>/<run-id>/` with everything in it (prune, D120): every entry is looked
/// at with `symlink_metadata`, a symlink is removed and never descended into, files go first and
/// directories bottom-up. A failure does not stop the rest, and nothing outside `<run-id>` is
/// touched.
pub fn delete_run_dir(console_root: &str, run_id: &str, rm: Option<&RmCommand>) -> Deletion {
    let dir = match run_dir(console_root, run_id) {
        Ok(Some(d)) => d,
        Ok(None) => return Deletion::AlreadyAbsent,
        Err(e) => return Deletion::Failed(e.0),
    };
    let mut failed = Vec::new();
    delete_tree(&dir, run_id, "", rm, &mut failed);
    match failed.split_first() {
        None => Deletion::Deleted,
        Some((first, [])) => Deletion::Failed(first.clone()),
        Some((first, more)) => Deletion::Failed(format!("{first} (and {} more)", more.len())),
    }
}

/// Empties and removes the real directory `dir`; `rel` is its path under `<run-id>`.
fn delete_tree(
    dir: &Path,
    run_id: &str,
    rel: &str,
    rm: Option<&RmCommand>,
    failed: &mut Vec<String>,
) {
    let before = failed.len();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return failed.push(format!("{}: {}", dir.display(), e.kind())),
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                failed.push(format!("{}: {}", dir.display(), e.kind()));
                continue;
            }
        };
        let path = entry.path();
        let name = entry.file_name();
        let child = name.to_str().map(|n| match rel {
            "" => n.to_owned(),
            _ => format!("{rel}/{n}"),
        });
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                failed.push(format!("{}: {}", path.display(), e.kind()));
                continue;
            }
        };
        if meta.is_dir() && !meta.file_type().is_symlink() {
            // A name that is not UTF-8 only matters for a symlink below it: `rm` could not be
            // given its path, so the lossy form fails there instead of naming another file.
            let child = child.unwrap_or_else(|| "\u{fffd}".to_owned());
            delete_tree(&path, run_id, &child, rm, failed);
            continue;
        }
        let removed = match (meta.file_type().is_symlink(), rm, child) {
            (true, Some(rm), Some(child)) if !child.contains('\u{fffd}') => {
                run_rm(rm, &executor_path(&rm.root, run_id, &child)).and_then(|()| gone(&path))
            }
            (true, Some(_), _) => Err("a symlink whose path is not UTF-8".to_owned()),
            (true, None, _) => remove_link(&path, &meta).map_err(|e| e.kind().to_string()),
            (false, _, _) => fs::remove_file(&path).map_err(|e| e.kind().to_string()),
        };
        if let Err(why) = removed {
            failed.push(format!("{}: {why}", path.display()));
        }
    }
    // With something left in it, the directory cannot go; the reason is already listed.
    if failed.len() > before {
        return;
    }
    if let Err(e) = fs::remove_dir(dir) {
        failed.push(format!("{}: {}", dir.display(), e.kind()));
    }
}

/// `rm -f` succeeds for a path that does not exist, so its rc does not say the link is gone.
fn gone(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err("still there after rm".to_owned()),
    }
}

/// Removes a symlink itself, never what it points to.
#[cfg(unix)]
fn remove_link(path: &Path, _meta: &fs::Metadata) -> io::Result<()> {
    fs::remove_file(path)
}

/// Removes a symlink or junction itself, never what it points to: Windows removes a link to a
/// directory as a directory.
#[cfg(windows)]
fn remove_link(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    if meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return fs::remove_dir(path);
    }
    fs::remove_file(path)
}

/// `rm -f -- <path>` through the prefix as a fixed argv within its timeout (D99).
fn run_rm(rm: &RmCommand, path: &str) -> Result<(), String> {
    let mut args = rm.prefix_args.clone();
    args.extend(["rm", "-f", "--", path].map(str::to_owned));
    let run = run_fixed(&Fixed {
        program: rm.program.clone(),
        args,
        env: rm.env.to_vec(),
        timeout: rm.timeout,
    });
    match run.end {
        FixedEnd::Exited(Some(0)) => Ok(()),
        FixedEnd::Exited(code) => Err(format!(
            "rm exited with {}",
            code.map_or("a signal".into(), |c| c.to_string())
        )),
        FixedEnd::Timeout => Err("rm timed out".into()),
        FixedEnd::Spawn(e) | FixedEnd::LeftOpen(e) => Err(format!("rm: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ordo-artifacts-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        dir
    }

    #[test]
    fn the_run_dir_is_created_once_d84() {
        let root = temp("dir");
        let r = root.to_string_lossy().to_string();
        assert!(create_run_dir(&r, "run-1").is_ok());
        assert!(matches!(
            create_run_dir(&r, "run-1"),
            Err(DirError::Exists(_))
        ));
        assert!(matches!(
            create_run_dir(&r, "../x"),
            Err(DirError::RunId(_))
        ));
        let missing = root.join("nope").to_string_lossy().to_string();
        assert!(matches!(
            create_run_dir(&missing, "run-2"),
            Err(DirError::RootMissing(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    /// Links `link` to the directory `to`: a symlink, or a junction, which needs no privilege.
    fn link_dir(to: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).unwrap_or_else(|e| panic!("{e}"));
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link)
                .arg(to)
                .output();
            assert!(made.is_ok_and(|o| o.status.success()), "mklink /J");
        }
    }

    #[test]
    fn a_run_dir_goes_with_undeclared_files_and_never_through_a_link_d120() {
        let root = temp("prune");
        let r = root.to_string_lossy().to_string();
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap_or_else(|e| panic!("{e}"));
        fs::write(outside.join("keep"), b"k").unwrap_or_else(|e| panic!("{e}"));
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        let other = create_run_dir(&r, "run-2").unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir_all(dir.join("a/b/empty")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("a/b/undeclared"), b"u").unwrap_or_else(|e| panic!("{e}"));
        link_dir(&outside, &dir.join("a").join("link"));
        assert_eq!(delete_run_dir(&r, "run", None), Deletion::Deleted);
        assert!(!dir.exists());
        assert!(other.is_dir());
        assert_eq!(fs::read(outside.join("keep")).ok(), Some(b"k".to_vec()));
        assert_eq!(delete_run_dir(&r, "run", None), Deletion::AlreadyAbsent);
        // The run directory itself is a link: refused, and nothing behind it is touched.
        link_dir(&outside, &root.join("run"));
        assert!(matches!(
            delete_run_dir(&r, "run", None),
            Deletion::Failed(_)
        ));
        assert!(matches!(
            delete_run_dir(&r, "../outside", None),
            Deletion::Failed(_)
        ));
        let gone = root.join("nope").to_string_lossy().to_string();
        assert!(matches!(
            delete_run_dir(&gone, "run", None),
            Deletion::Failed(_)
        ));
        assert!(outside.join("keep").is_file());
        assert!(remove_link_at(&root.join("run")).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    fn remove_link_at(path: &Path) -> io::Result<()> {
        remove_link(path, &fs::symlink_metadata(path)?)
    }

    #[test]
    fn an_rm_that_removes_nothing_is_a_failure_and_the_rest_still_goes_d120() {
        let Some(program) = crate::shells::for_test(crate::shells::Shell::Sh) else {
            return;
        };
        let root = temp("prune-rm");
        let r = root.to_string_lossy().to_string();
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap_or_else(|e| panic!("{e}"));
        link_dir(&outside, &dir.join("link"));
        fs::write(dir.join("file"), b"f").unwrap_or_else(|e| panic!("{e}"));
        let lookup = |k: &str| std::env::var(k).ok();
        let env = crate::env::child_env(None, &lookup);
        // rc 0 without removing anything, as `rm -f` does for a path that is not there.
        let rm = RmCommand {
            program,
            prefix_args: vec!["-c".into(), "exit 0".into()],
            env: &env,
            root: r.clone(),
            timeout: Duration::from_secs(20),
        };
        let Deletion::Failed(why) = delete_run_dir(&r, "run", Some(&rm)) else {
            panic!("the link is still there");
        };
        assert!(why.contains("still there after rm"), "{why}");
        assert!(!dir.join("file").exists());
        assert!(dir.is_dir());
        assert!(remove_link_at(&dir.join("link")).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    /// The same for one artifact (D194): its deletion looks at the link again too.
    #[test]
    fn an_rm_that_removes_nothing_does_not_delete_the_symlink_d194() {
        let Some(program) = crate::shells::for_test(crate::shells::Shell::Sh) else {
            return;
        };
        let root = temp("delete-rm");
        let r = root.to_string_lossy().to_string();
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        let outside = root.join("outside");
        fs::create_dir(&outside).unwrap_or_else(|e| panic!("{e}"));
        link_dir(&outside, &dir.join("link"));
        let lookup = |k: &str| std::env::var(k).ok();
        let env = crate::env::child_env(None, &lookup);
        let rm = RmCommand {
            program,
            prefix_args: vec!["-c".into(), "exit 0".into()],
            env: &env,
            root: r.clone(),
            timeout: Duration::from_secs(20),
        };
        assert_eq!(walk(&r, "run", "link").map(|w| w.1), Ok(Last::Symlink));
        assert_eq!(
            delete(&r, "run", "link", Some(&rm)),
            Deletion::Failed("still there after rm".into())
        );
        assert!(remove_link_at(&dir.join("link")).is_ok());
        assert!(outside.is_dir());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hashing_reads_a_regular_file_and_refuses_the_rest() {
        let root = temp("hash");
        let r = root.to_string_lossy().to_string();
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir(dir.join("sub")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("sub/a.bin"), b"abc").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            hash(&r, "run", "sub/a.bin", None),
            Ok("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into())
        );
        assert!(hash(&r, "run", "sub/b.bin", None).is_err());
        assert!(hash(&r, "run", "sub", None).is_err());
        assert!(hash(&r, "run", "../run/sub/a.bin", None).is_err());
        assert!(hash(&r, "other", "sub/a.bin", None).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_directory_on_the_path_is_absent_and_fails_hashing() {
        let root = temp("absent");
        let r = root.to_string_lossy().to_string();
        assert_eq!(walk(&r, "run", "sub/a.bin").map(|w| w.1), Ok(Last::Absent));
        create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(walk(&r, "run", "sub/a.bin").map(|w| w.1), Ok(Last::Absent));
        assert_eq!(walk(&r, "run", "a.bin").map(|w| w.1), Ok(Last::Absent));
        assert!(hash(&r, "run", "sub/a.bin", None).is_err());
        assert!(hash(&r, "nope", "a.bin", None).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    fn sh_hash(script: &str, timeout: Duration) -> Option<Result<String, HashError>> {
        let program = crate::shells::for_test(crate::shells::Shell::Sh)?;
        // The OS minimum, never PATH alone: a Git for Windows process started without TEMP and
        // TMP sets the shared /tmp of every live MSYS process to a folder the user cannot write.
        let lookup = |k: &str| std::env::var(k).ok();
        let env = crate::env::child_env(None, &lookup);
        Some(run_hash_command(&HashCommand {
            program,
            args: vec!["-c".into(), script.into()],
            env: &env,
            timeout,
        }))
    }

    #[test]
    fn a_hash_command_is_bounded_by_its_timeout_d99() {
        let h = "a".repeat(64);
        let Some(ok) = sh_hash(&format!("echo {h}"), Duration::from_secs(30)) else {
            return;
        };
        assert_eq!(ok, Ok(h));
        let Some(slow) = sh_hash("while :; do :; done", Duration::from_secs(1)) else {
            return;
        };
        assert_eq!(slow, Err(HashError("hash_command timed out".into())));
        let Some(failed) = sh_hash("exit 4", Duration::from_secs(30)) else {
            return;
        };
        assert_eq!(failed, Err(HashError("hash_command exited with 4".into())));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_component_fails_hashing_d59_d84() {
        let root = temp("link");
        let r = root.to_string_lossy().to_string();
        let outside = temp("outside");
        fs::write(outside.join("a.bin"), b"x").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&outside, root.join("run")).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            hash(&r, "run", "a.bin", None).is_err(),
            "a symlinked <run-id>"
        );
        fs::remove_file(root.join("run")).unwrap_or_else(|e| panic!("{e}"));
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&outside, dir.join("sub")).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            hash(&r, "run", "sub/a.bin", None).is_err(),
            "a symlinked parent"
        );
        std::os::unix::fs::symlink(outside.join("a.bin"), dir.join("f"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(walk(&r, "run", "f").map(|w| w.1), Ok(Last::Symlink));
        assert!(hash(&r, "run", "f", None).is_err(), "a final symlink");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn deleting_removes_a_file_and_reports_an_absent_one_d85() {
        let root = temp("delete");
        let r = root.to_string_lossy().to_string();
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("s.bin"), b"secret").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(delete(&r, "run", "s.bin", None), Deletion::Deleted);
        assert!(!dir.join("s.bin").exists());
        let again = delete(&r, "run", "s.bin", None);
        assert_eq!(again, Deletion::AlreadyAbsent);
        assert!(again.deleted());
        assert_eq!(again.detail().as_deref(), Some("already-absent"));
        fs::create_dir(dir.join("d")).unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(delete(&r, "run", "d", None), Deletion::Failed(_)));
        assert!(dir.join("d").is_dir(), "never -r");
        assert!(matches!(
            delete(&r, "run", "../x", None),
            Deletion::Failed(_)
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_run_dir_or_subdirectory_is_already_absent() {
        let root = temp("dabsent");
        let r = root.to_string_lossy().to_string();
        assert_eq!(delete(&r, "run", "s.bin", None), Deletion::AlreadyAbsent);
        assert_eq!(
            delete(&r, "run", "sub/s.bin", None),
            Deletion::AlreadyAbsent
        );
        create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            delete(&r, "run", "sub/deeper/s.bin", None),
            Deletion::AlreadyAbsent
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn an_rm_through_the_prefix_is_bounded_by_its_timeout_d99() {
        let root = temp("drm");
        let r = root.to_string_lossy().to_string();
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink("/nonexistent", dir.join("l")).unwrap_or_else(|e| panic!("{e}"));
        let Some(program) = crate::shells::for_test(crate::shells::Shell::Sh) else {
            return;
        };
        // The OS minimum, never PATH alone: a Git for Windows process started without TEMP and
        // TMP sets the shared /tmp of every live MSYS process to a folder the user cannot write.
        let lookup = |k: &str| std::env::var(k).ok();
        let env = crate::env::child_env(None, &lookup);
        // The "prefix" `sh -c 'sleep 30' sh` swallows the rm argv and hangs.
        let rm = RmCommand {
            program,
            prefix_args: vec!["-c".into(), "sleep 30".into(), "sh".into()],
            env: &env,
            root: r.clone(),
            timeout: Duration::from_secs(1),
        };
        assert_eq!(
            delete(&r, "run", "l", Some(&rm)),
            Deletion::Failed("rm timed out".into())
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn deleting_never_goes_through_a_symlinked_parent_d59() {
        let root = temp("dlink");
        let r = root.to_string_lossy().to_string();
        let outside = temp("doutside");
        fs::write(outside.join("s.bin"), b"x").unwrap_or_else(|e| panic!("{e}"));
        let dir = create_run_dir(&r, "run").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&outside, dir.join("sub")).unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(
            delete(&r, "run", "sub/s.bin", None),
            Deletion::Failed(_)
        ));
        assert!(outside.join("s.bin").exists());
        std::os::unix::fs::symlink(outside.join("s.bin"), dir.join("l"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(delete(&r, "run", "l", None), Deletion::Deleted);
        assert!(
            outside.join("s.bin").exists(),
            "the link goes, not its target"
        );
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn hash_command_output_is_parsed_strictly_d43() {
        let h = "A".repeat(64);
        assert_eq!(parse_hash_output(h.as_bytes()), Ok("a".repeat(64)));
        assert!(parse_hash_output(format!("{h}  /x/y\n").as_bytes()).is_ok());
        assert!(parse_hash_output(format!("{h}x").as_bytes()).is_err());
        assert!(parse_hash_output("g".repeat(64).as_bytes()).is_err());
        assert!(parse_hash_output(b"abc").is_err());
        assert!(parse_hash_output(format!(" {h}").as_bytes()).is_err());
    }

    #[test]
    fn the_hash_argv_fills_workdir_and_path_only() {
        let prefix = vec![
            "wsl.exe".into(),
            "--cd".into(),
            "{workdir}".into(),
            "-e".into(),
        ];
        let cmd = vec!["sha256sum".into(), "{path}".into(), "{workdir}".into()];
        assert_eq!(
            hash_argv(Some(&prefix), Some("/w"), &cmd, "/r/x"),
            ["wsl.exe", "--cd", "/w", "-e", "sha256sum", "/r/x", "/w"]
        );
        assert_eq!(hash_argv(None, None, &cmd[..2], "/p"), ["sha256sum", "/p"]);
    }
}
