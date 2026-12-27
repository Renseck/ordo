//! Execution trees (spec 9.6, 11.1; D30, D31, D61): the git working trees of the executors a
//! run involves, checked at approval and re-checked before every run step. A pipeline run with
//! a definitions ref also requires each tree's HEAD to equal the commit the ref resolved to.

use crate::human::Sink;
use crate::out::say;
use ordo_exec::dirty::{self, CopyPlace, Policy};
use ordo_exec::env::{child_env, os_minimum, resolve_program};
use ordo_exec::git::{Git, Global, Place, native};
use ordo_exec::visible::field;
use ordo_model::ProjectConfig;
use ordo_model::project::{Executor, TreePolicy};
use ordo_model::record::{PolicyOutcome, TreeKind, TreeRecord};
use ordo_store::ProjectStore;

use crate::ctx::var;
use crate::driver::internal;
use crate::exit::{Exit, Fail};

/// A tree to check at approval and again at the actual start.
struct Probe {
    git: Git,
    copy: CopyPlace,
}

fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
        return Ok(None);
    };
    let lookup = |k: &str| var(k);
    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
        .iter()
        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
        .collect();
    let probe = match &e.argv_prefix {
        None => {
            let path = var("PATH");
            let ext = var("PATHEXT");
            let program =
                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
                    Fail::new(
                        Exit::State,
                        format!("executors.{name}: git {git:?} does not resolve"),
                    )
                })?;
            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
                .map_err(internal("git"))?;
            Probe {
                git: Git {
                    place,
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Native(store.tmp()),
            }
        }
        Some(prefix) => {
            let prefix = prefix
                .iter()
                .map(|a| a.replace("{workdir}", workdir))
                .collect();
            Probe {
                git: Git {
                    place: Place::Namespace {
                        prefix,
                        git: git.clone(),
                        env: minimum,
                        user: Vec::new(),
                    },
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Namespace,
            }
        }
    };
    Ok(Some(probe))
}

/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
pub fn tree_kind(tree: &TreeRecord) -> &'static str {
    match &tree.error {
        // The error then has the names of the files.
        _ if tree.dirty == Some(true) => "dirty",
        Some(e) if e.contains("filter driver") => "filter",
        Some(_) => dirty::FAILED,
        None => "dirty",
    }
}

fn no_tree(name: &str) -> TreeRecord {
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::None,
        workdir: None,
        head: None,
        dirty: None,
        dirty_ignore: Vec::new(),
        filters_ran: Vec::new(),
        filters_undefined: Vec::new(),
        global_config: false,
        policy: None,
        error: None,
        gitlinks: Vec::new(),
    }
}

fn check_tree(
    name: &str,
    e: &Executor,
    probe: &Probe,
    config: &ProjectConfig,
    tree: &TreePolicy,
) -> TreeRecord {
    let policy = Policy {
        mode: tree.dirty,
        ignore: &tree.dirty_ignore,
        allowed_filters: &config.policy.git.allowed_filters,
    };
    let c = dirty::check(&probe.git, &policy, &probe.copy);
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::Git,
        workdir: e.workdir.clone(),
        head: c.head,
        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
        dirty_ignore: tree.dirty_ignore.clone(),
        filters_ran: c.filters_ran,
        filters_undefined: c.filters_undefined,
        global_config: c.global_config,
        policy: Some(c.outcome),
        error: c
            .error
            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
        gitlinks: c.gitlinks,
    }
}

/// One involved executor and how to check its tree.
struct Involved {
    name: String,
    executor: Executor,
    probe: Option<Probe>,
}

/// Prints the approval view's lines for checked trees: HEAD, policy, errors, ignored globs and
/// gitlinks (D61).
pub fn print_trees(trees: &[TreeRecord], human: &mut dyn Sink) {
    for t in trees {
        match t.tree {
            TreeKind::None => say!(human, "tree: none; only the step text is pinned"),
            TreeKind::Git => say!(
                human,
                "tree: {} HEAD {} policy {:?}{}{}",
                field(t.workdir.as_deref().unwrap_or("?")),
                t.head.as_deref().unwrap_or("?"),
                t.policy.unwrap_or(PolicyOutcome::Refuse),
                t.error
                    .as_deref()
                    .map(|e| format!("; {}", field(e)))
                    .unwrap_or_default(),
                if t.dirty_ignore.is_empty() {
                    String::new()
                } else {
                    format!("; ignoring {:?}", t.dirty_ignore)
                },
            ),
        }
    }
    for t in trees.iter().filter(|t| !t.gitlinks.is_empty()) {
        say!(
            human,
            "gitlinks of {} (submodules are not pinned, D61): {}",
            t.executor,
            field(&t.gitlinks.join(", "))
        );
    }
}

/// The trees of a run, as checked at approval.
pub struct Trees {
    involved: Vec<Involved>,
    records: Vec<TreeRecord>,
}

impl Trees {
    /// Checks the trees of `names` (each once, in the order given) under `tree`.
    pub fn check(
        names: &[String],
        config: &ProjectConfig,
        store: &ProjectStore,
        tree: &TreePolicy,
    ) -> Result<Trees, Fail> {
        let mut involved = Vec::new();
        let mut records = Vec::new();
        for name in names {
            if involved.iter().any(|i: &Involved| &i.name == name) {
                continue;
            }
            let executor = config.executors.get(name).cloned().ok_or_else(|| {
                Fail::new(Exit::Invalid, format!("executor {name} is not defined"))
            })?;
            let probe = probe_for(name, &executor, store)?;
            let record = match &probe {
                Some(p) => check_tree(name, &executor, p, config, tree),
                None => no_tree(name),
            };
            records.push(record);
            involved.push(Involved {
                name: name.clone(),
                executor,
                probe,
            });
        }
        Ok(Trees { involved, records })
    }

