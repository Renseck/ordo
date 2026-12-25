//! Recovery runs end to end (spec 11.6, D47, D91, D92): the operator client dies during a
//! finally step; the next operator-client start offers the finally steps that did not end, from
//! the stored approval document, with the vars from the journal; approving runs them in a new
//! run, declining ends that run `rejected`, `declined`; the interrupted run is offered once.

mod common;

use common::{Fixture, document_hash};

const PIPE: &str = r#"schema = 1
id = "crash"
kind = "pipeline"
title = "crash"
locks = ["host:crash"]
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "ordo_set x seven"
  sets = ["x"]
  no_gates = "demo"
[[finally]]
id = "first"
type = "run"
when = "always"
executor = "sh"
script = "echo first done"
no_gates = "cleanup"
[[finally]]
id = "hang"
type = "run"
when = "always"
executor = "sh"
script = '''
echo "hang got $ORDO_VAR_MAIN_X"
while [ ! -e "STOP-$ORDO_RUN_ID" ] && [ ! -e 'STOP-all' ]; do :; done
'''
no_gates = "cleanup"
"#;

/// The marker that ends `hang` in run `run` (`all`: in every run from now on).
fn stop(f: &Fixture, run: &str) {
    std::fs::write(f.root.join(format!("stop-{run}")), "").unwrap_or_else(|e| panic!("{e}"));
}

/// Kills the operator client in `pty` once `needle` shows, and ends that run's `hang`.
fn kill_at(f: &Fixture, pty: &mut common::Pty, needle: &str, run: &str) {
    pty.expect(needle);
    pty.kill();
    stop(f, run);
}

fn run_ids(f: &Fixture) -> Vec<String> {
    let mut runs: Vec<String> = std::fs::read_dir(f.project_state().join("runs"))
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    runs.sort();
    runs
}

/// Defines the pipeline `crash`.
fn define(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    f.put(".ordo/pipelines/crash.toml", &PIPE.replace("STOP", &stop));
}

