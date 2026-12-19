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
