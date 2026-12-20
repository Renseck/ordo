//! The P1b fixture pipelines (tests/fixtures/pipelines) end to end, over captured tool output
//! (tests/fixtures/parsers): plan / approve / apply with stub terraform, check / approve /
//! real / post-check with ansible recaps, and a rotation over a multi choice whose obligation
//! stays open when the run stops half-way. Blackout wait and override: tests/blackout.rs.

mod common;

use std::path::Path;

use common::{Fixture, document_hash};
use serde_json::Value;

const PLAN_APPLY: &str = include_str!("../../../tests/fixtures/pipelines/plan-approve-apply.toml");
const TF_PLAN: &str = include_str!("../../../tests/fixtures/pipelines/tf-plan.sh");
const TF_SHOW: &str = include_str!("../../../tests/fixtures/pipelines/tf-show.sh");
const TF_APPLY: &str = include_str!("../../../tests/fixtures/pipelines/tf-apply.sh");
const CONVERGE: &str = include_str!("../../../tests/fixtures/pipelines/converge.toml");
const ANSIBLE_CHECK: &str = include_str!("../../../tests/fixtures/pipelines/ansible-check.sh");
const ANSIBLE_RUN: &str = include_str!("../../../tests/fixtures/pipelines/ansible-run.sh");
const ANSIBLE_RERUN: &str = include_str!("../../../tests/fixtures/pipelines/ansible-rerun.sh");
const ROTATION: &str = include_str!("../../../tests/fixtures/pipelines/rotation.toml");

const PLAN_TXT: &str =
    include_str!("../../../tests/fixtures/parsers/terraform-1.16.4/01-create-plan.txt");
const SHOW_JSON: &str =
    include_str!("../../../tests/fixtures/parsers/terraform-1.16.4/01-create-show.json");
const APPLY_TXT: &str =
    include_str!("../../../tests/fixtures/parsers/terraform-1.16.4/01-create-apply.txt");
const CHECK_TXT: &str =
    include_str!("../../../tests/fixtures/parsers/ansible-core-2.21.4/11-ansible-check-diff.txt");
const RUN_TXT: &str =
    include_str!("../../../tests/fixtures/parsers/ansible-core-2.21.4/12-ansible-run.txt");
const RERUN_TXT: &str =
    include_str!("../../../tests/fixtures/parsers/ansible-core-2.21.4/13-ansible-rerun.txt");

const PROJECT: &str = r#"schema = 1
id = "example"
name = "Example"
pipelines = [".ordo/pipelines/*.toml"]

[executors.here]
program = 'SH'
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false
workdir = 'TREE'
git = "git"
[executors.here.artifacts]
root = 'ARTIFACTS'
console_root = 'ARTIFACTS'

[resources]
allowed = ["host:*"]

[policy.definitions]
ref = "main"
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 60
[policy.release]
default = "required"
"#;

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The repo with the P1b fixture pipelines, their scripts and the captured output committed on
/// `main`; targets `alpha` and `beta`.
fn setup(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    let artifacts = f.root.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap_or_else(|e| panic!("{e}"));
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)
        .map_or_else(|| "sh".to_owned(), |p| slash(&p));
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let project = PROJECT
        .replace("SH", &sh)
        .replace("OS", os)
        .replace("TREE", &slash(&f.repo()))
        .replace("ARTIFACTS", &slash(&artifacts));
    f.put(".ordo/project.toml", &project);
    for (path, text) in [
        (".ordo/pipelines/plan-apply.toml", PLAN_APPLY),
        (".ordo/pipelines/converge.toml", CONVERGE),
        (".ordo/pipelines/rotation.toml", ROTATION),
        (".ordo/scripts/tf-plan.sh", TF_PLAN),
        (".ordo/scripts/tf-show.sh", TF_SHOW),
        (".ordo/scripts/tf-apply.sh", TF_APPLY),
        (".ordo/scripts/ansible-check.sh", ANSIBLE_CHECK),
        (".ordo/scripts/ansible-run.sh", ANSIBLE_RUN),
        (".ordo/scripts/ansible-rerun.sh", ANSIBLE_RERUN),
        (".ordo/fixtures/terraform/plan.txt", PLAN_TXT),
        (".ordo/fixtures/terraform/show.json", SHOW_JSON),
        (".ordo/fixtures/terraform/apply.txt", APPLY_TXT),
        (".ordo/fixtures/ansible/check.txt", CHECK_TXT),
        (".ordo/fixtures/ansible/run.txt", RUN_TXT),
        (".ordo/fixtures/ansible/rerun.txt", RERUN_TXT),
        (".ordo/targets/alpha", ""),
        (".ordo/targets/beta", ""),
    ] {
        f.put(path, text);
    }
    f.commit_all();
    f
}

