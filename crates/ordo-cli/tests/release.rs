//! tools/release.ps1, the steps of a release (spec 19, D172, D173): on the archive of this system,
//! and on made clones and folders. A stub stands in for `gh`.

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

/// Answers the two questions of `check`.
const GH_PS1: &str = r#"Add-Content $env:STUB_LOG "gh $args"
if ($env:STUB_FAIL) { exit 1 }
if ("$args" -match '/compare/') { $env:STUB_STANDS } else { $env:STUB_RUNS }
exit 0
"#;
const GH_SH: &str = r#"#!/bin/sh
echo "gh $*" >>"$STUB_LOG"
[ -z "${STUB_FAIL:-}" ] || exit 1
case "$*" in */compare/*) echo "$STUB_STANDS" ;; *) echo "$STUB_RUNS" ;; esac
"#;

#[test]
fn a_tag_is_refused_unless_version_main_and_ci_are_right() {
    let f = Fixture::new("release-check");
    let stubs = f.root.join("stubs");
    let (file, text) = if cfg!(windows) {
        ("gh.ps1", GH_PS1)
    } else {
        ("gh", GH_SH)
    };
    write(&stubs.join(file), text);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(stubs.join(file), mode).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut path = vec![stubs];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path).unwrap_or_else(|e| panic!("{e}"));
    let right = format!("v{}", env!("CARGO_PKG_VERSION"));
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let check = |tag: &str, commit: &str, stands: &str, runs: &str, fail: &str| {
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
                .env("STUB_STANDS", stands)
                .env("STUB_RUNS", runs)
                .env("STUB_FAIL", fail);
        })
    };
    for (tag, commit, stands, runs, fail, why) in [
        ("v9.9.9", sha, "identical", "1", "", "the tag is v9.9.9"),
        (&right[1..], sha, "identical", "1", "", "the tag is "),
        (&right, "main", "identical", "1", "", "is no commit"),
        (&right, sha, "ahead", "1", "", "is not on main"),
        (&right, sha, "diverged", "1", "", "is not on main"),
        (&right, sha, "", "1", "", "is not on main"),
        (&right, sha, "behind", "0", "", "has no green run"),
        (&right, sha, "behind", "", "", "has no green run"),
        (&right, sha, "behind", "1", "1", "ended with 1"),
    ] {
        let Some(r) = check(tag, commit, stands, runs, fail) else {
            return;
        };
        assert_eq!(r.code, 1, "{tag} {commit} {stands} {runs}: {}", r.said);
        assert!(r.said.contains(why), "{why}: {}", r.said);
    }
    for stands in ["identical", "behind"] {
        let r = check(&right, sha, stands, "2", "").unwrap_or_else(|| panic!("pwsh is gone"));
        assert_eq!(r.code, 0, "{}", r.said);
    }
    let calls = std::fs::read_to_string(f.root.join("calls")).unwrap_or_default();
    for asked in [
        format!("repos/one/two/compare/main...{sha}"),
        format!("ci.yml/runs?head_sha={sha}&branch=main&event=push&status=success"),
    ] {
        assert!(calls.contains(&asked), "{asked}: {calls}");
    }
}
