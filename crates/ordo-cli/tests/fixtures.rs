//! The P1a fixture pipelines (tests/fixtures/pipelines) end to end: check / approve / real /
//! post-check over two execution trees with definitions from a ref (D31), a tree that changes
//! while the run waits (D30, D46), and a reference to a waived gate (D39).

mod common;

use std::path::Path;

use common::{Fixture, code, document_hash, err, record};

const CHANGE: &str = include_str!("../../../tests/fixtures/pipelines/check-approve-real.toml");
const CHECK: &str = include_str!("../../../tests/fixtures/pipelines/check.sh");
const REAL: &str = include_str!("../../../tests/fixtures/pipelines/real.sh");
const WAIVERS: &str = include_str!("../../../tests/fixtures/pipelines/waivers.toml");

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
workdir = 'TREE_A'
git = "git"

[executors.there]
program = 'SH'
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false
workdir = 'TREE_B'
git = "git"

[resources]
allowed = ["host:*"]

[policy.definitions]
ref = "main"
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 40
[policy.release]
default = "required"
"#;

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{e}"));
    for item in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{e}")) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let target = to.join(item.file_name());
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            copy_dir(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), &target).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// The definitions repo (tree `here`) with everything committed on `main`, and a second
/// clone of it (tree `there`), both at the same commit.
fn two_clones(f: &Fixture) -> std::path::PathBuf {
    let there = f.root.join("there");
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)
        .map_or_else(|| "sh".to_owned(), |p| slash(&p));
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let project = PROJECT
        .replace("SH", &sh)
        .replace("OS", os)
        .replace("TREE_A", &slash(&f.repo()))
        .replace("TREE_B", &slash(&there));
    f.put(".ordo/project.toml", &project);
    f.put(".ordo/pipelines/change.toml", CHANGE);
    f.put(".ordo/pipelines/waivers.toml", WAIVERS);
    f.put(".ordo/scripts/check.sh", CHECK);
    f.put(".ordo/scripts/real.sh", REAL);
    f.put(".ordo/targets/alpha", "");
    f.commit_all();
    copy_dir(&f.repo(), &there);
    there
}

fn last_hash(text: &str, label: &str) -> String {
    let at = text
        .rfind(label)
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    text[at + label.len()..].chars().take(64).collect()
}

fn head(f: &Fixture, dir: &Path) -> String {
    String::from_utf8_lossy(&f.git_at(dir, &["rev-parse", "HEAD"]))
        .trim()
        .to_owned()
}

#[test]
fn check_approve_real_post_check_runs_over_two_clones_at_the_definitions_commit() {
    let f = Fixture::new("fx-change");
    let there = two_clones(&f);
    let commit = head(&f, &f.repo());
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("definitions: main at {commit}")),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    assert!(text.contains("checking alpha"), "{text}");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["definition"]["source"], "ref");
    assert_eq!(r["definition"]["commit"], commit.as_str());
    assert!(
        r["definition"]["blobs"][".ordo/scripts/check.sh"].is_string(),
        "{}",
        r["definition"]
    );
    let heads: Vec<&str> = r["trees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["head"].as_str())
        .collect();
    assert_eq!(heads, [commit.as_str(), commit.as_str()], "{}", r["trees"]);
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["check", "review", "real", "post-check"]);
    assert!(
        steps[2]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("plan-alpha")
    );
    assert_eq!(steps[2]["gates"][0]["resolved"]["eq"], "3");
    assert_eq!(steps[3]["executor"], "there");
    assert_eq!(steps[3]["outcome"], "passed");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(head(&f, &there), commit);
}

#[test]
fn a_tree_not_at_the_definitions_commit_refuses_the_run_d31() {
    let f = Fixture::new("fx-head");
    let there = two_clones(&f);
    f.git(&["commit", "-q", "--allow-empty", "-m", "newer"]);
    let o = f.run(&["start", "change", "--input", "target=alpha"], "");
    // `start` refuses in a non-terminal context first; run it in a terminal.
    assert_eq!(code(&o), 14, "{}", err(&o));
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("policy-head");
    assert!(text.contains(&head(&f, &there)), "{text}");
    assert!(text.contains(&head(&f, &f.repo())), "{text}");
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["reason"], "policy-head");
}

#[test]
fn a_tree_that_changes_while_the_run_waits_fails_it_and_offers_finally_steps_d30_d46() {
    let f = Fixture::new("fx-changed");
    let there = two_clones(&f);
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    f.git_at(&there, &["commit", "-q", "--allow-empty", "-m", "moved"]);
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    pty.expect("TREE CHANGED since approval: finally step report");
    pty.type_line("n");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(r["reason"], "tree-changed");
    let ids: Vec<&str> = r["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str())
        .collect();
    assert_eq!(ids, ["check", "review"], "the real step never started");
    assert_eq!(r["finally"][0]["outcome"], "skipped");
}

#[test]
fn an_accepted_finally_offer_is_offered_again_when_the_tree_moved_meanwhile_d123() {
    let f = Fixture::new("fx-again");
    let there = two_clones(&f);
    let mut pty = f.pty(&["start", "change", "--input", "target=alpha"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step review: type");
    let move_tree = |m: &str| f.git_at(&there, &["commit", "-q", "--allow-empty", "-m", m]);
    move_tree("one");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    pty.expect("TREE CHANGED since approval: finally step report");
    pty.expect("run finally step report");
    // The offer names the tree it covers; then the tree moves while it is open.
    let shown = head(&f, &there);
    assert!(pty.text().contains(&format!("HEAD {shown}")));
    move_tree("two");
    pty.type_line("y");
    pty.expect("TREE CHANGED since you accepted: finally step report is offered again");
    pty.expect(&format!("HEAD {}", head(&f, &there)));
    pty.type_line("y");
    // Unchanged since the second offer: it runs, although it still differs from the approval.
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    assert_eq!(pty.text().matches("run finally step report").count(), 2);
    let r = record(&f);
    assert_eq!(r["reason"], "tree-changed");
    assert_eq!(r["finally"][0]["outcome"], "passed", "{r}");
    let whats: Vec<&str> = r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["what"].as_str())
        .filter(|w| w.starts_with("finally:"))
        .collect();
    assert_eq!(whats, ["finally:report", "finally:report"]);
}

#[test]
fn a_gate_that_refers_to_a_waived_value_is_marked_input_waived_d39() {
    let f = Fixture::new("fx-waivers");
    two_clones(&f);
    let mut pty = f.pty(&["start", "waivers"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("measure: gate count failed and is waivable");
    pty.type_line("eight is expected here");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["steps"][1]["gates"][0]["resolved"]["eq"], "8");
    assert_eq!(r["steps"][1]["gates"][0]["input_waived"], true);
    assert_eq!(r["steps"][1]["outcome"], "passed");
}
