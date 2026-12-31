//! tools/release.ps1, the steps of a release (spec 19, D172, D173): on the archive of this system,
//! and on made clones and folders. Then the workflows: what every one of them keeps to, and the
//! script that makes the draft. A stub stands in for `gh`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Fixture, code, err, exists, out};
use ordo_exec::process::sha256_hex;
use ordo_exec::shells::{Shell, for_test};

const WINDOWS: &str = "x86_64-pc-windows-msvc";
const LINUX: &str = "x86_64-unknown-linux-musl";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The archive's name without its ending.
fn name(target: &str) -> String {
    format!("ordo-v{}-{target}", env!("CARGO_PKG_VERSION"))
}

/// What one step ended with, and all that it said. `None` without pwsh.
struct Ran {
    code: i32,
    said: String,
}

fn step(f: &Fixture, words: &[&str], more: &dyn Fn(&mut Command)) -> Option<Ran> {
    let mut c = Command::new(for_test(Shell::Pwsh)?);
    c.args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(repository().join("tools/release.ps1"))
        .args(words)
        .current_dir(&f.root)
        .env("NO_COLOR", "1");
    more(&mut c);
    let o = c.output().unwrap_or_else(|e| panic!("{e}"));
    Some(Ran {
        code: code(&o),
        said: out(&o) + &err(&o),
    })
}

fn nothing(_: &mut Command) {}

fn write(path: &Path, text: &str) {
    let dir = path.parent().unwrap_or_else(|| panic!("{path:?}"));
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
}

/// The archive of this system, from the binary of this test run.
#[test]
fn an_archive_has_one_folder_with_the_binary_and_every_license_text() {
    let f = Fixture::new("release-pack");
    let (target, ending) = if cfg!(windows) {
        (WINDOWS, "zip")
    } else {
        (LINUX, "tar.gz")
    };
    let binary = env!("CARGO_BIN_EXE_ordo");
    let pack = ["pack", "-Target", target, "-Binary", binary, "-Out", "dist"];
    let Some(r) = step(&f, &pack, &nothing) else {
        return;
    };
    assert_eq!(r.code, 0, "{}", r.said);
    let archive = f.root.join(format!("dist/{}.{ending}", name(target)));
    assert!(exists(&archive), "{}", r.said);

    let smoke = ["smoke", "-Target", target, "-From", "dist"];
    let run = || step(&f, &smoke, &nothing).unwrap_or_else(|| panic!("pwsh is gone"));
    let r = run();
    for file in ["LICENSE", "crates.txt", "COPYRIGHT-library.html", "MIT.txt"] {
        assert!(r.said.contains(file), "{file}: {}", r.said);
    }
    if cfg!(target_env = "musl") {
        assert_eq!(r.code, 0, "{}", r.said);
        assert!(r.said.contains("validate is right"), "{}", r.said);
    } else {
        // This test's own binary needs glibc, or Microsoft's runtime, which is what the checks are for.
        let why = if cfg!(windows) {
            "needs the Visual C++ runtime: VCRUNTIME140.dll"
        } else {
            "is not linked statically"
        };
        assert_eq!(r.code, 1, "{}", r.said);
        assert!(r.said.contains(why), "{}", r.said);
    }
    assert_eq!(r.said.contains("musl-"), cfg!(not(windows)), "{}", r.said);

    // One byte more, and it is not what was hashed.
    let mut bytes = std::fs::read(&archive).unwrap_or_else(|e| panic!("{e}"));
    bytes.push(0);
    std::fs::write(&archive, bytes).unwrap_or_else(|e| panic!("{e}"));
    let r = run();
    assert_eq!(r.code, 1, "{}", r.said);
    assert!(
        r.said.contains("is not the file that was hashed"),
        "{}",
        r.said
    );
}

