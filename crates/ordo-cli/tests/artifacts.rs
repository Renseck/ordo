//! Artifacts end to end (spec 11.8, D42, D43, D84): the run directory, `ORDO_ARTIFACTS` and
//! `ORDO_ARTIFACT_<NAME>`, hashing at step end, re-hashing before a consumer.

mod common;

use common::{Fixture, document_hash, record};

const FLOW: &str = r#"schema = 1
id = "art"
kind = "pipeline"
title = "artifacts"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "make"
  type = "run"
  executor = "sh"
  script = "printf 'abc\\n' > \"$ORDO_ARTIFACT_PLAN\""
  produces = [{ name = "plan", path = "plan.bin" }]
  no_gates = "writes the plan"
  [[stages.steps]]
  id = "touch"
  type = "run"
  executor = "sh"
  script = "TOUCH"
  no_gates = "maybe changes the plan"
  [[stages.steps]]
  id = "use"
  type = "run"
  executor = "sh"
  script = "read -r body < \"$ORDO_ARTIFACT_PLAN\"\nordo_gate body \"$body\""
  consumes = ["plan"]
  gates = [{ name = "body", eq = "abc" }]
"#;

/// The artifact root as both namespaces see it (a local executor: the same path).
fn root(f: &Fixture) -> String {
    f.root
        .join("artifacts")
        .to_string_lossy()
        .replace('\\', "/")
}

fn with_artifacts(f: &Fixture, touch: &str) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let root = root(f);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    f.edit_project(
        "[executors.box]\n",
        &format!("[executors.sh.artifacts]\nroot = '{root}'\nconsole_root = '{root}'\n\n[executors.box]\n"),
    );
    f.put(".ordo/pipelines/art.toml", &FLOW.replace("TOUCH", touch));
}

fn start(f: &Fixture) -> (u32, String) {
    let mut pty = f.pty(&["start", "art"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let rc = pty.wait();
    (rc, pty.text())
}

#[test]
fn a_produced_artifact_is_hashed_and_its_consumer_reads_it() {
    let f = Fixture::new("artok");
    with_artifacts(&f, "true");
    let (rc, text) = start(&f);
    assert_eq!(rc, 0, "{text}");
    let r = record(&f);
    assert_eq!(r["state"], "succeeded", "{r}");
    let abc = "edeaaff3f1774ad2888673770c6d64097e391bc362d7d6fb34982ddf0efd18cb";
    assert_eq!(r["steps"][0]["artifacts"][0]["sha256"], abc);
    assert_eq!(r["steps"][0]["artifacts"][0]["role"], "produced");
    assert_eq!(r["steps"][2]["artifacts"][0]["role"], "consumed");
    assert_eq!(r["steps"][2]["artifacts"][0]["sha256"], abc);
    let run = r["run"].as_str().unwrap_or_default();
    let step_text = r["steps"][0]["text"].as_str().unwrap_or_default();
    assert!(
        step_text.contains(&format!("{}/{run}/plan.bin", root(&f))),
        "{step_text}"
    );
    assert!(
        f.root
            .join("artifacts")
            .join(run)
            .join("plan.bin")
            .is_file()
    );
}

#[test]
fn a_changed_artifact_fails_its_consumer_before_it_runs() {
    let f = Fixture::new("artchanged");
    with_artifacts(&f, "printf abd > \\\"$ORDO_ARTIFACTS/plan.bin\\\"");
    let (rc, text) = start(&f);
    assert_ne!(rc, 0, "{text}");
    let r = record(&f);
    assert_eq!(r["state"], "failed", "{r}");
    assert_eq!(r["steps"][2]["reason"], "artifact-missing", "{r}");
    assert!(r["steps"][2]["started"].is_null(), "nothing was spawned");
    let warnings = r["steps"][2]["warnings"].to_string();
    assert!(warnings.contains("the sha256 changed"), "{warnings}");
}

#[test]
fn a_missing_artifact_fails_its_producer_d42() {
    let f = Fixture::new("artmissing");
    with_artifacts(&f, "true");
    let text = FLOW.replace("printf 'abc\\\\n' > \\\"$ORDO_ARTIFACT_PLAN\\\"", "true");
    f.put(".ordo/pipelines/art.toml", &text.replace("TOUCH", "true"));
    let (rc, out) = start(&f);
    assert_ne!(rc, 0, "{out}");
    let r = record(&f);
    assert_eq!(r["steps"][0]["reason"], "artifact-missing", "{r}");
    assert_eq!(r["steps"][0]["outcome"], "failed");
}

#[test]
fn a_missing_console_root_refuses_the_run_before_approval_d84() {
    let f = Fixture::new("artnoroot");
    with_artifacts(&f, "true");
    std::fs::remove_dir_all(f.root.join("artifacts")).unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["start", "art"]);
    let text = pty.expect("console_root");
    assert_eq!(pty.wait(), 10, "{text}");
}