    /// The records as checked at approval.
    pub fn records(&self) -> Vec<TreeRecord> {
        self.records.clone()
    }

    /// D31: the first git tree whose HEAD differs from the definitions commit, as a message
    /// naming both ids.
    pub fn head_mismatch(&self, commit: &str) -> Option<String> {
        self.records
            .iter()
            .filter(|r| r.tree == TreeKind::Git)
            .find(|r| r.head.as_deref() != Some(commit))
            .map(|r| {
                format!(
                    "executor {}: HEAD {} is not the definitions commit {commit}",
                    r.executor,
                    r.head.as_deref().unwrap_or("(unreadable)")
                )
            })
    }

    /// Re-checks every tree (D30): changed when HEAD, dirty status or the check's error differs
    /// from approval, or, with a definitions commit, when a HEAD is not that commit (D31).
    /// Returns whether anything changed and the fresh records.
    pub fn recheck(
        &self,
        config: &ProjectConfig,
        tree: &TreePolicy,
        commit: Option<&str>,
    ) -> (bool, Vec<TreeRecord>) {
        self.recheck_since(&self.records, config, tree, commit)
    }

    /// Re-checks every tree like [`Trees::recheck`], against `since`, the records of an earlier
    /// check of this run (D123).
    pub fn recheck_since(
        &self,
        since: &[TreeRecord],
        config: &ProjectConfig,
        tree: &TreePolicy,
        commit: Option<&str>,
    ) -> (bool, Vec<TreeRecord>) {
        let mut changed = false;
        let mut now = Vec::new();
        for (i, before) in self.involved.iter().zip(since) {
            let Some(probe) = &i.probe else {
                now.push(before.clone());
                continue;
            };
            let fresh = check_tree(&i.name, &i.executor, probe, config, tree);
            changed |= fresh.head != before.head
                || fresh.dirty != before.dirty
                || fresh.error != before.error
                || commit.is_some_and(|c| fresh.head.as_deref() != Some(c));
            now.push(fresh);
        }
        (changed, now)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Fix {
        root: PathBuf,
        git: Git,
    }

    impl Fix {
        fn new(tag: &str) -> Fix {
            let root =
                std::env::temp_dir().join(format!("ordo-trees-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let work = root.join("work");
            std::fs::create_dir_all(&work).unwrap_or_else(|e| panic!("{e}"));
            let lookup = |k: &str| std::env::var(k).ok();
            let path = std::env::var("PATH").ok();
            let ext = std::env::var("PATHEXT").ok();
            let program = resolve_program("git", path.as_deref(), ext.as_deref())
                .unwrap_or_else(|| panic!("git not on PATH"));
            let place = native(&program, child_env(None, &lookup), &root.join("own"))
                .unwrap_or_else(|e| panic!("{e}"));
            let git = Git {
                place,
                workdir: work.to_string_lossy().into_owned(),
                global: Global::Excluded,
            };
            let f = Fix { root, git };
            f.run(&["init", "-q", "-b", "main"]);
            f.run(&["config", "maintenance.auto", "false"]);
            f.run(&["config", "gc.auto", "0"]);
            f.commit("a");
            f
        }

        fn run(&self, args: &[&str]) -> String {
            let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            all.extend_from_slice(args);
            let out = self
                .git
                .run(&all, None, None, &[])
                .unwrap_or_else(|e| panic!("{e}"));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        }

        fn commit(&self, text: &str) -> String {
            std::fs::write(self.root.join("work").join("a.txt"), text)
                .unwrap_or_else(|e| panic!("{e}"));
            self.run(&["add", "-A"]);
            self.run(&["commit", "-q", "-m", text]);
            self.run(&["rev-parse", "HEAD"])
        }

        fn config(&self) -> ProjectConfig {
            let work = self.root.join("work").to_string_lossy().replace('\\', "/");
            let text = format!(
                "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.sh]\nprogram = \"sh\"\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\nworkdir = '{work}'\ngit = \"git\"\n[executors.far]\nprogram = \"ssh\"\nhandoff = \"stdin\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"remote\"\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n"
            );
            ordo_config::project_from_toml(&text).unwrap_or_else(|e| panic!("{e}"))
        }
    }

    impl Drop for Fix {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn head_must_equal_the_definitions_commit_and_a_new_commit_is_a_change() {
        let f = Fix::new("head");
        let config = f.config();
        let store = ProjectStore::new(f.root.join("state"));
        let head = f.run(&["rev-parse", "HEAD"]);
        let names = ["sh".to_owned(), "far".to_owned(), "sh".to_owned()];
        let trees = Trees::check(&names, &config, &store, &config.policy.definitions)
            .unwrap_or_else(|e| panic!("{}", e.message));
        let records = trees.records();
        assert_eq!(records.len(), 2, "each executor once");
        assert_eq!(records[0].head.as_deref(), Some(head.as_str()));
        assert_eq!(records[1].tree, TreeKind::None);
        assert_eq!(trees.head_mismatch(&head), None);
        let other = "0".repeat(40);
        let message = trees.head_mismatch(&other).unwrap_or_default();
        assert!(
            message.contains(&head) && message.contains(&other),
            "{message}"
        );
        let policy = &config.policy.definitions;
        assert!(!trees.recheck(&config, policy, Some(&head)).0);
        assert!(trees.recheck(&config, policy, Some(&other)).0);
        f.commit("b");
        assert!(trees.recheck(&config, policy, None).0);
    }
}