#[test]
fn a_crate_without_a_license_text_fails_the_archive() {
    let f = Fixture::new("release-bare");
    let made = |name: &str, more: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion.workspace = true\nedition = \"2024\"\n{more}"
        )
    };
    let clone = f.root.join("clone");
    write(
        &clone.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"cli\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n",
    );
    let more = "[dependencies]\nbare = { path = \"../../bare\" }\n";
    write(&clone.join("cli/Cargo.toml"), &made("ordo-cli", more));
    write(&clone.join("cli/src/main.rs"), "fn main() {}\n");
    write(&clone.join("LICENSE"), "ours\n");
    let bare = "[package]\nname = \"bare\"\nversion = \"3.2.1\"\nedition = \"2024\"\n[workspace]\n";
    write(&f.root.join("bare/Cargo.toml"), bare);
    write(&f.root.join("bare/src/lib.rs"), "");
    write(
        &clone.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"bare\"\nversion = \"3.2.1\"\n\n[[package]]\nname = \"ordo-cli\"\n\
         version = \"0.1.0\"\ndependencies = [\n \"bare\",\n]\n",
    );
    write(&f.root.join("program"), "x");
    let target = if cfg!(windows) { WINDOWS } else { LINUX };
    let words = [
        "pack", "-Target", target, "-Binary", "program", "-Out", "dist", "-Root", "clone",
    ];
    let Some(r) = step(&f, &words, &nothing) else {
        return;
    };
    assert_eq!(r.code, 1, "{}", r.said);
    assert!(
        r.said
            .contains("no license text in the package of: bare 3.2.1"),
        "{}",
        r.said
    );
    assert!(!exists(&f.root.join("dist")), "nothing was packed");

    write(&f.root.join("bare/LICENSE-MIT"), "theirs\n");
    let r = step(&f, &words, &nothing).unwrap_or_else(|| panic!("pwsh is gone"));
    assert_eq!(
        (r.code, r.said.contains("release: packed")),
        (cfg!(unix).into(), cfg!(windows)),
        "{}",
        r.said
    );
}

/// The two archives with their hashes, as the building jobs leave them.
fn archives(f: &Fixture) -> [String; 2] {
    let names = [
        format!("{}.zip", name(WINDOWS)),
        format!("{}.tar.gz", name(LINUX)),
    ];
    for n in &names {
        write(&f.root.join("in").join(n), n);
        let line = format!("{}  {n}\n", sha256_hex(n.as_bytes()));
        write(&f.root.join("in").join(format!("{n}.sha256")), &line);
    }
    names
}

#[test]
fn the_files_are_gathered_only_when_every_hash_is_right() {
    let f = Fixture::new("release-gather");
    let names = archives(&f);
    let words = ["gather", "-From", "in", "-Out", "all"];
    let Some(r) = step(&f, &words, &nothing) else {
        return;
    };
    assert_eq!(r.code, 0, "{}", r.said);
    let read = |n: &str| {
        std::fs::read_to_string(f.root.join("all").join(n)).unwrap_or_else(|e| panic!("{n}: {e}"))
    };
    let sums = read("SHA256SUMS");
    let schemas = ["pipeline", "project", "record", "submission"].map(|s| format!("{s}.json"));
    for n in names.iter().chain(&schemas) {
        let line = format!("{}  {n}\n", sha256_hex(read(n).as_bytes()));
        assert_eq!(sums.matches(&line).count(), 1, "{n}: {sums}");
    }
    assert_eq!(sums.lines().count(), 6, "{sums}");
    let all = std::fs::read_dir(f.root.join("all")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(all.count(), 7);

    let refused = |why: &str| {
        let _ = std::fs::remove_dir_all(f.root.join("all"));
        let r = step(&f, &words, &nothing).unwrap_or_else(|| panic!("pwsh is gone"));
        assert_eq!(r.code, 1, "{}", r.said);
        assert!(r.said.contains(why), "{}", r.said);
        assert!(!exists(&f.root.join("all")), "{}", r.said);
    };
    write(&f.root.join("in/stray.txt"), "x");
    refused("stray.txt");
    std::fs::remove_file(f.root.join("in/stray.txt")).unwrap_or_else(|e| panic!("{e}"));
    write(&f.root.join("in").join(&names[1]), "another");
    refused("is not the file that was hashed");
}

/// Writes a program that is a script, and gives its folder.
fn stub(f: &Fixture, file: &str, text: &str) -> PathBuf {
    let stubs = f.root.join("stubs");
    write(&stubs.join(file), text);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(stubs.join(file), mode).unwrap_or_else(|e| panic!("{e}"));
    }
    stubs
}

