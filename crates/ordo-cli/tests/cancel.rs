//! `ordo cancel` end to end (spec 11.5, D107): a request from a second terminal does at every
//! point what the operator client's own cancel does there, except at a finally offer, which it
//! never answers; and the exits of `ordo cancel` itself.

mod common;

use common::{Fixture, Pty, code, document_hash, err, out, record, submit};
use serde_json::{Value, json};

const LOOP: &str = r#"{"schema":1,"kind":"block","title":"loop","executor":"sh",
  "script":"echo up-$((1 + 1))\nwhile :; do :; done","no_gates":"demo"}"#;

const TTY: &str = r#"{"schema":1,"kind":"block","title":"keys","executor":"box","tty":true,
  "script":"printf '%s> ' st1\nread -r a\nread -r b","no_gates":"demo"}"#;

const WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"soft","executor":"sh",
  "script":"ordo_gate n 8","gates":[{"name":"n","eq":"7","waivable":true}]}"#;

const STEPS: &str = r#"schema = 1
id = "steps"
kind = "pipeline"
title = "steps"
[inputs.count]
type = "int"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "first"
  type = "run"
  executor = "sh"
  script = "echo first"
  no_gates = "demo"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo ran-a"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
script = "echo tidied-$((1 + 1))"
no_gates = "cleanup"
"#;

const LOCKED: &str = r#"schema = 1
id = "locked"
kind = "pipeline"
title = "locked"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo ran-a"
  locks = ["host:a"]
  no_gates = "demo"
"#;

const OFFER: &str = r#"schema = 1
id = "offer"
kind = "pipeline"
title = "offer"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "exit 1"
  no_gates = "demo"
[[finally]]
id = "one"
type = "run"
when = "offer"
executor = "sh"
script = "echo one-$((1 + 1))"
no_gates = "cleanup"
[[finally]]
id = "slow"
type = "run"
when = "offer"
executor = "sh"
script = "echo slow-$((1 + 1))\nwhile :; do :; done"
no_gates = "cleanup"
"#;

fn fixture(tag: &str) -> Fixture {
    let f = Fixture::new(&format!("cancel-{tag}"));
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/steps.toml", STEPS);
    f.put(".ordo/pipelines/locked.toml", LOCKED);
    f.put(".ordo/pipelines/offer.toml", OFFER);
    f
}

fn approve(pty: &mut Pty) {
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
}

/// `ordo cancel <id>`, answered `y`.
fn request(f: &Fixture, id: &str) -> Pty {
    let mut pty = f.pty(&["cancel", id]);
    pty.expect("cancel the run");
    pty.expect("[y/N]");
    pty.type_line("y");
    pty
}

/// `ordo cancel <run>` for a run at its finally step `step`, answered `y`.
fn request_step(f: &Fixture, run: &str, step: &str, before: bool) -> Pty {
    let mut pty = f.pty(&["cancel", run]);
    let text = pty.expect("[y/N]");
    assert!(text.contains("is in its finally phase"), "{text}");
    assert!(
        text.contains(&format!("cancel its finally step {step}")),
        "{text}"
    );
    assert_eq!(text.contains("was already cancelled"), before, "{text}");
    pty.type_line("y");
    pty
}

/// The id of the only run.
fn run_id(f: &Fixture) -> String {
    std::fs::read_dir(f.project_state().join("runs"))
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .next()
        .unwrap_or_default()
}

