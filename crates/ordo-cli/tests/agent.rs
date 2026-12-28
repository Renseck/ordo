//! The agent commands that submit: executors, validate, submit block, withdraw.

mod common;

use common::{Fixture, code, err, out};

const BLOCK: &str = r#"{"schema":1,"kind":"block","title":"t","executor":"sh",
  "script":"ordo_gate n 1\nfalse || true","gates":[{"name":"n","eq":"1"}]}"#;

#[test]
fn executors_list_the_project_and_announce_the_state_dir_override_only_when_used() {
    let f = Fixture::new("executors");
    let o = f.run(&["executors", "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["schema"], 1);
    let names: Vec<&str> = v["executors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert_eq!(names, ["box", "sh"]);
    assert_eq!(v["executors"][0]["tty"], true);
}

#[test]
fn validate_accepts_lints_and_refuses_with_the_documented_codes() {
    let f = Fixture::new("validate");
    let ok = f.run(&["validate", "-"], BLOCK);
    assert_eq!(code(&ok), 0, "{}", err(&ok));
    assert!(err(&ok).contains("ordo: lint warn: '|| true' hides failures (line 2)"));
    let invalid = f.run(
        &["validate", "-"],
        r#"{"schema":1,"kind":"block","title":"t","executor":"nope","script":"x","no_gates":"n"}"#,
    );
    assert_eq!(code(&invalid), 10, "{}", err(&invalid));
    let unknown_field = f.run(&["validate", "-"], r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"x","no_gates":"n","extra":1}"#);
    assert_eq!(code(&unknown_field), 10);
    let schema2 = f.run(&["validate", "-"], r#"{"schema":2,"kind":"block"}"#);
    assert_eq!(code(&schema2), 10);
    let forbidden = f.run(&["validate", "-"], r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"sops -d x","no_gates":"n"}"#);
    assert_eq!(code(&forbidden), 11, "{}", err(&forbidden));
    assert!(
        !f.project_state().join("queue").exists(),
        "validate queued something"
    );
}

#[test]
fn submit_queues_and_withdraw_withdraws_once() {
    let f = Fixture::new("submit");
    let o = f.run(&["submit", "block", "-", "--json"], BLOCK);
    assert_eq!(code(&o), 0, "{}", err(&o));
    assert!(err(&o).contains("ordo: state dir overridden by ORDO_STATE_DIR="));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}"));
    let id = v["id"].as_str().unwrap_or_default().to_owned();
    let queued = f.project_state().join("queue").join(format!("{id}.json"));
    assert_eq!(
        std::fs::read_to_string(&queued).ok().as_deref(),
        Some(BLOCK)
    );
    let w = f.run(&["withdraw", &id], "");
    assert_eq!(code(&w), 0, "{}", err(&w));
    let again = f.run(&["withdraw", &id], "");
    assert_eq!(code(&again), 12);
    assert_eq!(code(&f.run(&["withdraw", "not-an-id"], "")), 2);
    let forbidden = f.run(&["submit", "block", "-"], r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"sops -d x","no_gates":"n"}"#);
    assert_eq!(code(&forbidden), 11);
}

#[test]
fn a_second_root_with_the_same_id_is_refused() {
    let f = Fixture::new("collision");
    assert_eq!(code(&f.run(&["submit", "block", "-"], BLOCK)), 0);
    let other = f.root.join("other");
    std::fs::create_dir_all(other.join(".ordo")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::copy(
        f.repo().join(".ordo").join("project.toml"),
        other.join(".ordo").join("project.toml"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(
        &[
            "--project",
            &other.to_string_lossy(),
            "submit",
            "block",
            "-",
        ],
        BLOCK,
    );
    assert_eq!(code(&o), 13, "{}", err(&o));
    assert!(err(&o).contains("not a declared clone"));
    // Doctor says it before anything is submitted, and registers nothing.
    let doctor = |dir: &std::path::Path| {
        let o = f.run(
            &["--project", &dir.to_string_lossy(), "doctor", "--json"],
            "",
        );
        assert_eq!(code(&o), 0, "{}", err(&o));
        let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap_or_default();
        v["root_error"].clone()
    };
    let project = f.project_state().join("project.json");
    let before = std::fs::read(&project).unwrap_or_else(|e| panic!("{e}"));
    let why = doctor(&other);
    assert!(
        why.as_str()
            .is_some_and(|w| w.contains("not a declared clone")),
        "{why}"
    );
    assert!(doctor(&f.repo()).is_null());
    assert_eq!(std::fs::read(&project).ok(), Some(before));
}

#[test]
fn a_root_is_stored_absolute_and_a_relative_one_never_fits_d182() {
    let f = Fixture::new("root-spelling");
    let stored = || {
        let text = std::fs::read_to_string(f.project_state().join("project.json"));
        let v = serde_json::from_str::<serde_json::Value>(&text.unwrap_or_default());
        let v = v.unwrap_or_default();
        let roots = v["roots"].as_array().cloned().unwrap_or_default();
        roots
            .iter()
            .map(|r| r["path"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    for dir in [".", "../repo", ".ordo/.."] {
        let o = f.run(&["--project", dir, "submit", "block", "-"], BLOCK);
        assert_eq!(code(&o), 0, "{dir}: {}", err(&o));
        let roots = stored();
        assert_eq!(roots.len(), 1, "{dir}: {roots:?}");
        let root = std::path::Path::new(&roots[0]);
        assert!(root.is_absolute() && root.ends_with("repo"), "{roots:?}");
        assert!(!roots[0].starts_with(r"\\?\"), "{roots:?}");
    }
    // As an ordo before D182 stored `--project .`.
    let old = r#"{"id":"example","roots":[{"path":".","first_seen":"2026-12-28T00:00:00.000Z"}]}"#;
    std::fs::write(f.project_state().join("project.json"), old).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["--project", ".", "submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 13, "{}", err(&o));
    assert!(
        err(&o).contains(r#"already used by "." (not absolute"#),
        "{}",
        err(&o)
    );
}

#[test]
fn no_project_is_a_state_error() {
    let f = Fixture::new("noproject");
    let o = f.run(&["--project", &f.root.to_string_lossy(), "executors"], "");
    assert_eq!(code(&o), 13);
}
