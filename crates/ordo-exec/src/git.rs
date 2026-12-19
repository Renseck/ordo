//! The hardened git module (spec section 9.6, hard rule 6): every git invocation of ordo is built
//! here. Fixed `-c` options switch off fsmonitor, hooks, protocols and the pager; the environment
//! is the OS minimum with every `GIT_*` variable removed; global config is excluded through
//! `GIT_CONFIG_GLOBAL` unless the dirty check needs an allowed global-only filter.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thiserror::Error;

/// A git invocation failed.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GitError {
    /// git did not start.
    #[error("git-spawn: {0}")]
    Spawn(String),
    /// git exited non-zero; the message is its stderr.
    #[error("git-failed: git {command} exited {rc:?}: {stderr}")]
    Failed {
        /// The plumbing command.
        command: String,
        /// The exit code.
        rc: Option<i32>,
        /// git's stderr, trimmed.
        stderr: String,
    },
}

/// Whether global git config applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Global {
    /// Excluded: `GIT_CONFIG_GLOBAL` names an empty file ordo owns (native) or `/dev/null`
    /// (executor namespace).
    Excluded,
    /// Included: `GIT_CONFIG_GLOBAL` is not set (an allowed global-only filter, spec 9.6).
    Included,
}

/// Where git runs.
#[derive(Debug, Clone)]
pub enum Place {
    /// On the console's OS.
    Native {
        /// The git program, resolved.
        git: PathBuf,
        /// The OS minimum (no `GIT_*` survives).
        env: Vec<(String, String)>,
        /// The empty file `GIT_CONFIG_GLOBAL` names while global config is excluded.
        empty_global: PathBuf,
        /// An empty directory for `core.hooksPath`.
        empty_hooks: PathBuf,
    },
    /// In an executor's namespace, through its `argv_prefix` (already substituted).
    Namespace {
        /// The executor's `argv_prefix`.
        prefix: Vec<String>,
        /// The git program in the namespace.
        git: String,
        /// The environment of the prefix's program on the console: the OS minimum (no `GIT_*`
        /// survives); `env -i` clears it again inside the namespace.
        env: Vec<(String, String)>,
        /// The namespace user's `HOME` and `XDG_CONFIG_HOME` (when set there), passed inside
        /// `env -i` so git finds the global config files where it would for that user. The
        /// dirty check resolves them once per check ([`crate::dirty::check`]).
        user: Vec<(String, String)>,
    },
}

/// One git repository at one working directory.
#[derive(Debug, Clone)]
pub struct Git {
    /// Where git runs.
    pub place: Place,
    /// The working directory, in the place's namespace.
    pub workdir: String,
    /// Whether global config applies.
    pub global: Global,
}

/// The output of a successful invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// stdout.
    pub stdout: Vec<u8>,
    /// The exit code.
    pub rc: i32,
}

impl Git {
    fn hooks(&self) -> String {
        match &self.place {
            Place::Native { empty_hooks, .. } => empty_hooks.to_string_lossy().into_owned(),
            Place::Namespace { .. } => "/dev/null".into(),
        }
    }

    /// The full argv, program first, for `args` (spec 9.6) with `index` as `GIT_INDEX_FILE`.
    pub fn argv(&self, args: &[&str], index: Option<&str>) -> Vec<String> {
        let mut argv = Vec::new();
        match &self.place {
            Place::Native { git, .. } => argv.push(git.to_string_lossy().into_owned()),
            Place::Namespace {
                prefix, git, user, ..
            } => {
                argv.extend(prefix.iter().cloned());
                argv.extend(["env".into(), "-i".into(), "PATH=/usr/bin:/bin".into()]);
                argv.extend(user.iter().map(|(k, v)| format!("{k}={v}")));
                if self.global == Global::Excluded {
                    argv.push("GIT_CONFIG_GLOBAL=/dev/null".into());
                }
                if let Some(index) = index {
                    argv.push(format!("GIT_INDEX_FILE={index}"));
                }
                argv.push(git.clone());
            }
        }
        for c in [
            "core.fsmonitor=false".to_owned(),
            format!("core.hooksPath={}", self.hooks()),
            "protocol.allow=never".to_owned(),
            "core.pager=cat".to_owned(),
            "status.submoduleSummary=false".to_owned(),
        ] {
            argv.push("-c".into());
            argv.push(c);
        }
        argv.push("--no-pager".into());
        argv.push("-C".into());
        argv.push(self.workdir.clone());
        argv.extend(args.iter().map(|a| (*a).to_owned()));
        argv
    }