fn last_hash(text: &str, label: &str) -> String {
    let at = text
        .rfind(label)
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    text[at + label.len()..].chars().take(64).collect()
}

/// The record of the run that `text` names as ended.
fn record_of(f: &Fixture, text: &str) -> Value {
    let run = text
        .lines()
        .find_map(|l| {
            let l = l.trim();
            l.starts_with("r-")
                .then(|| l.split(':').next().unwrap_or(l).to_owned())
        })
        .unwrap_or_else(|| panic!("no run in {text}"));
    let path = f
        .project_state()
        .join("runs")
        .join(&run)
        .join("record.json");
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn gates(step: &Value) -> Vec<(String, String)> {
    step["gates"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            (
                g["name"].as_str().unwrap_or_default().to_owned(),
                g["result"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn all_passed(step: &Value) {
    assert_eq!(step["outcome"], "passed", "{step}");
    for (name, result) in gates(step) {
        assert_eq!(result, "pass", "gate {name} in {step}");
    }
}

#[test]
fn plan_approve_apply_with_stub_terraform_parses_the_captured_plan_and_apply() {
    let f = setup("fx-plan-apply");
    let mut pty = f.pty(&["start", "plan-apply", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains("parser 1 terraform-plan on artifact plan"),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step approve: type");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record_of(&f, &pty.text());
    assert_eq!(r["state"], "succeeded", "{r}");
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    all_passed(&steps[0]);
    assert_eq!(steps[0]["parsed"]["tf.add"], "5", "{}", steps[0]);
    all_passed(&steps[2]);
    assert_eq!(steps[2]["parsed"]["tf_apply.added"], "5", "{}", steps[2]);
    assert_eq!(r["finally"][0]["outcome"], "passed", "{r}");
    let run = r["run"].as_str().unwrap_or_default();
    assert!(
        !f.root
            .join("artifacts")
            .join(run)
            .join("plan.json")
            .exists(),
        "the sensitive plan is deleted after its last consumer"
    );
}

#[test]
fn check_approve_real_post_check_gates_on_the_captured_ansible_recaps() {
    let f = setup("fx-converge");
    let mut pty = f.pty(&["start", "converge", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record_of(&f, &pty.text());
    assert_eq!(r["state"], "succeeded", "{r}");
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["check", "review", "real", "post-check"]);
    all_passed(&steps[0]);
    assert_eq!(
        steps[0]["parsed"]["ansible.total.changed"], "2",
        "{}",
        steps[0]
    );
    all_passed(&steps[2]);
    assert_eq!(
        steps[2]["parsed"]["ansible.total.changed"], "14",
        "{}",
        steps[2]
    );
    all_passed(&steps[3]);
    assert_eq!(
        steps[3]["parsed"]["ansible.total.changed"], "12",
        "{}",
        steps[3]
    );
}

fn open_obligations(f: &Fixture) -> Vec<String> {
    let o = f.run(&["status", "--json"], "");
    let v: Value = serde_json::from_str(&common::out(&o)).unwrap_or_default();
    v["obligations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_rotation_over_a_multi_choice_opens_and_closes_its_obligation() {
    let f = setup("fx-rotation");
    let args = [
        "start",
        "rotation",
        "--input",
        "hosts=beta",
        "--input",
        "hosts=alpha",
    ];
    let mut pty = f.pty(&args);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step confirm: type");
    assert!(text.contains("new key issued on alpha"), "{text}");
    assert_eq!(open_obligations(&f), ["rotation:old-key-live"]);
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record_of(&f, &pty.text());
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["obligations"]["opened"][0], "rotation:old-key-live");
    assert_eq!(r["obligations"]["closed"][0], "rotation:old-key-live");
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    assert_eq!(
        gates(&steps[2]),
        [("retired".to_owned(), "pass".to_owned())]
    );
    assert_eq!(
        r["finally"][0]["outcome"], "passed",
        "an offer step runs after success"
    );
    assert!(open_obligations(&f).is_empty());
}

#[test]
fn a_rotation_declined_half_way_leaves_its_obligation_open_and_offers_the_report() {
    let f = setup("fx-rotation-stop");
    let mut pty = f.pty(&["start", "rotation", "--input", "hosts=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step confirm: type");
    pty.type_line("n");
    pty.expect("run finally step report");
    pty.type_line("y");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record_of(&f, &pty.text());
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "declined", "{r}");
    assert_eq!(r["finally"][0]["outcome"], "passed", "{r}");
    assert_eq!(open_obligations(&f), ["rotation:old-key-live"]);
    let o = f.run(&["status"], "");
    assert!(
        common::out(&o).contains("OBLIGATION OPEN: rotation:old-key-live"),
        "{}",
        common::out(&o)
    );
}
