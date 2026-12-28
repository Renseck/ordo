//! The vendored integration-kit (spec 15.1, D166) is the one its own kit.json describes: the
//! same files with the same bytes, not one more or less.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ordo_exec::process::sha256_hex;
use ordo_exec::shells::{Shell, for_test};
use serde_json::Value;

fn kit() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../claude-kit")
}

fn walk(dir: &Path, below: &str, out: &mut BTreeMap<String, String>) {
    for item in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let name = format!("{below}{}", item.file_name().to_string_lossy());
        if item.path().is_dir() {
            walk(&item.path(), &format!("{name}/"), out);
            continue;
        }
        // As the kit counts: the text with LF.
        let bytes = std::fs::read(item.path()).unwrap_or_else(|e| panic!("{e}"));
        let text = String::from_utf8(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        out.insert(name, sha256_hex(text.replace("\r\n", "\n").as_bytes()));
    }
}

/// What differs between the kit in `dir` and its kit.json.
fn differences(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("kit.json")).unwrap_or_else(|e| panic!("{e}"));
    let manifest: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
    let listed = manifest["files"].as_object().cloned().unwrap_or_default();
    assert!(listed.len() > 20, "{manifest}");
    let mut there = BTreeMap::new();
    walk(dir, "", &mut there);
    there.remove("kit.json");
    let mut out = Vec::new();
    for (name, hash) in &listed {
        match there.remove(name) {
            None => out.push(format!("missing: {name}")),
            Some(now) if hash.as_str() != Some(now.as_str()) => {
                out.push(format!("changed: {name}"))
            }
            Some(_) => {}
        }
    }
    out.extend(there.into_keys().map(|name| format!("extra: {name}")));
    out
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{e}"));
    for item in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{e}")) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let to = to.join(item.file_name());
        if item.path().is_dir() {
            copy(&item.path(), &to);
        } else {
            std::fs::copy(item.path(), to).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

#[test]
fn the_vendored_kit_is_unmodified_and_new_enough() {
    assert_eq!(differences(&kit()), Vec::<String>::new());
    let text = std::fs::read_to_string(kit().join("kit.json")).unwrap_or_else(|e| panic!("{e}"));
    let manifest: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
    let version = manifest["version"].as_str().unwrap_or_default();
    let parts: Vec<u32> = version.split('.').filter_map(|p| p.parse().ok()).collect();
    assert!(parts.as_slice() >= &[1, 5, 0][..], "{version}");
}

#[test]
fn a_changed_a_missing_and_an_extra_file_are_each_told() {
    let dir = std::env::temp_dir().join(format!("ordo-kit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&kit(), &dir);
    assert_eq!(differences(&dir), Vec::<String>::new());
    let readme = dir.join("README.md");
    let mut text = std::fs::read_to_string(&readme).unwrap_or_else(|e| panic!("{e}"));
    text.push('.');
    std::fs::write(&readme, text).unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_file(dir.join("CHANGELOG.md")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("tools/more.ps1"), "").unwrap_or_else(|e| panic!("{e}"));
    let told = differences(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let want = [
        "missing: CHANGELOG.md",
        "changed: README.md",
        "extra: tools/more.ps1",
    ];
    assert_eq!(told, want);
}

/// The kit's audit of the integration, C0 to C9, without the generator: a test of ordo's own has
/// that, and CI runs the audit with it.
#[test]
fn the_audit_of_the_kit_has_no_failure() {
    let Some(pwsh) = for_test(Shell::Pwsh) else {
        return;
    };
    let o = std::process::Command::new(pwsh)
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(kit().join("tools/Invoke-Kit.ps1"))
        .args(["audit", "-Json", "-Project"])
        .arg(kit().join(".."))
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let all: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    let all = all.as_array().cloned().unwrap_or_default();
    let of = |status: &str| {
        let is = |r: &&Value| r["Status"] == status;
        all.iter().filter(is).cloned().collect::<Vec<_>>()
    };
    assert_eq!(of("fail"), Vec::<Value>::new());
    assert!(of("pass").len() > 9, "{all:#?}");
    assert!(o.status.success());
}
