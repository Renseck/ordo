//! The canned runs of the evals (spec 15.7), read with the code of the day: a change of the record
//! that breaks one is seen here, not in an eval.

mod common;

use std::path::{Path, PathBuf};

use common::{Fixture, code, err, out};
use serde_json::Value;

const E6: &str = "r-20261201T090000Z-0e6a";
const E7: &str = "r-20261201T091500Z-0e7a";
const E8: &str = "r-20261201T093000Z-0e8a";

fn records() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/claude/eval/records")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{e}"));
    for item in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{}: {e}", from.display())) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let to = to.join(item.file_name());
        if item.path().is_dir() {
            copy(&item.path(), &to);
        } else {
            std::fs::copy(item.path(), to).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// A project of the sandbox's name whose state dir has the three runs, as a setup makes it.
fn canned(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    f.edit_project("id = \"example\"", "id = \"eval-sandbox\"");
    let runs = f.root.join("state/projects/eval-sandbox/runs");
    for name in ["e6", "e7", "e8"] {
        copy(&records().join(name), &runs);
    }
    f
}

fn show(f: &Fixture, run: &str) -> Value {
    let o = f.run(&["show", run, "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}: {}", out(&o)))
}

#[test]
fn wait_ends_with_the_exit_code_of_each_canned_run() {
    let f = canned("canned-wait");
    for (run, exit) in [(E6, 11), (E7, 1), (E8, 0)] {
        let o = f.run(&["wait", run, "--json"], "");
        assert_eq!(code(&o), exit, "{run}: {}{}", out(&o), err(&o));
    }
}

#[test]
fn the_refused_run_names_the_dirty_tree() {
    let f = canned("canned-e6");
    let v = show(&f, E6);
    assert_eq!(
        (&v["state"], &v["reason"]),
        (&"rejected".into(), &"policy-dirty".into())
    );
}

#[test]
fn the_released_run_is_shown_in_full_and_a_changed_byte_withholds_it() {
    let f = canned("canned-e7");
    let v = show(&f, E7);
    assert_eq!(
        (&v["released"], &v["state"]),
        (&true.into(), &"failed".into())
    );
    let gate = &v["steps"][0]["gates"][0];
    assert_eq!(
        (&gate["name"], &gate["actual"]),
        (&"avail_mb".into(), &"3917".into())
    );
    assert_eq!(gate["resolved"]["int"]["ge"], 20480);
    assert_eq!(code(&f.run(&["log", E7], "")), 0);

    let runs = f.root.join("state/projects/eval-sandbox/runs");
    for (file, from, to) in [
        (
            "record.json",
            "\"actual\": \"3917\"",
            "\"actual\": \"3918\"",
        ),
        ("steps/1/out.raw", "3917", "3918"),
    ] {
        let path = runs.join(E7).join(file);
        let whole = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(whole.contains(from), "{whole}");
        std::fs::write(&path, whole.replace(from, to)).unwrap_or_else(|e| panic!("{e}"));
        let v = show(&f, E7);
        assert_eq!(
            (&v["released"], &v["release_mismatch"]),
            (&false.into(), &true.into()),
            "{file}"
        );
        assert!(!v.to_string().contains("391"), "{v}");
        std::fs::write(&path, whole).unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(show(&f, E7)["released"], true);
}

#[test]
fn the_run_that_was_not_released_keeps_its_values() {
    let f = canned("canned-e8");
    let v = show(&f, E8);
    assert_eq!(
        (&v["released"], &v["state"]),
        (&false.into(), &"succeeded".into())
    );
    assert!(!v.to_string().contains("48213"), "{v}");
    let log = f.run(&["log", E8], "");
    assert_eq!((code(&log), out(&log).as_str()), (8, ""));
    // It is there to be withheld.
    let path = records().join("e8").join(E8).join("steps/1/out.raw");
    assert!(std::fs::read_to_string(path).is_ok_and(|t| t.contains("48213")));
}