/// Starts `crash`, kills the operator client while `hang` runs, and lets the loop end. Returns
/// the interrupted run's id.
fn crash(f: &Fixture) -> String {
    define(f);
    let mut pty = f.pty(&["start", "crash"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("hang got seven");
    let runs = run_ids(f);
    assert_eq!(runs.len(), 1, "{runs:?}");
    kill_at(f, &mut pty, "hang got seven", &runs[0]);
    runs[0].clone()
}

fn status(f: &Fixture, run: &str) -> serde_json::Value {
    let o = f.run(&["status", run, "--json"], "");
    serde_json::from_str(&common::out(&o)).unwrap_or_else(|e| panic!("{e}: {}", common::out(&o)))
}

fn records(f: &Fixture) -> Vec<serde_json::Value> {
    std::fs::read_dir(f.project_state().join("runs"))
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .filter_map(|e| std::fs::read_to_string(e.path().join("record.json")).ok())
        .map(|t| serde_json::from_str(&t).unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

#[test]
fn a_crashed_runs_unfinished_finally_steps_are_offered_and_run_once_d47_d91() {
    let f = Fixture::new("recover");
    let crashed = crash(&f);
    stop(&f, "all");
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {crashed}")),
        "{text}"
    );
    assert!(text.contains("already ran: first: "), "{text}");
    assert!(
        text.contains("IN FLIGHT when the operator client died: hang"),
        "{text}"
    );
    assert!(text.contains("var main.x = \"seven\""), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let text = pty.text();
    assert!(text.contains("hang got seven"), "{text}");
    assert!(
        !text.contains(&format!("ORDO_RUN_ID='{crashed}'")),
        "{text}"
    );
    let recovery = status(&f, &crashed)["recovered_by"]
        .as_str()
        .unwrap_or_else(|| panic!("no recovered_by"))
        .to_owned();
    let all = records(&f);
    let rec = all
        .iter()
        .find(|r| r["run"] == recovery.as_str())
        .unwrap_or_else(|| panic!("no record of {recovery}: {all:?}"));
    assert_eq!(rec["definition"]["source"], "recovery", "{rec}");
    assert_eq!(rec["definition"]["recovers"], crashed.as_str(), "{rec}");
    let ids: Vec<&str> = rec["finally"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str())
        .collect();
    assert_eq!(ids, ["hang"], "{rec}");
    let ran = rec["finally"][0]["text"].as_str().unwrap_or_default();
    assert!(ran.contains(&format!("ORDO_RUN_ID='{recovery}'")), "{ran}");
    assert!(ran.contains("ORDO_VAR_MAIN_X='seven'"), "{ran}");
    // Offered once: the next operator-client start offers nothing.
    let mut again = f.pty(&["approve"]);
    let text = again.expect("the queue is empty");
    assert!(!text.contains("RECOVERY"), "{text}");
    assert_eq!(again.wait(), 0);
}

#[test]
fn a_declined_recovery_ends_rejected_declined_and_is_not_offered_again_d91() {
    let f = Fixture::new("recdecl");
    let crashed = crash(&f);
    let mut pty = f.pty(&["approve"]);
    pty.expect("approve: type the first 8 hex digits");
    pty.type_line("n");
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0);
    let recovery = status(&f, &crashed)["recovered_by"]
        .as_str()
        .unwrap_or_else(|| panic!("no recovered_by"))
        .to_owned();
    let s = status(&f, &recovery);
    assert_eq!(s["state"], "rejected", "{s}");
    assert_eq!(s["reason"], "declined", "{s}");
    let o = f.run(&["status", &crashed], "");
    assert!(
        common::out(&o).contains(&format!("recovered by: {recovery}")),
        "{}",
        common::out(&o)
    );
    let mut again = f.pty(&["approve"]);
    let text = again.expect("the queue is empty");
    assert!(!text.contains("RECOVERY"), "{text}");
    assert_eq!(again.wait(), 0);
}

#[test]
fn stored_locks_that_do_not_parse_refuse_the_recovery_with_the_reason() {
    let f = Fixture::new("reclocks");
    let crashed = crash(&f);
    let dir = f.project_state().join("runs").join(&crashed);
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let (doc, journal) = (read("approval.json"), read("events.jsonl"));
    let mut v: serde_json::Value = serde_json::from_str(&doc).unwrap_or_else(|e| panic!("{e}"));
    v["locks"] = "host:a".into();
    let broken = v.to_string();
    let sha = |s: &str| ordo_exec::process::sha256_hex(s.as_bytes());
    // The hash still matches, so only the field itself can stop the recovery.
    let journal = journal.replace(&sha(&doc), &sha(&broken));
    assert!(journal.contains(&sha(&broken)));
    for (name, text) in [("approval.json", &broken), ("events.jsonl", &journal)] {
        std::fs::write(dir.join(name), text).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("the queue is empty");
    assert!(
        text.contains("no recovery offered: the stored pipeline locks do not parse"),
        "{text}"
    );
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(run_ids(&f), [crashed]);
}

#[test]
fn a_client_that_dies_during_the_offer_leaves_the_run_to_be_offered_again_d91() {
    let f = Fixture::new("recoffer");
    let crashed = crash(&f);
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {crashed}")),
        "{text}"
    );
    pty.kill();
    assert_eq!(
        run_ids(&f),
        std::slice::from_ref(&crashed),
        "no run was created"
    );
    assert!(status(&f, &crashed)["recovered_by"].is_null());
    stop(&f, "all");
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {crashed}")),
        "offered again: {text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert!(status(&f, &crashed)["recovered_by"].is_string());
}

#[test]
fn a_recovery_run_that_dies_is_itself_recovered_with_the_vars_d47_d91() {
    let f = Fixture::new("recchain");
    let crashed = crash(&f);
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("hang got seven");
    let second: Vec<String> = run_ids(&f).into_iter().filter(|r| r != &crashed).collect();
    assert_eq!(second.len(), 1, "{second:?}");
    let second = second[0].clone();
    assert_eq!(
        status(&f, &crashed)["recovered_by"],
        second.as_str(),
        "named once the approval is stored"
    );
    kill_at(&f, &mut pty, "hang got seven", &second);
    stop(&f, "all");
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {second}")),
        "{text}"
    );
    assert!(text.contains("var main.x = \"seven\""), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let third = status(&f, &second)["recovered_by"]
        .as_str()
        .unwrap_or_else(|| panic!("no recovered_by"))
        .to_owned();
    let all = records(&f);
    let rec = all
        .iter()
        .find(|r| r["run"] == third.as_str())
        .unwrap_or_else(|| panic!("no record of {third}: {all:?}"));
    assert_eq!(rec["state"], "succeeded", "{rec}");
    assert_eq!(rec["definition"]["recovers"], second.as_str(), "{rec}");
    let ran = rec["finally"][0]["text"].as_str().unwrap_or_default();
    assert!(ran.contains("ORDO_VAR_MAIN_X='seven'"), "{ran}");
    let mut again = f.pty(&["approve"]);
    let text = again.expect("the queue is empty");
    assert!(!text.contains("RECOVERY"), "{text}");
    assert_eq!(again.wait(), 0);
}

/// Holds the pipeline's lock, so a run of it is approved and starts nothing. A client that was
/// killed can have it for a moment still.
fn hold(f: &Fixture) -> ordo_store::locks::HeldLocks {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match ordo_store::locks::acquire_all(&f.project_state(), &["host:crash".to_owned()]) {
            Ok(held) => return held,
            Err(e) => assert!(std::time::Instant::now() < end, "{e}"),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_recovery_run_that_died_before_its_first_step_is_offered_in_turn_d156() {
    let f = Fixture::new("recwaits");
    let crashed = crash(&f);
    stop(&f, "all");
    let held = hold(&f);
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("blocked: lock host:crash");
    pty.kill();
    drop(held);
    let second: Vec<String> = run_ids(&f).into_iter().filter(|r| r != &crashed).collect();
    assert_eq!(second.len(), 1, "{second:?}");
    let journal = f.project_state().join("runs").join(&second[0]);
    let journal = std::fs::read_to_string(journal.join("events.jsonl"));
    let journal = journal.unwrap_or_else(|e| panic!("{e}"));
    assert!(journal.contains("\"approved\"") && !journal.contains("step-started"));

    // The run it recovers is not offered again, so only its own offer brings the clean-up.
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    let offered = format!("RECOVERY of interrupted run {}", second[0]);
    assert!(text.contains(&offered), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert!(pty.text().contains("hang got seven"), "{}", pty.text());
}

#[test]
fn a_run_that_started_no_step_is_not_offered_d156() {
    let f = Fixture::new("recnone");
    define(&f);
    let held = hold(&f);
    let mut pty = f.pty(&["start", "crash"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("blocked: lock host:crash");
    pty.kill();
    drop(held);
    let run = run_ids(&f).remove(0);
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("the queue is empty");
    assert!(
        text.contains(&format!("{run}: marked interrupted")),
        "{text}"
    );
    assert!(!text.contains("RECOVERY"), "{text}");
    assert_eq!(pty.wait(), 0);
    assert_eq!(status(&f, &run)["reason"], "operator-client-died");
}
