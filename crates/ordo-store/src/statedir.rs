//! State-dir resolution and mode (spec sections 4.1 and 4.2, decision D5).
//!
//! The facts resolution depends on (environment, user config, OS default, WSL) are gathered once
//! into [`Facts`]; [`resolve`] is a pure function of them, so tests never touch the process
//! environment.

use std::io;
use std::path::{Path, PathBuf};

/// How the root was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// `ORDO_STATE_DIR` (tests and evals only; always announced).
    Override,
    /// `state_dir` in the user config.
    UserConfig,
    /// The OS default.
    Default,
}

impl How {
    /// A short description for `ordo doctor`.
    pub fn describe(self) -> &'static str {
        match self {
            How::Override => "ORDO_STATE_DIR",
            How::UserConfig => "user config state_dir",
            How::Default => "OS default",
        }
    }
}

/// The inputs of resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// `ORDO_STATE_DIR`, when set and not empty.
    pub override_dir: Option<PathBuf>,
    /// The user config file's path (shown in messages).
    pub user_config_path: Option<PathBuf>,
    /// `state_dir` from the user config, when the file exists and sets it.
    pub user_state_dir: Option<String>,
    /// The OS default root (`%LOCALAPPDATA%\ordo`, `$XDG_STATE_HOME/ordo`).
    pub os_default: Option<PathBuf>,
    /// Whether this process runs on Linux inside WSL.
    pub in_wsl: bool,
    /// The folder of Claude Code's settings, which only `doctor` reads (spec 14.4).
    pub claude_dir: Option<PathBuf>,
}

/// A resolved state-dir root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The root; projects live in `<root>/projects/<id>`.
    pub root: PathBuf,
    /// How it was chosen.
    pub how: How,
}

impl Resolved {
    /// The project's directory under the root.
    pub fn project_dir(&self, project_id: &str) -> PathBuf {
        self.root.join("projects").join(project_id)
    }
}

/// Why no state dir could be resolved (exit 13).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// Inside WSL with no `state_dir` configured.
    #[error(
        "ordo in WSL needs state_dir in {config}: the Windows state dir under /mnt/<drive>/..., or \"local\""
    )]
    WslNeedsStateDir {
        /// The user config path.
        config: String,
    },
    /// No OS default could be determined (no `LOCALAPPDATA`, no `HOME`).
    #[error("no state dir: set state_dir in {config}")]
    NoDefault {
        /// The user config path.
        config: String,
    },
}

/// Resolves the root: override > user config > OS default; in WSL without `state_dir`, refuses.
pub fn resolve(facts: &Facts) -> Result<Resolved, ResolveError> {
    let config = facts
        .user_config_path
        .as_ref()
        .map_or_else(|| "the user config".to_owned(), |p| p.display().to_string());
    if let Some(dir) = &facts.override_dir {
        return Ok(Resolved {
            root: dir.clone(),
            how: How::Override,
        });
    }
    match facts.user_state_dir.as_deref() {
        Some("local") => {}
        Some(path) => {
            return Ok(Resolved {
                root: PathBuf::from(path),
                how: How::UserConfig,
            });
        }
        None if facts.in_wsl => return Err(ResolveError::WslNeedsStateDir { config }),
        None => {}
    }
    let root = facts
        .os_default
        .clone()
        .ok_or(ResolveError::NoDefault { config })?;
    Ok(Resolved {
        root,
        how: How::Default,
    })
}

/// Whether a writing command may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The probe file was created and deleted.
    ReadWrite,
    /// The probe failed with a permission or read-only-filesystem error.
    ReadOnly,
}

/// Probes writability by creating and deleting `tmp/probe-<pid>-<random>` under `project_dir`
/// (create-new). Directories are created on the way. A permission or read-only-filesystem error
/// means [`Mode::ReadOnly`]; any other error is returned.
pub fn probe_mode(project_dir: &Path, random: &str) -> io::Result<Mode> {
    let tmp = project_dir.join("tmp");
    let probe = tmp.join(format!("probe-{}-{random}", std::process::id()));
    let attempt = std::fs::create_dir_all(&tmp).and_then(|()| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .map(drop)
    });
    match attempt {
        Ok(()) => {
            std::fs::remove_file(&probe)?;
            Ok(Mode::ReadWrite)
        }
        Err(e) if read_only_error(&e) => Ok(Mode::ReadOnly),
        Err(e) => Err(e),
    }
}

fn read_only_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    )
}

/// The user config file's path on this OS: `%APPDATA%\ordo\config.toml` on Windows,
/// `$XDG_CONFIG_HOME/ordo/config.toml` (default `~/.config/ordo/config.toml`) elsewhere.
pub fn user_config_path(var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(var("APPDATA")?)
    } else {
        match var("XDG_CONFIG_HOME") {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(var("HOME")?).join(".config"),
        }
    };
    Some(base.join("ordo").join("config.toml"))
}

/// The OS default root: `%LOCALAPPDATA%\ordo` on Windows, `$XDG_STATE_HOME/ordo` (default
/// `~/.local/state/ordo`) elsewhere.
pub fn os_default(var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(var("LOCALAPPDATA")?)
    } else {
        match var("XDG_STATE_HOME") {
            Some(x) => PathBuf::from(x),
            None => PathBuf::from(var("HOME")?).join(".local").join("state"),
        }
    };
    Some(base.join("ordo"))
}

