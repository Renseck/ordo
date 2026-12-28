//! A command's context: the definitions tree and its project config (spec 6.1, 6.7, 14.2), and
//! the project's state dir (spec 4.1-4.3).

use crate::human::Sink;
use crate::out::note;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ordo_config::defs::{Definitions, Entry, EntryKind, Tree};
use ordo_exec::env::{child_env, resolve_program};
use ordo_exec::git::{Git, Global, native};
use ordo_model::ProjectConfig;
use ordo_store::ProjectStore;
pub use ordo_store::root::same_folder;
use ordo_store::statedir::{self, Facts, Mode, Resolved};

use crate::exit::{Exit, Fail};

/// Where the project config came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The working tree (no `policy.definitions.ref`).
    Worktree,
    /// A git ref of the definitions tree.
    Ref {
        /// The ref.
        name: String,
        /// The commit it named when read.
        commit: String,
        /// Blob ids of the files read, by path.
        blobs: BTreeMap<String, String>,
    },
}

/// The definitions tree and the project config as loaded and checked.
pub struct Project {
    /// The definitions tree (the directory holding `.ordo/`), absolute (D182).
    pub root: PathBuf,
    /// The config.
    pub config: ProjectConfig,
    /// Where it came from.
    pub source: Source,
    /// The pipelines and the scripts they name, read from the same source (D32).
    pub defs: Definitions,
}

/// A process environment lookup.
pub fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Native git on the console, hardened (spec 9.6), for `workdir`.
pub fn console_git(workdir: &Path) -> Result<Git, Fail> {
    let path = var("PATH");
    let ext = var("PATHEXT");
    let program = resolve_program("git", path.as_deref(), ext.as_deref())
        .ok_or_else(|| Fail::new(Exit::State, "git is not on PATH"))?;
    let own = std::env::temp_dir().join("ordo-git");
    let lookup = |k: &str| var(k);
    let place = native(&program, child_env(None, &lookup), &own)
        .map_err(|e| Fail::new(Exit::Internal, format!("{}: {e}", own.display())))?;
    Ok(Git {
        place,
        workdir: workdir.to_string_lossy().into_owned(),
        global: Global::Excluded,
    })
}

const CONFIG: &str = ".ordo/project.toml";

fn parse(text: &str) -> Result<ProjectConfig, Fail> {
    let config = ordo_config::project_from_toml(text)
        .map_err(|e| Fail::new(Exit::Invalid, format!("{CONFIG}: {e}")))?;
    let errors = ordo_config::check::check_project(&config);
    if !errors.is_empty() {
        return Err(Fail::new(
            Exit::Invalid,
            format!("{CONFIG}: {}", errors.join("; ")),
        ));
    }
    Ok(config)
}

/// Finds and loads the project: `--project <dir>` or the first `.ordo/project.toml` at or above
/// the current directory. With `policy.definitions.ref` set, the config is read again as a blob
/// from that ref and that copy is the one used (spec 14.2).
pub fn load_project(flag: Option<&Path>) -> Result<Project, Fail> {
    let start = match flag {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()
            .map_err(|e| Fail::new(Exit::State, format!("current directory: {e}")))?,
    };
    let root = match flag {
        Some(p) if p.join(CONFIG).is_file() => p.to_path_buf(),
        Some(p) => {
            return Err(Fail::new(
                Exit::State,
                format!("no {CONFIG} in {}", p.display()),
            ));
        }
        None => ordo_config::discover(&start).ok_or_else(|| {
            Fail::new(
                Exit::State,
                format!("no {CONFIG} at or above {}", start.display()),
            )
        })?,
    };
    let root = ordo_store::root::absolute(&root)
        .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", root.display())))?;
    let path = root.join(CONFIG);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", path.display())))?;
    let worktree = parse(&text)?;
    let Some(name) = worktree.policy.definitions.git_ref.clone() else {
        let defs = definitions(&worktree, &WorktreeTree { root: root.clone() })?;
        return Ok(Project {
            root,
            config: worktree,
            source: Source::Worktree,
            defs,
        });
    };
    let git = console_git(&root)?;
    let refused = |e: ordo_exec::git::GitError| {
        Fail::new(Exit::Policy, format!("policy.definitions.ref {name}: {e}"))
    };
    let commit = git
        .rev_parse(&format!("{name}^{{commit}}"))
        .map_err(refused)?;
    let blob_id = git
        .rev_parse(&format!("{commit}:{CONFIG}"))
        .map_err(refused)?;
    let bytes = git.blob(&commit, CONFIG).map_err(refused)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Fail::new(Exit::Invalid, format!("{CONFIG} at {name}: not UTF-8")))?;
    let config = parse(&text)?;
    let tree = GitTree {
        git,
        commit: commit.clone(),
    };
    let defs = definitions(&config, &tree)?;
    let mut blobs = BTreeMap::from([(CONFIG.to_owned(), blob_id)]);
    blobs.extend(defs.blobs.clone());
    Ok(Project {
        root,
        config,
        source: Source::Ref {
            name,
            commit,
            blobs,
        },
        defs,
    })
}