    /// The command for `args`; the environment is cleared and rebuilt (spec 9.6).
    pub fn command(&self, args: &[&str], index: Option<&str>) -> Command {
        let argv = self.argv(args, index);
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear();
        let env = match &self.place {
            Place::Native { env, .. } | Place::Namespace { env, .. } => env,
        };
        command.envs(env.iter().filter(|(k, _)| !is_git_var(k)).cloned());
        if let Place::Native { empty_global, .. } = &self.place {
            if self.global == Global::Excluded {
                command.env("GIT_CONFIG_GLOBAL", empty_global);
            }
            if let Some(index) = index {
                command.env("GIT_INDEX_FILE", index);
            }
        }
        command
    }

    /// Runs `args` with `input` on stdin; rc 0 (or one of `ok_rcs`) is success.
    pub fn run(
        &self,
        args: &[&str],
        index: Option<&str>,
        input: Option<&[u8]>,
        ok_rcs: &[i32],
    ) -> Result<Output, GitError> {
        let mut command = self.command(args, index);
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| GitError::Spawn(e.to_string()))?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            let bytes = bytes.to_vec();
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&bytes);
            });
        }
        let out = child
            .wait_with_output()
            .map_err(|e| GitError::Spawn(e.to_string()))?;
        let rc = out.status.code();
        if rc.is_some_and(|c| c == 0 || ok_rcs.contains(&c)) {
            return Ok(Output {
                stdout: out.stdout,
                rc: rc.unwrap_or_default(),
            });
        }
        Err(GitError::Failed {
            command: args.first().map(|s| (*s).to_owned()).unwrap_or_default(),
            rc,
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }

    /// `rev-parse HEAD`.
    pub fn head(&self) -> Result<String, GitError> {
        let out = self.run(&["rev-parse", "--verify", "HEAD"], None, None, &[])?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// `rev-parse --verify --end-of-options <spec>`: an object id.
    pub fn rev_parse(&self, spec: &str) -> Result<String, GitError> {
        let out = self.run(
            &["rev-parse", "--verify", "--end-of-options", spec],
            None,
            None,
            &[],
        )?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// `cat-file blob <rev>:<path>`.
    pub fn blob(&self, rev: &str, path: &str) -> Result<Vec<u8>, GitError> {
        let spec = format!("{rev}:{path}");
        Ok(self
            .run(&["cat-file", "blob", &spec], None, None, &[])?
            .stdout)
    }

    /// `ls-tree -r -z <rev> <path>`: (mode, type, object id, path) per entry.
    pub fn ls_tree(&self, rev: &str, path: &str) -> Result<Vec<TreeEntry>, GitError> {
        let out = self.run(&["ls-tree", "-r", "-z", rev, "--", path], None, None, &[])?;
        Ok(parse_tree(&out.stdout))
    }

    /// `ls-tree --full-tree -z [-r -t] <rev> [-- <path>]`: paths relative to the repository's
    /// top level whatever the working directory; with `recursive`, tree entries are listed
    /// too (`-t`), so directories can be matched (D32).
    pub fn ls_tree_full(
        &self,
        rev: &str,
        path: Option<&str>,
        recursive: bool,
    ) -> Result<Vec<TreeEntry>, GitError> {
        let mut args = vec!["ls-tree", "--full-tree", "-z"];
        if recursive {
            args.extend(["-r", "-t"]);
        }
        args.extend(["--end-of-options", rev]);
        if let Some(p) = path {
            args.extend(["--", p]);
        }
        let out = self.run(&args, None, None, &[])?;
        Ok(parse_tree(&out.stdout))
    }

    /// `cat-file blob <id>`: the bytes of the blob with this object id.
    pub fn blob_by_id(&self, id: &str) -> Result<Vec<u8>, GitError> {
        Ok(self
            .run(
                &["cat-file", "blob", "--end-of-options", id],
                None,
                None,
                &[],
            )?
            .stdout)
    }
}

fn parse_tree(stdout: &[u8]) -> Vec<TreeEntry> {
    let mut entries = Vec::new();
    for item in split_z(stdout) {
        let text = String::from_utf8_lossy(item);
        let Some((meta, path)) = text.split_once('\t') else {
            continue;
        };
        let mut parts = meta.split(' ');
        let (Some(mode), Some(kind), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        entries.push(TreeEntry {
            mode: mode.to_owned(),
            kind: kind.to_owned(),
            id: id.to_owned(),
            path: path.to_owned(),
        });
    }
    entries
}

/// One `ls-tree` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// The file mode.
    pub mode: String,
    /// `blob`, `tree` or `commit`.
    pub kind: String,
    /// The object id.
    pub id: String,
    /// The path.
    pub path: String,
}

/// Whether `name` is a git environment variable (removed from every git child).
pub fn is_git_var(name: &str) -> bool {
    name.to_ascii_uppercase().starts_with("GIT_")
}

/// Splits NUL-terminated output.
pub fn split_z(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|b| *b == 0).filter(|s| !s.is_empty())
}

/// The native place for `git` with the env built from the OS minimum, and the two empty
/// resources ordo owns under `dir` (created when missing; the file is truncated to empty).
pub fn native(git: &Path, env: Vec<(String, String)>, dir: &Path) -> std::io::Result<Place> {
    let empty_hooks = dir.join("empty-hooks");
    std::fs::create_dir_all(&empty_hooks)?;
    let empty_global = dir.join("empty-gitconfig");
    std::fs::write(&empty_global, b"")?;
    Ok(Place::Native {
        git: git.to_path_buf(),
        env: env.into_iter().filter(|(k, _)| !is_git_var(k)).collect(),
        empty_global,
        empty_hooks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ns() -> Git {
        Git {
            place: Place::Namespace {
                prefix: vec!["wsl.exe".into(), "-e".into()],
                git: "git".into(),
                env: Vec::new(),
                user: Vec::new(),
            },
            workdir: "/w".into(),
            global: Global::Excluded,
        }
    }

    #[test]
    fn the_namespace_argv_clears_the_environment_and_pins_the_options() {
        let argv = ns().argv(&["rev-parse", "HEAD"], Some("/tmp/i"));
        let expected = [
            "wsl.exe",
            "-e",
            "env",
            "-i",
            "PATH=/usr/bin:/bin",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "GIT_INDEX_FILE=/tmp/i",
            "git",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.allow=never",
            "-c",
            "core.pager=cat",
            "-c",
            "status.submoduleSummary=false",
            "--no-pager",
            "-C",
            "/w",
            "rev-parse",
            "HEAD",
        ];
        assert_eq!(argv, expected);
        let mut with_user = ns();
        if let Place::Namespace { user, .. } = &mut with_user.place {
            user.push(("HOME".into(), "/home/u".into()));
        }
        let argv = with_user.argv(&["x"], None);
        assert_eq!(
            argv[4..7],
            [
                "PATH=/usr/bin:/bin",
                "HOME=/home/u",
                "GIT_CONFIG_GLOBAL=/dev/null"
            ]
        );
        let mut included = ns();
        included.global = Global::Included;
        assert!(
            !included
                .argv(&["x"], None)
                .iter()
                .any(|a| a.starts_with("GIT_"))
        );
    }

    #[test]
    fn native_git_gets_no_inherited_git_variable() {
        let dir = std::env::temp_dir().join(format!("ordo-git-env-{}", std::process::id()));
        let env = vec![
            ("PATH".to_owned(), "p".to_owned()),
            ("GIT_DIR".to_owned(), "/evil".to_owned()),
            ("git_trace".to_owned(), "1".to_owned()),
        ];
        let place = native(Path::new("git"), env, &dir).unwrap_or_else(|e| panic!("{e}"));
        let git = Git {
            place,
            workdir: ".".into(),
            global: Global::Excluded,
        };
        let command = git.command(&["rev-parse"], None);
        let mut envs: Vec<String> = command
            .get_envs()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        envs.sort();
        assert_eq!(envs, ["GIT_CONFIG_GLOBAL", "PATH"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