/// Whether this process runs inside WSL (D14): Linux, and `WSL_DISTRO_NAME` is set or
/// `osrelease` (the text of `/proc/sys/kernel/osrelease`) contains `microsoft`, case-insensitive.
pub fn in_wsl(var: &dyn Fn(&str) -> Option<String>, osrelease: Option<&str>) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let named = var("WSL_DISTRO_NAME").is_some_and(|v| !v.is_empty());
    let kernel = osrelease.is_some_and(|r| r.to_ascii_lowercase().contains("microsoft"));
    named || kernel
}

/// Whether lock state in the resolved state dir can be observed (D15): not from inside WSL when
/// the state dir is not the local default, because locks do not cross 9P/drvfs. Unobservable lock
/// state reads as "operator client status unknown", and operator commands refuse.
pub fn locks_observable(facts: &Facts, resolved: &Resolved) -> bool {
    !(facts.in_wsl && resolved.how != How::Default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            override_dir: None,
            user_config_path: Some(PathBuf::from("cfg.toml")),
            user_state_dir: None,
            os_default: Some(PathBuf::from("default")),
            in_wsl: false,
            claude_dir: None,
        }
    }

    #[test]
    fn the_override_wins_then_the_user_config_then_the_default() {
        let mut f = facts();
        assert_eq!(resolve(&f).map(|r| r.how), Ok(How::Default));
        f.user_state_dir = Some("local".into());
        assert_eq!(resolve(&f).map(|r| r.root), Ok(PathBuf::from("default")));
        f.user_state_dir = Some("elsewhere".into());
        assert_eq!(
            resolve(&f).map(|r| (r.root, r.how)),
            Ok((PathBuf::from("elsewhere"), How::UserConfig))
        );
        f.override_dir = Some(PathBuf::from("o"));
        assert_eq!(resolve(&f).map(|r| r.how), Ok(How::Override));
    }

    #[test]
    fn wsl_without_state_dir_refuses_and_local_is_explicit() {
        let mut f = facts();
        f.in_wsl = true;
        assert!(matches!(
            resolve(&f),
            Err(ResolveError::WslNeedsStateDir { .. })
        ));
        f.user_state_dir = Some("local".into());
        assert_eq!(resolve(&f).map(|r| r.how), Ok(How::Default));
        f.user_state_dir = None;
        f.override_dir = Some(PathBuf::from("o"));
        assert_eq!(resolve(&f).map(|r| r.how), Ok(How::Override));
    }

    #[test]
    fn lock_state_is_unobservable_only_from_wsl_on_a_non_local_state_dir() {
        let mut f = facts();
        let at = |how| Resolved {
            root: PathBuf::from("r"),
            how,
        };
        assert!(locks_observable(&f, &at(How::UserConfig)));
        f.in_wsl = true;
        assert!(locks_observable(&f, &at(How::Default)));
        assert!(!locks_observable(&f, &at(How::UserConfig)));
        assert!(!locks_observable(&f, &at(How::Override)));
    }

    #[test]
    fn no_default_and_no_config_refuses() {
        let mut f = facts();
        f.os_default = None;
        assert!(matches!(resolve(&f), Err(ResolveError::NoDefault { .. })));
    }

    #[test]
    fn os_paths_follow_the_environment_given() {
        let env = |k: &str| match k {
            "APPDATA" | "XDG_CONFIG_HOME" => Some("C".to_owned()),
            "LOCALAPPDATA" | "XDG_STATE_HOME" => Some("S".to_owned()),
            _ => None,
        };
        assert_eq!(
            user_config_path(&env),
            Some(PathBuf::from("C").join("ordo").join("config.toml"))
        );
        assert_eq!(os_default(&env), Some(PathBuf::from("S").join("ordo")));
        let wsl = |k: &str| (k == "WSL_DISTRO_NAME").then(|| "D".to_owned());
        let none = |_: &str| None;
        let linux = cfg!(target_os = "linux");
        assert_eq!(in_wsl(&wsl, None), linux);
        assert_eq!(
            in_wsl(&none, Some("6.6.87.2-Microsoft-standard-WSL2")),
            linux
        );
        assert!(!in_wsl(&none, Some("6.8.0-generic")));
        assert!(!in_wsl(&none, None));
    }

    #[test]
    fn a_writable_dir_probes_read_write_and_leaves_no_probe_file() {
        let dir = std::env::temp_dir().join(format!("ordo-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(probe_mode(&dir, "x").ok(), Some(Mode::ReadWrite));
        let left = std::fs::read_dir(dir.join("tmp")).map(|d| d.count()).ok();
        assert_eq!(left, Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permission_and_read_only_filesystem_errors_mean_read_only() {
        let kinds = [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::ReadOnlyFilesystem,
            io::ErrorKind::NotFound,
        ];
        let ro: Vec<bool> = kinds
            .into_iter()
            .map(|k| read_only_error(&io::Error::from(k)))
            .collect();
        assert_eq!(ro, [true, true, false]);
    }

    /// Windows ignores the read-only attribute on directories, so the real probe of a read-only
    /// directory runs on Unix only.
    #[cfg(unix)]
    #[test]
    fn a_read_only_dir_probes_read_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ordo-ro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap_or_else(|e| panic!("{e}"));
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o555))
            .unwrap_or_else(|e| panic!("{e}"));
        let mode = probe_mode(&dir, "x");
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(mode.ok(), Some(Mode::ReadOnly));
    }
}
