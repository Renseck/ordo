//! Definitions (spec 7.1, 14.2, D32, D51): pipelines and their scripts come from the policy ref
//! when it is set, from the working tree otherwise; one invalid pipeline refuses every command.

mod common;

use common::{Fixture, code, err};

const PIPELINE: &str = r#"schema = 1
id = "hello"
kind = "pipeline"
title = "hello"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "say"
  type = "run"
  executor = "sh"
  file = ".ordo/scripts/say.sh"
  no_gates = "demo"
"#;

const BLOCK: &str =
    r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"true","no_gates":"demo"}"#;

fn with_pipelines(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/hello.toml", PIPELINE);
    f.put(".ordo/scripts/say.sh", "echo hello\n");
}

#[test]
fn without_a_ref_an_invalid_pipeline_refuses_even_submit_block() {
    let f = Fixture::new("defs-worktree");
    with_pipelines(&f);
    let ok = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&ok), 0, "{}", err(&ok));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace("kind", "knd"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}

#[test]
fn without_a_ref_a_missing_script_or_a_path_outside_ordo_is_invalid() {
    let f = Fixture::new("defs-paths");
    with_pipelines(&f);
    std::fs::remove_file(f.repo().join(".ordo/scripts/say.sh")).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace(".ordo/scripts/say.sh", "../say.sh"),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
}

#[test]
fn with_a_ref_the_committed_definitions_are_used_and_the_worktree_is_not() {
    let f = Fixture::new("defs-ref");
    with_pipelines(&f);
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let script = f.repo().join(".ordo/scripts/say.sh");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    f.commit_all();
    f.put(".ordo/scripts/say.sh", "echo hello\n");
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "the script is not in the commit: {}", err(&o));
    assert!(err(&o).contains(".ordo/scripts/say.sh"), "{}", err(&o));
    f.commit_all();
    f.put(".ordo/pipelines/hello.toml", "not toml [");
    std::fs::remove_file(&script).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 0, "{}", err(&o));
    f.commit_all();
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(
        err(&o).contains(".ordo/pipelines/hello.toml"),
        "{}",
        err(&o)
    );
}

#[test]
fn a_semantic_error_is_exit_10_and_a_forbidden_script_exit_11_for_every_command() {
    let f = Fixture::new("defs-checks");
    with_pipelines(&f);
    f.put(
        ".ordo/pipelines/hello.toml",
        &PIPELINE.replace("no_gates = \"demo\"", "no_gates = \"\""),
    );
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 10, "{}", err(&o));
    assert!(err(&o).contains("step say"), "{}", err(&o));
    f.put(".ordo/pipelines/hello.toml", PIPELINE);
    f.put(".ordo/scripts/say.sh", "sops -d secrets.yaml\n");
    let o = f.run(&["submit", "block", "-"], BLOCK);
    assert_eq!(code(&o), 11, "{}", err(&o));
}

/// Starts `approve` without an id and stops at the queue's prompt, so that the definitions can
/// change between the client's start and the take.
fn at_the_queue(f: &Fixture) -> (String, common::Pty) {
    let id = common::submit(f, BLOCK);
    let pty = f.pty(&["approve"]);
    pty.expect("number (empty to quit)");
    (id, pty)
}

#[test]
fn definitions_that_no_longer_load_leave_the_entry_queued_d129() {
    let f = Fixture::new("defs-reread");
    for (from, to, exit, why) in [
        ("max_lines = 40", "max_lines = \"x\"", 10, "project.toml"),
        (
            "id = \"example\"",
            "id = \"other\"",
            13,
            "the project id changed from example to other",
        ),
    ] {
        let (id, mut pty) = at_the_queue(&f);
        f.edit_project(from, to);
        pty.type_line("1");
        assert_eq!(pty.wait(), exit, "{}", pty.text());
        assert!(pty.text().contains(why), "{}", pty.text());
        f.edit_project(to, from);
        let o = f.run(&["withdraw", &id], "");
        assert_eq!(code(&o), 0, "still queued: {}", err(&o));
    }
    assert!(!f.project_state().join("runs").exists(), "a run was made");
}

#[test]
fn a_take_uses_the_definitions_as_they_are_then_d129() {
    let f = Fixture::new("defs-moved");
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let head = || {
        String::from_utf8_lossy(&f.git(&["rev-parse", "main"]))
            .trim()
            .to_owned()
    };
    let before = head();
    let (_, mut pty) = at_the_queue(&f);
    f.put("later.txt", "x");
    f.commit_all();
    assert_ne!(head(), before);
    pty.type_line("1");
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("definitions: main at {}", head())),
        "{text}"
    );
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
}

#[test]
fn a_block_whose_preparation_fails_after_the_take_ends_rejected_d134() {
    let f = Fixture::new("defs-prepare");
    let id = common::submit(&f, BLOCK);
    let repo = f.repo().to_string_lossy().replace('\\', "/");
    f.edit_project(
        "[executors.box]\n",
        &format!("workdir = \"{repo}\"\ngit = \"ordo-no-such-git\"\n\n[executors.box]\n"),
    );
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 13, "{}", pty.text());
    assert!(pty.text().contains("invalid: "), "{}", pty.text());
    let record = common::record(&f);
    assert_eq!(record["state"], "rejected", "{record}");
    assert_eq!(record["reason"], "invalid", "{record}");
    assert_eq!(
        record["definition"]["submission_sha256"]
            .as_str()
            .map(str::len),
        Some(64)
    );
    let queue = f.project_state().join("queue");
    let left = std::fs::read_dir(&queue).map(Iterator::count).unwrap_or(0);
    assert_eq!(left, 0, "the entry is still taken");
}

/// A dirty tree is one kind of refusal, a check of it that failed another (D169).
#[test]
fn a_dirty_tree_and_a_check_that_failed_have_reasons_of_their_own() {
    let f = Fixture::new("defs-dirty");
    let repo = f.repo().to_string_lossy().replace('\\', "/");
    f.edit_project(
        "[executors.box]\n",
        &format!("workdir = \"{repo}\"\ngit = \"git\"\n\n[executors.box]\n"),
    );
    f.edit_project(
        "[policy.adhoc]\ndirty = \"flag\"",
        "[policy.adhoc]\ndirty = \"refuse\"",
    );
    f.put("settings.conf", "a\n");
    f.commit_all();
    let refused = || {
        let id = common::submit(&f, BLOCK);
        let mut pty = f.pty(&["approve", &id]);
        assert_eq!(pty.wait(), 11, "{}", pty.text());
        let v = f.run(&["show", &id, "--json"], "");
        let v: serde_json::Value =
            serde_json::from_str(&common::out(&v)).unwrap_or_else(|e| panic!("{e}"));
        v["reason"].as_str().unwrap_or_default().to_owned()
    };
    f.put("settings.conf", "another\n");
    assert_eq!(refused(), "policy-dirty");
    f.put("settings.conf", "a\n");
    // Without an index git cannot tell what is dirty.
    f.put(".git/index", "no index");
    assert_eq!(refused(), "policy-dirty-check-failed");
}