/// The definitions tree the project was read from: the commit at the ref, or the working tree.
pub fn definitions_tree(project: &Project) -> Result<Box<dyn Tree>, Fail> {
    match &project.source {
        Source::Worktree => Ok(Box::new(WorktreeTree {
            root: project.root.clone(),
        })),
        Source::Ref { commit, .. } => Ok(Box::new(GitTree {
            git: console_git(&project.root)?,
            commit: commit.clone(),
        })),
    }
}

fn definitions(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Fail> {
    use ordo_config::pipeline::PipelineError;
    let defs = ordo_config::defs::load(config, tree)
        .map_err(|errors| Fail::new(Exit::Invalid, errors.join("; ")))?;
    match ordo_config::pipeline::check_definitions(config, &defs) {
        Ok(()) => Ok(defs),
        Err(PipelineError::Invalid(e)) => Err(Fail::new(Exit::Invalid, e.join("; "))),
        Err(PipelineError::Forbidden(h)) => {
            Err(Fail::new(Exit::Policy, format!("forbid: {}", h.join("; "))))
        }
    }
}

/// The definitions in the working tree (no ref). Symlinks are neither listed nor read.
pub struct WorktreeTree {
    /// The definitions tree.
    pub root: PathBuf,
}

impl WorktreeTree {
    fn walk(&self, rel: &str, out: &mut Vec<Entry>) -> Result<(), String> {
        let dir = self.root.join(rel);
        let Ok(read) = std::fs::read_dir(&dir) else {
            return Ok(());
        };
        for item in read {
            let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let meta = std::fs::symlink_metadata(item.path())
                .map_err(|e| format!("{}: {e}", item.path().display()))?;
            let path = format!("{rel}{name}");
            if meta.is_file() {
                out.push(Entry {
                    path,
                    kind: EntryKind::File,
                });
            } else if meta.is_dir() {
                out.push(Entry {
                    path: path.clone(),
                    kind: EntryKind::Dir,
                });
                self.walk(&format!("{path}/"), out)?;
            }
        }
        Ok(())
    }
}

impl Tree for WorktreeTree {
    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
        let mut out = Vec::new();
        self.walk(prefix, &mut out)?;
        Ok(out)
    }

    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
        let mut at = self.root.clone();
        for part in path.split('/') {
            at.push(part);
            let meta = std::fs::symlink_metadata(&at).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{} is a symlink; ordo does not follow it",
                    at.display()
                ));
            }
        }
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_file()) {
            return Err("not a regular file".into());
        }
        let bytes = std::fs::read(&at).map_err(|e| e.to_string())?;
        Ok((bytes, None))
    }

    fn case_insensitive(&self) -> bool {
        cfg!(windows)
    }
}

/// The definitions as blobs of one commit (D32): paths from `ls-tree --full-tree`, matched
/// case-sensitively; only regular blobs (mode 100644 or 100755) are files.
pub struct GitTree {
    /// Hardened git at the definitions tree.
    pub git: Git,
    /// The commit the ref resolved to.
    pub commit: String,
}

fn regular(mode: &str) -> bool {
    mode == "100644" || mode == "100755"
}

