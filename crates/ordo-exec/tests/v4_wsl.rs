//! V4, local only: artifacts in a WSL distro seen through `\\wsl.localhost\<distro>\...`.
//! Runs only when `ORDO_TEST_WSL_DISTRO` names a distro; everything lives under `/tmp` in it,
//! at user level. Skipped otherwise, with the reason printed.
#![cfg(windows)]

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use ordo_exec::artifacts::{Deletion, HashCommand, Last, RmCommand, delete, hash, hash_argv, walk};
use ordo_exec::env::{child_env, resolve_program};

const VAR: &str = "ORDO_TEST_WSL_DISTRO";

/// The distro named by `ORDO_TEST_WSL_DISTRO`, or `None` after printing why the test skips.
fn distro(test: &str) -> Option<String> {
    match std::env::var(VAR) {
        Ok(d) if !d.is_empty() => Some(d),
        _ => {
            println!("{test}: skipped: {VAR} does not name a WSL distro (V4 is local only)");
            None
        }
    }
}

/// Runs `script` with `sh -c` in the distro, as the default user.
fn in_distro(distro: &str, script: &str) {
    let out = Command::new("wsl.exe")
        .args(["-d", distro, "-e", "sh", "-c", script])
        .output()
        .unwrap_or_else(|e| panic!("wsl.exe: {e}"));
    assert!(
        out.status.success(),
        "{script}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A fresh directory `/tmp/<name>-<pid>` in the distro: its Linux path and its UNC path.
fn tmp(distro: &str, name: &str) -> (String, String) {
    let linux = format!("/tmp/ordo-v4-{name}-{}", std::process::id());
    in_distro(distro, &format!("rm -rf '{linux}' && mkdir -p '{linux}'"));
    let unc = format!(r"\\wsl.localhost\{distro}{}", linux.replace('/', r"\"));
    (linux, unc)
}

fn env() -> Vec<(String, String)> {
    let lookup = |k: &str| std::env::var(k).ok();
    child_env(None, &lookup)
}

fn wsl() -> PathBuf {
    let path = std::env::var("PATH").ok();
    let ext = std::env::var("PATHEXT").ok();
    resolve_program("wsl.exe", path.as_deref(), ext.as_deref())
        .unwrap_or_else(|| panic!("wsl.exe does not resolve"))
}

#[test]
fn v4_a_distro_file_hashes_the_same_through_unc_and_hash_command() {
    let Some(d) = distro("v4_a_distro_file_hashes_the_same_through_unc_and_hash_command") else {
        return;
    };
    let (linux, unc) = tmp(&d, "hash");
    in_distro(
        &d,
        &format!("mkdir '{linux}/run' && printf abc > '{linux}/run/a.bin'"),
    );
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(hash(&unc, "run", "a.bin", None), Ok(abc.to_owned()));
    let prefix = vec![
        "wsl.exe".to_owned(),
        "-d".to_owned(),
        d.clone(),
        "-e".to_owned(),
    ];
    let command = vec!["sha256sum".to_owned(), "{path}".to_owned()];
    let argv = hash_argv(Some(&prefix), None, &command, &format!("{linux}/run/a.bin"));
    let env = env();
    let cmd = HashCommand {
        program: wsl(),
        args: argv[1..].to_vec(),
        env: &env,
        timeout: Duration::from_secs(60),
    };
    assert_eq!(hash(&unc, "run", "a.bin", Some(&cmd)), Ok(abc.to_owned()));
    in_distro(&d, &format!("rm -rf '{linux}'"));
}

#[test]
fn v4_walk_sees_a_symlinked_component_through_unc() {
    let Some(d) = distro("v4_walk_sees_a_symlinked_component_through_unc") else {
        return;
    };
    let (linux, unc) = tmp(&d, "walk");
    in_distro(
        &d,
        &format!(
            "mkdir '{linux}/run' '{linux}/outside' && printf x > '{linux}/outside/a.bin' \
             && ln -s '{linux}/outside' '{linux}/run/sub' \
             && ln -s '{linux}/outside/a.bin' '{linux}/run/f'"
        ),
    );
    let parent = walk(&unc, "run", "sub/a.bin");
    assert!(
        parent
            .as_ref()
            .is_err_and(|e| e.0.contains("sub is a symlink")),
        "{parent:?}"
    );
    assert!(hash(&unc, "run", "sub/a.bin", None).is_err());
    assert_eq!(walk(&unc, "run", "f").map(|w| w.1), Ok(Last::Symlink));
    assert_eq!(
        walk(&unc, "run", "gone/a.bin").map(|w| w.1),
        Ok(Last::Absent)
    );
    in_distro(&d, &format!("rm -rf '{linux}'"));
}

#[test]
fn v4_a_final_symlink_is_removed_by_rm_through_the_prefix_targets_intact() {
    let Some(d) = distro("v4_a_final_symlink_is_removed_by_rm_through_the_prefix_targets_intact")
    else {
        return;
    };
    let (linux, unc) = tmp(&d, "rm");
    in_distro(
        &d,
        &format!(
            "mkdir '{linux}/run' '{linux}/outside' && printf x > '{linux}/outside/a.bin' \
             && ln -s '{linux}/outside/a.bin' '{linux}/run/f' \
             && ln -s '{linux}/outside' '{linux}/run/dir'"
        ),
    );
    let env = env();
    let rm = RmCommand {
        program: wsl(),
        prefix_args: vec!["-d".to_owned(), d.clone(), "-e".to_owned()],
        env: &env,
        root: linux.clone(),
        timeout: Duration::from_secs(60),
    };
    assert_eq!(delete(&unc, "run", "f", Some(&rm)), Deletion::Deleted);
    assert_eq!(delete(&unc, "run", "dir", Some(&rm)), Deletion::Deleted);
    assert_eq!(delete(&unc, "run", "f", Some(&rm)), Deletion::AlreadyAbsent);
    in_distro(
        &d,
        &format!(
            "test ! -e '{linux}/run/f' && test ! -L '{linux}/run/f' \
             && test ! -L '{linux}/run/dir' && test -f '{linux}/outside/a.bin' \
             && test -d '{linux}/outside'"
        ),
    );
    in_distro(&d, &format!("rm -rf '{linux}'"));
}
