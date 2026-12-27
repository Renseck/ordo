//! Tests of the dirty check against real repositories made with the hardened module. Global
//! config is never the user's: excluded, or a file in the test's own home.

use std::path::{Path, PathBuf};

use ordo_model::project::DirtyMode;
use ordo_model::record::PolicyOutcome;

use super::{CopyPlace, FAILED, FILTER, Policy, check, has_link_extension};
use crate::env::{child_env, resolve_program};
use crate::git::{Git, Global, native, split_z};

struct Repo {
    root: PathBuf,
    git: Git,
}

impl Repo {
    fn new(tag: &str) -> Repo {
        Repo::with_home(tag, None)
    }

    fn with_home(tag: &str, home: Option<&Path>) -> Repo {
        let root = std::env::temp_dir().join(format!("ordo-dirty-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap_or_else(|e| panic!("{e}"));
        let lookup = |k: &str| std::env::var(k).ok();
        let mut env = child_env(None, &lookup);
        if let Some(home) = home {
            env.retain(|(k, _)| !k.eq_ignore_ascii_case("USERPROFILE") && k != "HOME");
            let home = home.to_string_lossy().into_owned();
            env.push(("HOME".into(), home.clone()));
            env.push(("USERPROFILE".into(), home));
        }
        let path = std::env::var("PATH").ok();
        let ext = std::env::var("PATHEXT").ok();
        let program = resolve_program("git", path.as_deref(), ext.as_deref())
            .unwrap_or_else(|| panic!("git not on PATH"));
        let place = native(&program, env, &root.join("own")).unwrap_or_else(|e| panic!("{e}"));
        let git = Git {
            place,
            workdir: work.to_string_lossy().into_owned(),
            global: Global::Excluded,
        };
        let repo = Repo { root, git };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "maintenance.auto", "false"]);
        repo.git(&["config", "gc.auto", "0"]);
        repo
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    fn tmp(&self) -> CopyPlace {
        CopyPlace::Native(self.root.join("tmp"))
    }

    /// Setup commands write the test repo, never the user's config.
    fn git(&self, args: &[&str]) -> Vec<u8> {
        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        all.extend_from_slice(args);
        self.git
            .run(&all, None, None, &[])
            .unwrap_or_else(|e| panic!("{e}"))
            .stdout
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        std::fs::write(self.work().join(path), bytes).unwrap_or_else(|e| panic!("{e}"));
    }

    fn commit_all(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "c"]);
    }

    fn index_state(&self) -> (String, std::time::SystemTime) {
        let p = self.work().join(".git").join("index");
        let bytes = std::fs::read(&p).unwrap_or_else(|e| panic!("{e}"));
        let mtime = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .unwrap_or_else(|e| panic!("{e}"));
        (crate::process::sha256_hex(&bytes), mtime)
    }

    fn porcelain(&self) -> Vec<String> {
        let out = self.git(&["status", "--porcelain", "-z", "--untracked-files=all"]);
        let mut paths: Vec<String> = split_z(&out)
            .map(|e| String::from_utf8_lossy(&e[3..]).into_owned())
            .collect();
        paths.sort();
        paths
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn policy<'a>(mode: DirtyMode, ignore: &'a [String], allowed: &'a [String]) -> Policy<'a> {
    Policy {
        mode,
        ignore,
        allowed_filters: allowed,
    }
}

fn leftovers(repo: &Repo) -> usize {
    std::fs::read_dir(repo.root.join("tmp")).map_or(0, |d| d.count())
}

fn touch_later(path: &Path) {
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("{e}"));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    file.set_modified(later).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_touched_clean_tree_is_clean_and_the_index_is_not_written() {
    let repo = Repo::new("touched");
    repo.write("a.txt", b"x\n");
    repo.write(".gitignore", b"*.log\n");
    repo.commit_all();
    touch_later(&repo.work().join("a.txt"));
    repo.write("ignored.log", b"y");
    let before = repo.index_state();
    let c = check(&repo.git, &policy(DirtyMode::Refuse, &[], &[]), &repo.tmp());
    assert_eq!(c.error, None);
    assert_eq!((c.dirty.len(), c.outcome), (0, PolicyOutcome::Pass));
    assert!(c.head.is_some_and(|h| h.len() == 40));
    assert_eq!(repo.index_state(), before);
    assert_eq!(leftovers(&repo), 0);
    assert!(repo.porcelain().is_empty());
}

#[test]
fn modified_and_untracked_files_agree_with_status_and_follow_the_policy() {
    let repo = Repo::new("modified");
    repo.write("a.txt", b"x\n");
    repo.write("b.txt", b"b\n");
    repo.commit_all();
    repo.write("a.txt", b"changed\n");
    repo.write("new.txt", b"n\n");
    let none: [String; 0] = [];
    let c = check(
        &repo.git,
        &policy(DirtyMode::Flag, &none, &none),
        &repo.tmp(),
    );
    assert_eq!(c.error, None);
    assert_eq!(c.dirty, ["a.txt", "new.txt"]);
    assert_eq!(c.outcome, PolicyOutcome::Flag);
    assert_eq!(c.dirty, repo.porcelain());
    let refuse = check(
        &repo.git,
        &policy(DirtyMode::Refuse, &none, &none),
        &repo.tmp(),
    );
    assert_eq!(
        (refuse.outcome, refuse.reason),
        (PolicyOutcome::Refuse, None)
    );
    let allow = check(
        &repo.git,
        &policy(DirtyMode::Allow, &none, &none),
        &repo.tmp(),
    );
    assert_eq!(allow.outcome, PolicyOutcome::Pass);
    let ignore = ["NEW.*".to_owned(), "a.txt".to_owned()];
    let ignored = check(
        &repo.git,
        &policy(DirtyMode::Refuse, &ignore, &none),
        &repo.tmp(),
    );
    if cfg!(windows) {
        assert_eq!(
            (ignored.dirty.len(), ignored.outcome),
            (0, PolicyOutcome::Pass)
        );
    } else {
        assert_eq!(ignored.dirty, ["new.txt"]);
    }
    assert_eq!(leftovers(&repo), 0);
}

#[test]
fn line_endings_follow_autocrlf_from_repo_config() {
    for autocrlf in ["true", "false"] {
        let repo = Repo::new(&format!("crlf-{autocrlf}"));
        repo.git(&["config", "core.autocrlf", autocrlf]);
        repo.write("a.txt", b"one\r\ntwo\r\n");
        repo.write("b.txt", b"one\ntwo\n");
        repo.commit_all();
        touch_later(&repo.work().join("a.txt"));
        touch_later(&repo.work().join("b.txt"));
        let c = check(&repo.git, &policy(DirtyMode::Refuse, &[], &[]), &repo.tmp());
        assert_eq!(c.error, None, "autocrlf={autocrlf}");
        assert_eq!(c.dirty, repo.porcelain(), "autocrlf={autocrlf}");
        assert!(c.dirty.is_empty(), "autocrlf={autocrlf}: {:?}", c.dirty);
    }
}

#[test]
fn a_repo_filter_is_refused_unless_allowed_and_then_runs() {
    let repo = Repo::new("filter");
    repo.git(&["config", "filter.up.clean", "cat"]);
    repo.git(&["config", "filter.up.smudge", "cat"]);
    repo.write(".gitattributes", b"*.txt filter=up\n");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    let none: [String; 0] = [];
    let refused = check(
        &repo.git,
        &policy(DirtyMode::Allow, &none, &none),
        &repo.tmp(),
    );
    assert_eq!(
        (refused.outcome, refused.reason),
        (PolicyOutcome::Refuse, Some(FILTER))
    );
    assert!(refused.error.is_some_and(|e| e.contains("\"up\"")));
    let allowed = ["up".to_owned()];
    let ran = check(
        &repo.git,
        &policy(DirtyMode::Refuse, &none, &allowed),
        &repo.tmp(),
    );
    assert_eq!(ran.error, None);
    assert_eq!(
        (ran.filters_ran, ran.global_config),
        (vec!["up".to_owned()], false)
    );
    assert_eq!(ran.outcome, PolicyOutcome::Pass);
}

#[test]
fn a_global_only_filter_is_refused_unless_allowed_and_then_runs_with_global_config() {
    let home = std::env::temp_dir().join(format!("ordo-dirty-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        home.join(".gitconfig"),
        b"[filter \"glob.al\"]\n\tclean = cat\n\tsmudge = cat\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let repo = Repo::with_home("global", Some(&home));
    repo.write(".gitattributes", b"*.dat filter=glob.al\n");
    repo.write("a.dat", b"x\n");
    repo.commit_all();
    let none: [String; 0] = [];
    let refused = check(
        &repo.git,
        &policy(DirtyMode::Allow, &none, &none),
        &repo.tmp(),
    );
    assert_eq!(refused.reason, Some(FILTER));
    assert!(refused.error.is_some_and(|e| e.contains("global")));
    let allowed = ["glob.al".to_owned()];
    let ran = check(
        &repo.git,
        &policy(DirtyMode::Refuse, &none, &allowed),
        &repo.tmp(),
    );
    assert_eq!(ran.error, None);
    assert_eq!(
        (ran.filters_ran, ran.global_config, ran.outcome),
        (vec!["glob.al".to_owned()], true, PolicyOutcome::Pass)
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_split_index_is_refused_by_config_and_by_its_link_extension() {
    let repo = Repo::new("split");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    repo.git(&["config", "core.splitIndex", "true"]);
    let by_config = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
    assert_eq!(
        (by_config.outcome, by_config.reason),
        (PolicyOutcome::Refuse, Some(FAILED))
    );
    repo.git(&["config", "--unset", "core.splitIndex"]);
    repo.git(&["update-index", "--split-index"]);
    let index = std::fs::read(repo.work().join(".git").join("index")).unwrap_or_default();
    assert_eq!(has_link_extension(&index, 20), Ok(true));
    let by_index = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
    assert_eq!(by_index.reason, Some(FAILED));
    assert!(by_index.error.is_some_and(|e| e.contains("link")));
    assert_eq!(leftovers(&repo), 0);
}

#[test]
fn index_versions_parse_without_a_link_extension() {
    let repo = Repo::new("versions");
    repo.write("a.txt", b"x\n");
    repo.write("a-much-longer-name-that-shares-a-prefix.txt", b"y\n");
    repo.commit_all();
    for version in ["2", "3", "4"] {
        repo.git(&["update-index", "--index-version", version]);
        let index = std::fs::read(repo.work().join(".git").join("index")).unwrap_or_default();
        assert_eq!(
            has_link_extension(&index, 20),
            Ok(false),
            "version {version}"
        );
    }
    assert!(has_link_extension(b"DIRC", 20).is_err());
}

#[test]
fn a_check_that_fails_never_reads_as_clean() {
    let repo = Repo::new("fails");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    std::fs::write(repo.work().join(".git").join("index"), b"DIRC garbage").unwrap_or_default();
    let corrupt = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
    assert_eq!(
        (corrupt.outcome, corrupt.reason),
        (PolicyOutcome::Refuse, Some(FAILED))
    );
    assert!(corrupt.error.is_some());
    let mut elsewhere = repo.git.clone();
    elsewhere.workdir = repo.root.join("own").to_string_lossy().into_owned();
    let not_a_repo = check(&elsewhere, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
    assert_eq!((not_a_repo.head, not_a_repo.reason), (None, Some(FAILED)));
    assert_eq!(leftovers(&repo), 0);
}

/// The executor-namespace path with an empty `argv_prefix`: `env -i`, `mktemp`, `cp` and `rm`
/// run as fixed argvs (Linux; CI).
#[cfg(unix)]
#[test]
fn the_namespace_check_copies_and_removes_its_index_through_fixed_argvs() {
    let repo = Repo::new("namespace");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    touch_later(&repo.work().join("a.txt"));
    let before = repo.index_state();
    let lookup = |k: &str| std::env::var(k).ok();
    let ns = Git {
        place: crate::git::Place::Namespace {
            prefix: Vec::new(),
            git: "git".into(),
            env: child_env(None, &lookup),
            user: Vec::new(),
        },
        workdir: repo.work().to_string_lossy().into_owned(),
        global: Global::Excluded,
    };
    let clean = check(
        &ns,
        &policy(DirtyMode::Refuse, &[], &[]),
        &CopyPlace::Namespace,
    );
    assert_eq!((clean.error, clean.outcome), (None, PolicyOutcome::Pass));
    assert_eq!(repo.index_state(), before);
    repo.write("b.txt", b"n\n");
    let dirty = check(
        &ns,
        &policy(DirtyMode::Refuse, &[], &[]),
        &CopyPlace::Namespace,
    );
    assert_eq!(dirty.dirty, ["b.txt"]);
}

#[test]
fn a_filter_defined_nowhere_is_recorded_as_undefined() {
    let repo = Repo::new("undefined");
    repo.write(".gitattributes", b"*.dat filter=nowhere\n");
    repo.write("a.dat", b"x\n");
    repo.commit_all();
    let c = check(&repo.git, &policy(DirtyMode::Refuse, &[], &[]), &repo.tmp());
    assert_eq!(c.error, None);
    assert_eq!(
        (c.filters_ran, c.filters_undefined, c.outcome),
        (
            Vec::<String>::new(),
            vec!["nowhere".to_owned()],
            PolicyOutcome::Pass
        )
    );
}

/// A home with a global-only filter `glob.al`, and a repo whose `.gitattributes` uses it.
fn global_filter_repo(tag: &str) -> (Repo, PathBuf) {
    let home = std::env::temp_dir().join(format!("ordo-dirty-nshome-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(
        home.join(".gitconfig"),
        b"[filter \"glob.al\"]\n\tclean = cat\n\tsmudge = cat\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let repo = Repo::with_home(tag, Some(&home));
    repo.write(".gitattributes", b"*.dat filter=glob.al\n");
    repo.write("a.dat", b"x\n");
    repo.commit_all();
    (repo, home)
}

/// Runs the global-filter checks through a namespace `git` place: refused while not allowed,
/// run with global config once allowed. Before the namespace user's HOME was resolved, the
/// listing saw no global config and the driver was skipped as undefined.
fn namespace_sees_global_only_filters(ns: &Git, repo: &Repo) {
    let none: [String; 0] = [];
    let refused = check(
        ns,
        &policy(DirtyMode::Allow, &none, &none),
        &CopyPlace::Namespace,
    );
    assert_eq!(refused.reason, Some(FILTER), "{:?}", refused.error);
    let allowed = ["glob.al".to_owned()];
    let ran = check(
        ns,
        &policy(DirtyMode::Refuse, &none, &allowed),
        &CopyPlace::Namespace,
    );
    assert_eq!(ran.error, None);
    assert_eq!(
        (
            ran.filters_ran,
            ran.filters_undefined,
            ran.global_config,
            ran.outcome
        ),
        (
            vec!["glob.al".to_owned()],
            Vec::<String>::new(),
            true,
            PolicyOutcome::Pass
        )
    );
    let _ = repo;
}

/// An executor namespace for `repo` with an empty prefix; HOME comes from `printenv HOME`, run as
/// the namespace user would.
#[cfg(unix)]
fn namespace(repo: &Repo, home: &Path) -> Option<Git> {
    let lookup = |k: &str| std::env::var(k).ok();
    let mut env = child_env(None, &lookup);
    env.retain(|(k, _)| k != "HOME" && k != "XDG_CONFIG_HOME");
    env.push(("HOME".into(), home.to_string_lossy().into_owned()));
    Some(Git {
        place: crate::git::Place::Namespace {
            prefix: Vec::new(),
            git: "git".into(),
            env,
            user: Vec::new(),
        },
        workdir: repo.work().to_string_lossy().into_owned(),
        global: Global::Excluded,
    })
}

/// Windows: a stub namespace, Git for Windows' `sh` as the `argv_prefix`
/// (`sh -c 'PATH=/usr/bin:/bin:$PATH; exec "$@"' ns ...`, a PATH as a real namespace has), and
/// as the namespace git the `git` in the native git's `--exec-path` (no fixed install layout);
/// `env -i`, `printenv`, `mktemp`, `cp` and `rm` are MSYS2's.
#[cfg(windows)]
fn namespace(repo: &Repo, home: &Path) -> Option<Git> {
    let sh = crate::shells::for_test(crate::shells::Shell::Sh)?;
    let exec_path = String::from_utf8_lossy(&repo.git(&["--exec-path"]))
        .trim()
        .replace('\\', "/");
    let lookup = |k: &str| std::env::var(k).ok();
    let mut env = child_env(None, &lookup);
    env.retain(|(k, _)| !k.eq_ignore_ascii_case("HOME") && !k.eq_ignore_ascii_case("USERPROFILE"));
    env.push(("HOME".into(), home.to_string_lossy().into_owned()));
    Some(Git {
        place: crate::git::Place::Namespace {
            prefix: vec![
                sh.to_string_lossy().into_owned(),
                "-c".into(),
                "PATH=/usr/bin:/bin:$PATH; exec \"$@\"".into(),
                "ns".into(),
            ],
            git: format!("{exec_path}/git"),
            env,
            user: Vec::new(),
        },
        workdir: repo.work().to_string_lossy().replace('\\', "/"),
        global: Global::Excluded,
    })
}

#[cfg(unix)]
#[test]
fn a_namespace_check_finds_the_user_s_global_only_filter() {
    let (repo, home) = global_filter_repo("nsglobal");
    if let Some(ns) = namespace(&repo, &home) {
        namespace_sees_global_only_filters(&ns, &repo);
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(windows)]
#[test]
fn a_stub_namespace_check_finds_the_user_s_global_only_filter() {
    let (repo, home) = global_filter_repo("stubns");
    if let Some(ns) = namespace(&repo, &home) {
        namespace_sees_global_only_filters(&ns, &repo);
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn keys_that_hide_edits_are_refused_d63() {
    for (key, value) in [
        ("core.ignoreStat", "true"),
        ("core.ignoreStat", "2"),
        ("core.ignoreStat", "On"),
        ("core.ignoreStat", "maybe"),
        ("core.checkStat", "minimal"),
    ] {
        let repo = Repo::new(&format!("hide-{value}"));
        repo.write("a.txt", b"x\n");
        repo.commit_all();
        repo.git(&["config", key, value]);
        let c = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
        assert_eq!(
            (c.outcome, c.reason),
            (PolicyOutcome::Refuse, Some(FAILED)),
            "{key}"
        );
        let error = c.error.unwrap_or_default();
        // git itself refuses an unreadable boolean in any command, naming the key in lowercase.
        assert!(
            error
                .to_ascii_lowercase()
                .contains(&key.to_ascii_lowercase()),
            "{key}={value}: {error}"
        );
        assert!(
            value == "maybe" || error.contains("D63"),
            "{key}={value}: {error}"
        );
        assert_eq!(leftovers(&repo), 0);
    }
    let repo = Repo::new("hide-false");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    repo.git(&["config", "core.ignoreStat", "0"]);
    let c = check(&repo.git, &policy(DirtyMode::Allow, &[], &[]), &repo.tmp());
    assert_eq!(c.error, None, "core.ignoreStat=0 hides nothing");
}

#[test]
fn gitlinks_are_listed_not_pinned_d61() {
    let repo = Repo::new("gitlink");
    repo.write("a.txt", b"x\n");
    repo.commit_all();
    let head = String::from_utf8_lossy(&repo.git(&["rev-parse", "HEAD"]))
        .trim()
        .to_owned();
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{head},sub"),
    ]);
    repo.git(&["commit", "-q", "-m", "link"]);
    let c = check(&repo.git, &policy(DirtyMode::Refuse, &[], &[]), &repo.tmp());
    assert_eq!(c.error, None);
    assert_eq!(c.gitlinks, [format!("sub {head}")]);
    assert_eq!(c.outcome, PolicyOutcome::Pass);
}

/// A repository with an edit of the same size in the second of its index. git compares a file by
/// its content when the index is not newer than the file. The private copy of the index must not
/// end that (D171).
fn same_second(tag: &str) -> Repo {
    let repo = Repo::new(tag);
    let second = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let at_second = |path: PathBuf| {
        let file = std::fs::File::options().write(true).open(path);
        file.and_then(|f| f.set_modified(second))
            .unwrap_or_else(|e| panic!("{e}"));
    };
    repo.write("a.txt", b"30\n");
    at_second(repo.work().join("a.txt"));
    repo.commit_all();
    repo.write("a.txt", b"14\n");
    at_second(repo.work().join("a.txt"));
    at_second(repo.work().join(".git").join("index"));
    repo
}

fn sees_the_edit(git: &Git, copy: &CopyPlace) {
    let c = check(git, &policy(DirtyMode::Refuse, &[], &[]), copy);
    assert_eq!(c.error, None);
    assert_eq!(c.dirty, ["a.txt"]);
    assert_eq!(c.outcome, PolicyOutcome::Refuse);
}

#[test]
fn an_edit_in_the_second_of_the_index_with_the_same_size_is_dirty() {
    let repo = same_second("racy");
    sees_the_edit(&repo.git, &repo.tmp());
}

/// The same through an executor namespace, whose copy is made by `cp`.
#[test]
fn an_edit_in_the_second_of_the_index_is_dirty_through_a_namespace_too() {
    let repo = same_second("nsracy");
    let home = repo.root.join("home");
    std::fs::create_dir_all(&home).unwrap_or_else(|e| panic!("{e}"));
    if let Some(ns) = namespace(&repo, &home) {
        sees_the_edit(&ns, &CopyPlace::Namespace);
    }
}