impl Tree for GitTree {
    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
        let path = (!prefix.is_empty()).then_some(prefix);
        let entries = self
            .git
            .ls_tree_full(&self.commit, path, true)
            .map_err(|e| e.to_string())?;
        let found = entries
            .into_iter()
            .filter(|e| e.path.starts_with(prefix))
            .filter_map(|e| {
                let kind = match e.kind.as_str() {
                    "tree" => EntryKind::Dir,
                    "blob" if regular(&e.mode) => EntryKind::File,
                    _ => return None,
                };
                Some(Entry { path: e.path, kind })
            })
            .collect();
        Ok(found)
    }

    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
        let entries = self
            .git
            .ls_tree_full(&self.commit, Some(path), false)
            .map_err(|e| e.to_string())?;
        let Some(entry) = entries.into_iter().find(|e| e.path == path) else {
            return Err(format!("not in commit {}", self.commit));
        };
        if entry.kind != "blob" || !regular(&entry.mode) {
            return Err(format!(
                "not a regular file in commit {} (mode {})",
                self.commit, entry.mode
            ));
        }
        let bytes = self.git.blob_by_id(&entry.id).map_err(|e| e.to_string())?;
        Ok((bytes, Some(entry.id)))
    }

    fn case_insensitive(&self) -> bool {
        false
    }
}

/// The resolution facts of this process (spec 4.1).
pub fn facts() -> Result<Facts, Fail> {
    let lookup = |k: &str| var(k);
    let user_config_path = statedir::user_config_path(&lookup);
    let mut user_state_dir = None;
    if let Some(path) = &user_config_path
        && path.is_file()
    {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", path.display())))?;
        let config = ordo_config::user_config_from_toml(&text)
            .map_err(|e| Fail::new(Exit::Invalid, format!("{}: {e}", path.display())))?;
        user_state_dir = config.state_dir;
    }
    let osrelease = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok();
    Ok(Facts {
        override_dir: var("ORDO_STATE_DIR").map(PathBuf::from),
        user_config_path,
        user_state_dir,
        os_default: statedir::os_default(&lookup),
        in_wsl: statedir::in_wsl(&lookup, osrelease.as_deref()),
        claude_dir: crate::claude::config_dir(&lookup),
    })
}

/// The project's state: its store, the resolution and the facts behind it.
pub struct State {
    /// The project's store.
    pub store: ProjectStore,
    /// How the root was resolved.
    pub resolved: Resolved,
    /// The facts.
    pub facts: Facts,
}

/// Resolves the state dir (announcing an override on stderr) and runs the collision check. A
/// writing command also probes the mode and refuses in read-only mode (exit 13).
pub fn state(project: &Project, write: bool, human: &mut dyn Sink) -> Result<State, Fail> {
    let facts = facts()?;
    let resolved = statedir::resolve(&facts).map_err(|e| Fail::new(Exit::State, e.to_string()))?;
    if let Some(dir) = &facts.override_dir {
        note!(
            human,
            "ordo: state dir overridden by ORDO_STATE_DIR={}",
            dir.display()
        );
    }
    let store = ProjectStore::new(resolved.project_dir(&project.config.id));
    let state = State {
        store,
        resolved,
        facts,
    };
    if write {
        writable(project, &state)?;
    }
    Ok(state)
}

/// Whether a command that writes may use `state` for `project`: probed, and checked for a
/// collision (exit 13).
pub(crate) fn writable(project: &Project, state: &State) -> Result<(), Fail> {
    let dir = state.store.dir();
    let random = ordo_store::files::random_hex(4)
        .map_err(|e| Fail::new(Exit::Internal, format!("random: {e}")))?;
    let mode = statedir::probe_mode(dir, &random)
        .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", dir.display())))?;
    if mode == Mode::ReadOnly {
        return Err(Fail::new(
            Exit::State,
            format!("the state dir {} is read-only", dir.display()),
        ));
    }
    check_root(project, &state.store)
}

/// The collision check (spec 4.3): the state dir belongs to this project's root, or to a clone
/// it declares.
pub fn check_root(project: &Project, store: &ProjectStore) -> Result<(), Fail> {
    let now = ordo_store::files::rfc3339(jiff::Timestamp::now());
    store
        .check_root(&project.config.id, &project.root, &clones(project), &now)
        .map_err(|e| Fail::new(Exit::State, e.to_string()))
}

/// What [`check_root`] would refuse with; it records nothing.
pub fn root_error(project: &Project, store: &ProjectStore) -> Option<String> {
    let seen = store.would_accept(&project.config.id, &project.root, &clones(project));
    seen.err().map(|e| e.to_string())
}

fn clones(project: &Project) -> Vec<String> {
    let clones = project.config.clones.iter();
    clones.map(|c| c.path.clone()).collect()
}