/// Answers the questions of `check`; a question that has `STUB_FAIL` in it fails.
const GH_PS1: &str = r#"$asked = "$args"
Add-Content $env:STUB_LOG "gh $asked"
if ($env:STUB_FAIL -and $asked.Contains($env:STUB_FAIL)) { exit 1 }
if ($asked.Contains('/compare/main...')) { $env:STUB_STANDS }
elseif ($asked.Contains('event=push')) { $env:STUB_RUNS }
elseif ($asked.Contains('.parents')) { $env:STUB_MERGE -split ' ' }
elseif ($asked.Contains('/commits/')) { $env:STUB_TREE }
elseif ($asked.Contains('/compare/')) { $env:STUB_BETWEEN }
elseif ($asked.Contains('event=pull_request')) { $env:STUB_PULL }
exit 0
"#;
const GH_SH: &str = r#"#!/bin/sh
echo "gh $*" >>"$STUB_LOG"
if [ -n "${STUB_FAIL:-}" ]; then
  case "$*" in *"$STUB_FAIL"*) exit 1 ;; esac
fi
case "$*" in
  */compare/main...*) echo "$STUB_STANDS" ;;
  *event=push*) echo "$STUB_RUNS" ;;
  *.parents*) printf '%s\n' $STUB_MERGE ;;
  */commits/*) echo "$STUB_TREE" ;;
  */compare/*) echo "$STUB_BETWEEN" ;;
  *event=pull_request*) echo "$STUB_PULL" ;;
esac
"#;

/// What GitHub says, and the question that it does not answer.
#[derive(Clone, Copy)]
struct Says<'a> {
    /// How the commit stands to main.
    stands: &'a str,
    /// The green runs on main.
    runs: &'a str,
    /// The commit's tree and its parents.
    merge: &'a str,
    /// The tree of its second parent.
    tree: &'a str,
    /// How the second parent stands to the first.
    between: &'a str,
    /// The green runs of a pull request for the second parent.
    pull: &'a str,
    fail: &'a str,
}

#[test]
fn a_tag_is_refused_unless_version_main_and_ci_are_right() {
    let f = Fixture::new("release-check");
    let (file, text) = if cfg!(windows) {
        ("gh.ps1", GH_PS1)
    } else {
        ("gh", GH_SH)
    };
    let mut path = vec![stub(&f, file, text)];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path).unwrap_or_else(|e| panic!("{e}"));
    let right = format!("v{}", env!("CARGO_PKG_VERSION"));
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let [tree, first, second] = ["a", "b", "c"].map(|c| c.repeat(40));
    let merge = format!("{tree} {first} {second}");
    let check = |tag: &str, commit: &str, says: Says| {
        let words = [
            "check",
            "-Tag",
            tag,
            "-Commit",
            commit,
            "-Repository",
            "one/two",
        ];
        step(&f, &words, &|c| {
            c.env("PATH", &path)
                .env("STUB_LOG", f.root.join("calls"))
                .env("STUB_STANDS", says.stands)
                .env("STUB_RUNS", says.runs)
                .env("STUB_MERGE", says.merge)
                .env("STUB_TREE", says.tree)
                .env("STUB_BETWEEN", says.between)
                .env("STUB_PULL", says.pull)
                .env("STUB_FAIL", says.fail);
        })
    };
    // Green on main; nothing of a pull request.
    let main = Says {
        stands: "behind",
        runs: "1",
        merge: "",
        tree: "",
        between: "",
        pull: "",
        fail: "",
    };
    // No green run on main, and a pull request with the same tree.
    let pull = Says {
        runs: "0",
        merge: &merge,
        tree: &tree,
        between: "ahead",
        pull: "1",
        ..main
    };
    let stands = |stands| Says { stands, ..pull };
    let runs = |runs| Says { runs, ..pull };
    let merged = |merge| Says { merge, ..pull };
    let of = |tree| Says { tree, ..pull };
    let between = |between| Says { between, ..pull };
    let pulled = |n| Says { pull: n, ..pull };
    let fail = |fail| Says { fail, ..pull };
    let one = format!("{tree} {first}");
    let three = format!("{merge} {first}");
    let no_tree = format!("x {first} {second}");
    let empty = format!(" {first} {second}");
    let nothing_twice = Says {
        merge: &empty,
        tree: "",
        ..pull
    };
    let (of_merge, of_head) = (format!("/commits/{sha}"), format!("/commits/{second}"));
    let ended = "ended with 1";
    for (tag, commit, says, why) in [
        ("v9.9.9", sha, main, "the tag is v9.9.9"),
        (&right[1..], sha, main, "the tag is "),
        (&right, "main", main, "is no commit"),
        (&right, sha, stands("ahead"), "is not on main"),
        (&right, sha, stands("diverged"), "is not on main"),
        (&right, sha, stands(""), "is not on main"),
        (&right, sha, runs(""), "has no green run"),
        (&right, sha, merged(""), "it has 0 parents"),
        (&right, sha, merged(&one), "it has 1 parents"),
        (&right, sha, merged(&three), "it has 3 parents"),
        (&right, sha, merged(&no_tree), "what it is made of"),
        (&right, sha, nothing_twice, "none of a pull request stands"),
        (&right, sha, of(&first), "its tree is not that of"),
        (&right, sha, of(""), "its tree is not that of"),
        (&right, sha, between("diverged"), "GitHub says 'diverged'"),
        (&right, sha, between(""), "GitHub says ''"),
        (&right, sha, pulled("0"), "no pull request has a green run"),
        (&right, sha, pulled(""), "no pull request has a green run"),
        (&right, sha, fail("/compare/main"), ended),
        (&right, sha, fail("event=push"), ended),
        (&right, sha, fail(&of_merge), ended),
        (&right, sha, fail(&of_head), ended),
        (&right, sha, fail("/compare/b"), ended),
        (&right, sha, fail("event=pull_request"), ended),
    ] {
        let Some(r) = check(tag, commit, says) else {
            return;
        };
        assert_eq!(r.code, 1, "{tag} {commit}, {why}: {}", r.said);
        assert!(r.said.contains(why), "{why}: {}", r.said);
    }
    let identical = Says {
        stands: "identical",
        runs: "2",
        ..main
    };
    for (says, how) in [
        (main, "green there"),
        (identical, "green there"),
        (pull, "same tree in its pull request"),
    ] {
        let r = check(&right, sha, says).unwrap_or_else(|| panic!("pwsh is gone"));
        assert_eq!(r.code, 0, "{}", r.said);
        assert!(r.said.contains(how), "{how}: {}", r.said);
    }
    let calls = std::fs::read_to_string(f.root.join("calls")).unwrap_or_default();
    for asked in [
        format!("repos/one/two/compare/main...{sha}"),
        format!("ci.yml/runs?head_sha={sha}&branch=main&event=push&status=success"),
        format!("repos/one/two/commits/{sha} "),
        format!("repos/one/two/commits/{second} "),
        format!("repos/one/two/compare/{first}...{second}"),
        format!("ci.yml/runs?head_sha={second}&event=pull_request&status=success"),
    ] {
        assert!(calls.contains(&asked), "{asked}: {calls}");
    }
}

/// Every workflow file: its name and its text.
fn workflows() -> Vec<(String, String)> {
    let dir = repository().join(".github/workflows");
    let files = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{e}"));
    let read = |f: std::io::Result<std::fs::DirEntry>| {
        let path = f.unwrap_or_else(|e| panic!("{e}")).path();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        (name.into_owned(), text)
    };
    files.map(read).collect()
}

#[test]
fn every_action_has_a_commit_and_one_job_may_write() {
    let all = workflows();
    let of = |name: &str| {
        let found = all.iter().find(|(n, _)| n == name);
        &found.unwrap_or_else(|| panic!("no {name}")).1
    };
    let mut actions = 0;
    for (name, text) in &all {
        for line in text.lines().map(str::trim) {
            // YAML ends an unquoted value at ` #` and refuses `: ` in it; GitHub then starts no job.
            if let Some(run) = line.trim_start_matches("- ").strip_prefix("run: ") {
                let plain = !run.contains(": ") && !run.contains(" #") && !run.ends_with(':');
                assert!(plain, "{name}: write it as a block: {line}");
            }
            let Some(used) = line.trim_start_matches("- ").strip_prefix("uses: ") else {
                continue;
            };
            if used.starts_with("./.github/workflows/") {
                continue;
            }
            let (_, pin) = used
                .split_once('@')
                .unwrap_or_else(|| panic!("{name}: {line}"));
            let (sha, tag) = pin
                .split_once(" # v")
                .unwrap_or_else(|| panic!("{name}: {line}"));
            let hex = sha.bytes().all(|b| b.is_ascii_hexdigit());
            assert!(sha.len() == 40 && hex && !tag.is_empty(), "{name}: {line}");
            assert!(used.starts_with("actions/"), "{name}: {line}");
            actions += 1;
        }
        assert!(
            text.contains("\npermissions:\n  contents: read\n"),
            "{name}"
        );
        assert!(!text.contains("|| true"), "{name}");
    }
    assert!(actions >= 8, "{actions}");
    let writes: usize = all.iter().map(|(_, t)| t.matches(": write").count()).sum();
    assert_eq!(writes, 1);
    let release = of("release.yml");
    let draft = &release[release
        .find("\n  draft:\n")
        .unwrap_or_else(|| panic!("no draft"))..];
    assert!(draft.contains("contents: write"));
    assert!(!draft.contains("checkout") && !draft.contains("release.ps1"));
    assert!(release.contains("tags: [\"v*.*.*\"]") && !release.contains("branches:"));
    assert!(!of("build.yml").contains("/cache@"));
}

/// The list of releases, and what `release create` was called with.
const GH_DRAFT: &str = r#"#!/bin/sh
for word in "$@"; do printf '%s\n' "$word"; done >>"$STUB_LOG"
[ "$1" != api ] || printf '%s' "$STUB_THERE"
"#;

#[test]
fn the_draft_has_every_file_and_never_replaces_a_release() {
    let Some(bash) = for_test(Shell::Bash) else {
        return;
    };
    let f = Fixture::new("release-draft");
    let release = std::fs::read_to_string(repository().join(".github/workflows/release.yml"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (_, script) = release
        .split_once("        run: |\n          cd release\n")
        .unwrap_or_else(|| panic!("no script"));
    let script: String = script
        .lines()
        .map(|l| format!("{}\n", l.trim_start()))
        .collect();
    f.file("draft.sh", &format!("cd release\n{script}"));
    write(&f.root.join("release/a.zip"), "a");
    write(&f.root.join("release/b.json"), "b");
    let sums = ["a.zip", "b.json"].map(|n| format!("{}  {n}\n", sha256_hex(&n.as_bytes()[..1])));
    write(&f.root.join("release/SHA256SUMS"), &sums.concat());
    stub(&f, "gh", GH_DRAFT);
    let run = |tag: &str, there: &str| {
        let _ = std::fs::remove_file(f.root.join("calls"));
        let mut c = Command::new(&bash);
        // As GitHub starts `shell: bash`. The runner's tools are on no PATH of Windows.
        c.args(["--noprofile", "--norc", "-c"])
            .arg("PATH=$PWD/stubs:/usr/bin:/bin:$PATH; exec bash --noprofile --norc -eo pipefail draft.sh")
            .current_dir(&f.root)
            .env("STUB_LOG", "../calls")
            .env("STUB_THERE", there)
            .env("GITHUB_REPOSITORY", "one/two")
            .env("GITHUB_REF_NAME", tag)
            .env("COMMIT", "c0ffee");
        let o = c.output().unwrap_or_else(|e| panic!("{e}"));
        let calls = std::fs::read_to_string(f.root.join("calls")).unwrap_or_default();
        (code(&o), out(&o) + &err(&o), calls)
    };

    let (exit, said, calls) = run("v1.2.3-rc.1", "");
    assert_eq!(exit, 0, "{said}");
    let words = "release\ncreate\nv1.2.3-rc.1\n./SHA256SUMS\n./a.zip\n./b.json\n--repo\none/two\n\
                 --draft\n--verify-tag\n--prerelease\n--title\nv1.2.3-rc.1\n--notes\nCommit c0ffee\n";
    assert!(calls.ends_with(words), "{calls}");
    let (exit, said, calls) = run("v1.2.3", "");
    assert_eq!(exit, 0, "{said}");
    assert!(
        calls.contains("--draft") && !calls.contains("--prerelease"),
        "{calls}"
    );

    let (exit, said, calls) = run("v1.2.3", "https://github.com/one/two/releases/1\n");
    assert_eq!(exit, 1, "{said}");
    assert!(
        said.contains("there is a release for v1.2.3 already"),
        "{said}"
    );
    assert!(!calls.contains("create"), "{calls}");

    write(&f.root.join("release/a.zip"), "another");
    let (exit, said, calls) = run("v1.2.3", "");
    assert_ne!(exit, 0, "{said}");
    assert_eq!(calls, "", "GitHub is not asked for files that are wrong");
}