fn events(f: &Fixture, run: &str) -> Vec<Value> {
    let path = f.project_state().join("runs").join(run);
    std::fs::read_to_string(path.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn requested(f: &Fixture, run: &str) -> Vec<Value> {
    let all = events(f, run);
    all.into_iter()
        .filter(|e| e["ev"] == "cancel-requested")
        .collect()
}

/// Both terminals end with `rc`; the record says the request did it, and `cancel/` is empty.
fn both_end(f: &Fixture, client: &mut Pty, cancel: &mut Pty, rc: u32, state: &str) -> Value {
    assert_eq!(client.wait(), rc, "{}", client.text());
    assert_eq!(cancel.wait(), rc, "{}", cancel.text());
    assert!(
        client.text().contains("not verified"),
        "the requester's labels: {}",
        client.text()
    );
    let r = record(f);
    assert_eq!(r["state"], state, "{r}");
    assert_eq!(r["cancel"]["source"], "request", "{r}");
    assert_eq!(r["cancel"]["requester"]["verified"], false, "{r}");
    let run = r["run"].as_str().unwrap_or_default();
    let journaled = requested(f, run);
    assert_eq!(journaled.len(), 1, "{journaled:?}");
    assert_eq!(journaled[0]["applied"], true);
    let last = events(f, run).pop().unwrap_or_default();
    assert_eq!(last["ev"], "ended");
    let left = std::fs::read_dir(f.project_state().join("cancel")).map(|d| d.count());
    assert_eq!(left.unwrap_or(0), 0);
    r
}

#[test]
fn a_running_pipe_step_is_killed() {
    let f = fixture("pipe");
    let id = submit(&f, LOOP);
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("up-2");
    // Anything but `y` changes nothing.
    let mut no = f.pty(&["cancel", &id]);
    no.expect("[y/N]");
    no.type_line("");
    assert_eq!(no.wait(), 0, "{}", no.text());
    let mut cancel = request(&f, &id);
    let r = both_end(&f, &mut client, &mut cancel, 3, "cancelled");
    assert_eq!(r["steps"][0]["outcome"], "cancelled");
    assert!(!client.text().contains("[y/N]"), "{}", client.text());
    // The end of a run that is over: its state and its code.
    let mut again = f.pty(&["cancel", &id]);
    assert_eq!(again.wait(), 3, "{}", again.text());
    let shown = out(&f.run(&["show", &id], ""));
    assert!(
        shown.contains("cancelled by a cancel request by"),
        "{shown}"
    );
}

#[test]
fn a_tty_step_in_passthrough_is_killed() {
    let f = fixture("tty");
    let id = submit(&f, TTY);
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("st1>");
    let mut cancel = request(&f, &id);
    both_end(&f, &mut client, &mut cancel, 3, "cancelled");
}

#[test]
fn a_request_at_the_run_approval_declines_the_run() {
    let f = fixture("hash");
    let id = submit(&f, LOOP);
    let mut client = f.pty(&["approve", &id]);
    client.expect("approve: type the first 8 hex digits");
    // There is no run yet: only the submission can be named.
    let mut cancel = request(&f, &id);
    let r = both_end(&f, &mut client, &mut cancel, 5, "rejected");
    assert_eq!(r["reason"], "declined");
    assert_eq!(r["approvals"], json!([]));
}

#[test]
fn a_request_at_the_input_form_declines_the_run() {
    let f = fixture("form");
    let o = f.run(&["submit", "pipeline", "steps"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    let id = out(&o).trim().to_owned();
    let mut client = f.pty(&["approve", &id]);
    client.expect("input count (");
    let mut cancel = request(&f, &id);
    let r = both_end(&f, &mut client, &mut cancel, 5, "rejected");
    assert_eq!(r["reason"], "declined");
}

#[test]
fn a_request_at_an_approve_step_cancels_and_the_always_step_runs() {
    let f = fixture("step");
    let mut client = f.pty(&["start", "steps", "--input", "count=1"]);
    approve(&mut client);
    client.expect("approve step ok: type");
    let mut cancel = request(&f, &run_id(&f));
    let r = both_end(&f, &mut client, &mut cancel, 3, "cancelled");
    assert_eq!(r["finally"][0]["outcome"], "passed", "{r}");
    assert!(client.text().contains("tidied-2"), "{}", client.text());
}

#[test]
fn a_request_at_a_waiver_cancels_the_run() {
    let f = fixture("waiver");
    let id = submit(&f, WAIVABLE);
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("note to waive it");
    let mut cancel = request(&f, &id);
    let r = both_end(&f, &mut client, &mut cancel, 3, "cancelled");
    assert_eq!(r["steps"][0]["gates"][0]["result"], "fail", "{r}");
}

#[test]
fn a_request_during_a_lock_wait_or_a_blackout_cancels_the_run() {
    let f = fixture("wait");
    let dir = f.project_state().join("locks");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("host%3Aa.lock"))
        .unwrap_or_else(|e| panic!("{e}"));
    held.lock().unwrap_or_else(|e| panic!("{e}"));
    let mut client = f.pty(&["start", "locked"]);
    approve(&mut client);
    client.expect("lock host:a is held");
    let mut cancel = request(&f, &run_id(&f));
    both_end(&f, &mut client, &mut cancel, 3, "cancelled");
    drop(held);

    let f = fixture("blackout");
    f.edit_project(
        "[resources]\nallowed = [\"host:*\"]\n",
        "[resources]\nallowed = [\"host:*\"]\n[[resources.blackout]]\nresource = \"host:*\"\nweekdays = [\"Mon\", \"Tue\", \"Wed\", \"Thu\", \"Fri\", \"Sat\", \"Sun\"]\nfrom = \"00:00\"\nto = \"23:59\"\ntz = \"UTC\"\nmargin_minutes = 5\n",
    );
    let mut client = f.pty(&["start", "locked"]);
    approve(&mut client);
    client.expect("blocked: blackout on host:a");
    let mut cancel = request(&f, &run_id(&f));
    both_end(&f, &mut client, &mut cancel, 3, "cancelled");
}

#[test]
fn a_finally_offer_is_never_answered_and_the_requester_is_told() {
    let f = fixture("offer");
    let mut client = f.pty(&["start", "offer"]);
    approve(&mut client);
    client.expect("run finally step one");
    let run = run_id(&f);
    let mut cancel = request_step(&f, &run, "one", false);
    cancel.expect("the cancel request was not applied: the run is at a finally offer");
    client.expect("not applied");
    // The question is still open, and `status` and `wait` say so.
    for args in [
        vec!["status", &run, "--json"],
        vec!["wait", &run, "--json", "--timeout", "1s"],
    ] {
        let o = out(&f.run(&args, ""));
        let v: Value = serde_json::from_str(&o).unwrap_or_default();
        assert_eq!(v["state"], "waiting_human", "{args:?}: {o}");
        assert_eq!(v["next"], "finally one", "{args:?}: {o}");
    }
    let journaled = requested(&f, &run);
    assert_eq!(journaled.len(), 1);
    assert_eq!(journaled[0]["applied"], false);
    // The offer is still the operator's to answer.
    client.type_line("y");
    client.expect("one-2");
    client.expect("run finally step slow");
    client.type_line("y");
    client.expect("slow-2");
    // A request while a finally step runs kills that step (D66); the run stays failed.
    let mut second = request_step(&f, &run, "slow", false);
    assert_eq!(client.wait(), 1, "{}", client.text());
    assert_eq!(cancel.wait(), 1, "{}", cancel.text());
    assert_eq!(second.wait(), 1, "{}", second.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(r["finally"][1]["outcome"], "cancelled");
    assert_eq!(r["cancel"]["source"], "request");
}

#[test]
fn a_cancelled_run_s_finally_step_is_cancelled_by_a_second_request_that_names_it() {
    let f = fixture("second");
    let main = OFFER
        .replace("id = \"offer\"", "id = \"twice\"")
        .replace("exit 1", "echo main-$((1 + 1))\\nwhile :; do :; done")
        .replace("when = \"offer\"", "when = \"always\"");
    f.put(".ordo/pipelines/twice.toml", &main);
    let mut client = f.pty(&["start", "twice"]);
    approve(&mut client);
    client.expect("main-2");
    let run = run_id(&f);
    // Asked while the main step runs, answered once the clean-up does.
    let mut late = f.pty(&["cancel", &run]);
    late.expect("cancel the run");
    let mut first = request(&f, &run);
    client.expect("one-2");
    client.expect("slow-2");
    late.type_line("y");
    late.expect("not applied: the run is now at its finally step slow; run ordo cancel again");
    let mut second = request_step(&f, &run, "slow", true);
    for pty in [&mut client, &mut first, &mut late, &mut second] {
        assert_eq!(pty.wait(), 3, "{}", pty.text());
    }
    let r = record(&f);
    assert_eq!(r["state"], "cancelled", "{r}");
    assert_eq!(r["steps"][0]["outcome"], "cancelled");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(r["finally"][1]["outcome"], "cancelled");
    let journaled = requested(&f, &run);
    let applied: Vec<bool> = journaled.iter().map(|e| e["applied"] == true).collect();
    assert_eq!(applied, [true, false, true], "{journaled:?}");
    assert_eq!(journaled[2]["step"], json!({ "n": 3, "id": "slow" }));
    // The record keeps the first cancel.
    let pid = &r["cancel"]["requester"]["pid"];
    assert_eq!(pid, &journaled[0]["pid"], "{r}");
    let at: Vec<Value> = events(&f, &run)
        .into_iter()
        .filter(|e| e["ev"] == "finally-step")
        .map(|e| json!([e["n"], e["id"], e["main"]]))
        .collect();
    assert_eq!(
        at,
        [
            json!([2, "one", "cancelled"]),
            json!([3, "slow", "cancelled"])
        ]
    );
}

#[test]
fn the_operator_client_s_own_cancel_is_recorded_as_its_own() {
    let f = fixture("own");
    let id = submit(&f, LOOP);
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("up-2");
    client.type_bytes(b"\x03");
    client.expect("cancel the run? [y/N]");
    client.type_line("y");
    assert_eq!(client.wait(), 3, "{}", client.text());
    let r = record(&f);
    assert_eq!(r["cancel"]["source"], "console", "{r}");
    assert!(r["cancel"].get("requester").is_none(), "{r}");
}

#[test]
fn what_cannot_be_cancelled_says_so_with_its_own_exit() {
    let f = fixture("exits");
    let id = submit(&f, LOOP);
    assert_eq!(code(&f.run(&["cancel", &id], "")), 14);
    for unknown in ["r-20260101T000000Z-00aa", "s-20260101T000000Z-00aa", "x"] {
        let mut pty = f.pty(&["cancel", unknown]);
        assert_eq!(pty.wait(), 12, "{}", pty.text());
    }
    let mut pty = f.pty(&["cancel", &id]);
    assert_eq!(pty.wait(), 12, "queued: {}", pty.text());
    assert!(pty.text().contains("ordo withdraw"), "{}", pty.text());
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("up-2");
    client.kill();
    let mut pty = f.pty(&["cancel", &id]);
    assert_eq!(pty.wait(), 4, "{}", pty.text());
    assert!(
        pty.text().contains("operator client not running"),
        "{}",
        pty.text()
    );
}

#[test]
fn a_kill_waits_for_the_lock_of_the_killed_client_and_not_for_another_s() {
    let f = fixture("kill");
    let running = || {
        let status = out(&f.run(&["status", "--json"], ""));
        let json: Value = serde_json::from_str(&status).unwrap_or_else(|e| panic!("{e}: {status}"));
        json["operator_client"].clone()
    };
    let id = submit(&f, LOOP);
    // No client, and it started before the one that lives on.
    let mut waits = f.pty(&["wait", &id]);
    waits.expect("no operator client running; waiting");
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    client.expect("up-2");
    waits.kill();
    // No client, and it started after it.
    let mut asks = f.pty(&["cancel", &run_id(&f)]);
    asks.expect("[y/N]");
    asks.kill();
    // A client that the lock refused.
    let mut second = f.pty(&["approve"]);
    second.expect("console.lock");
    second.kill();
    assert_eq!(running(), "running");
    client.kill();
    assert_eq!(running(), "not running");
}

#[test]
fn a_timeout_leaves_the_request_and_ctrl_c_ends_the_wait() {
    let f = fixture("timeout");
    let mut client = f.pty(&["start", "offer"]);
    approve(&mut client);
    client.expect("run finally step one");
    let run = run_id(&f);
    let mut pty = f.pty(&["cancel", &run, "--timeout", "1s"]);
    pty.expect("[y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 6, "{}", pty.text());
    let mut pty = request_step(&f, &run, "one", false);
    pty.expect("not applied");
    pty.type_bytes(b"\x03");
    assert_eq!(pty.wait(), 6, "{}", pty.text());
    assert!(pty.text().contains("stopped waiting"), "{}", pty.text());
    client.type_bytes(b"\x03");
    assert_eq!(client.wait(), 1, "{}", client.text());
}

#[test]
fn a_leftover_request_is_removed_and_journaled_at_the_next_start() {
    let f = fixture("sweep");
    let id = submit(
        &f,
        &LOOP
            .replace("\\nwhile :; do :; done", "")
            .replace("loop", "once"),
    );
    let mut client = f.pty(&["approve", &id]);
    approve(&mut client);
    assert_eq!(client.wait(), 0, "{}", client.text());
    let run = run_id(&f);
    let dir = f.project_state().join("cancel");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let request = json!({ "schema": 1, "id": run, "at": "2026-01-01T00:00:00.000Z",
                          "by": "a\u{1b}[2Jb", "pid": 7, "tty": null });
    std::fs::write(dir.join(format!("{run}.json")), request.to_string())
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("junk.json"), "{}").unwrap_or_else(|e| panic!("{e}"));
    let mut client = f.pty(&["approve"]);
    client.expect("the queue is empty");
    assert_eq!(client.wait(), 0);
    let text = client.text();
    assert!(text.contains("a\\x1b[2Jb (pid 7"), "{text}");
    assert!(
        text.contains("this operator client does not run it"),
        "{text}"
    );
    assert!(text.contains("cancel request junk.json removed"), "{text}");
    assert_eq!(std::fs::read_dir(&dir).map(|d| d.count()).ok(), Some(0));
    let journaled = requested(&f, &run);
    assert_eq!(journaled.len(), 1);
    assert_eq!(journaled[0]["applied"], false);
}
