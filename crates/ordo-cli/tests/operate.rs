//! The console operated end to end (spec 17): every human gate of a run, two runs at once, a
//! cancel from another process, a window that closes and the restart after it, and a run that
//! fails while the console lives. What a run did is read from its record, never from the screen.

mod common;

use common::console::{
    APPROVE, answer, approve, blank, close, console, enter, enter_in, go, hash, press, press_until,
    quit, refused, selected, take,
};
use common::{Fixture, code, err, out, submit};
use serde_json::Value;

const GATES: &str = r#"schema = 1
id = "gates"
kind = "pipeline"
title = "every gate"
[inputs.count]
type = "int"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "soft"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 8"
  gates = [{ name = "n", eq = "7", waivable = true }]
  [[stages.steps]]
  id = "ok"
  type = "approve"
  [[stages.steps]]
  id = "after"
  type = "run"
  executor = "sh"
  script = "exit 1"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "offer"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

/// `first` waits until STOP exists and then writes STOP-seen; `tidy` always runs.
const LONG: &str = r#"schema = 1
id = "long"
kind = "pipeline"
title = "a long one"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "first"
  type = "run"
  executor = "sh"
  script = "echo at-work; PATH=/usr/bin:/bin:$PATH; while [ ! -e 'STOP' ]; do sleep 0.2; done; echo > 'STOP-seen'"
  no_gates = "demo"
  [[stages.steps]]
  id = "second"
  type = "run"
  executor = "sh"
  script = "echo second"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

/// A block that holds `host:a` while it waits, until a file named after `title` exists.
fn holder(f: &Fixture, title: &str) -> String {
    let stop = f.root.join(title).to_string_lossy().replace('\\', "/");
    let script = format!(
        "echo {title}-works; PATH=/usr/bin:/bin:$PATH; while [ ! -e '{stop}' ]; do sleep 0.2; done"
    );
    let block = serde_json::json!({ "schema": 1, "kind": "block", "title": title,
        "executor": "sh", "script": script, "no_gates": "demo", "locks": ["host:a"] });
    submit(f, &block.to_string())
}

fn touch(f: &Fixture, name: &str) {
    std::fs::write(f.root.join(name), "").unwrap_or_else(|e| panic!("{e}"));
}

/// A project with both pipelines.
fn project(tag: &str) -> Fixture {
    let f = Fixture::new(&format!("operate-{tag}"));
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    f.put(".ordo/pipelines/gates.toml", GATES);
    f.put(".ordo/pipelines/long.toml", &LONG.replace("STOP", &stop));
    f
}

fn queue(f: &Fixture, pipeline: &str) {
    let o = f.run(&["submit", "pipeline", pipeline], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
}

/// The run that is not `known`, once it exists. Two of one second are in no order.
fn run(f: &Fixture, known: Option<&str>) -> String {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let all = std::fs::read_dir(f.project_state().join("runs"));
        let all = all.into_iter().flatten().filter_map(Result::ok);
        let mut all = all.map(|e| e.file_name().to_string_lossy().into_owned());
        if let Some(run) = all.find(|run| Some(run.as_str()) != known) {
            return run;
        }
        assert!(std::time::Instant::now() < end, "no run but {known:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn status(f: &Fixture, run: &str) -> Value {
    let o = f.run(&["status", run, "--json"], "");
    serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}: {}", out(&o)))
}

/// Waits until run `run` is in `state`.
fn reaches(f: &Fixture, run: &str, state: &str) -> Value {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let now = status(f, run);
        if now["state"] == state {
            return now;
        }
        assert!(std::time::Instant::now() < end, "never {state}: {now}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn record(f: &Fixture, run: &str) -> Value {
    let path = f.project_state().join("runs").join(run).join("record.json");
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn every_gate_of_a_run_is_as_strong_as_in_line_mode() {
    let f = project("gates");
    queue(&f, "gates");
    let mut pty = console(&f);
    enter(&mut pty, "gates");
    answer(&mut pty, "input count (", "many");
    pty.shows(&["count:"]);
    answer(&mut pty, "input count (", "3");
    // Enter alone, a short hash and a wrong one approve nothing.
    let digits = hash(&mut pty);
    for wrong in ["", &digits[..7], "y"] {
        answer(&mut pty, APPROVE, wrong);
        // The refusal of the attempt before is gone once this one was typed and given.
        pty.shows_that("asked again, with why", |text| {
            text.contains("that is not the document's hash") && blank(text, APPROVE)
        });
    }
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    assert_eq!(runs.map_or(0, Iterator::count), 0, "no run exists yet");
    answer(&mut pty, APPROVE, &digits);
    // A waiver needs its note.
    answer(&mut pty, "note to waive it", "known and accepted");
    let seen = pty.shows(&[
        "step document sha256: ",
        "approve step ok: type the first 8",
    ]);
    let at = seen.find("step document sha256: ").unwrap_or_default() + 22;
    let digits: String = seen[at..].chars().take(8).collect();
    answer(&mut pty, "approve step ok", "y");
    pty.shows(&["that is not the step document's hash"]);
    answer(&mut pty, "approve step ok", &digits);
    // The finally step that is offered runs only on y.
    answer(&mut pty, "run finally step tidy", "");
    pty.shows(&["ended, exit 1"]);
    quit(&mut pty);

    let r = record(&f, &run(&f, None));
    assert_eq!(r["state"], "failed", "{r}");
    let approvals = r["approvals"].to_string();
    for what in ["\"run\"", "waiver:soft/n", "step:ok"] {
        assert!(approvals.contains(what), "{what}: {approvals}");
    }
    assert!(r.to_string().contains("known and accepted"), "{r}");
    assert_eq!(r["finally"][0]["id"], "tidy", "{r}");
    assert_eq!(r["finally"][0]["rc"], Value::Null, "it ran");
}

#[test]
fn two_runs_take_turns_at_a_lock_and_another_process_cancels_one() {
    let f = project("two");
    holder(&f, "one");
    let mut pty = console(&f);
    take(&mut pty, "one");
    let first = run(&f, None);
    reaches(&f, &first, "running");
    holder(&f, "two");
    take(&mut pty, "two");
    let second = run(&f, Some(&first));
    reaches(&f, &second, "blocked");
    go(&mut pty, "1 Needs you");
    let held = format!("lock host:a (holder: {first})");
    pty.shows(&["[1 Needs you]", &held]);

    // Both are named, and neither ends.
    press(&mut pty, b"q", "the console stays open", |_| true);
    pty.shows(&["the console stays open", &first, &second]);
    close(&mut pty);

    let mut cancel = f.pty(&["cancel", &first]);
    cancel.expect("[y/N]");
    cancel.type_line("y");
    assert_eq!(cancel.wait(), 3, "{}", cancel.text());
    assert_eq!(record(&f, &first)["state"], "cancelled");
    // The console closes only once both flows have ended, which the records say too early.
    pty.shows(&[&format!("({first}): exit 3")]);
    reaches(&f, &second, "running");
    touch(&f, "two");
    reaches(&f, &second, "succeeded");
    pty.shows(&[&format!("({second}): exit 0")]);
    quit(&mut pty);
}

#[test]
fn a_closed_window_kills_the_step_and_the_next_start_offers_the_recovery() {
    let f = project("window");
    queue(&f, "long");
    let mut pty = console(&f);
    take(&mut pty, "long");
    let long = run(&f, None);
    let steps = f.project_state().join("runs").join(&long).join("steps");
    let out = steps.join("1").join("out.raw");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !std::fs::read_to_string(&out).is_ok_and(|t| t.contains("at-work")) {
        assert!(std::time::Instant::now() < end, "the step never ran");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    pty.close_window();
    pty.wait();
    // The step is dead: nothing of it goes on when its file appears.
    touch(&f, "stop");

    submit(
        &f,
        &serde_json::json!({ "schema": 1, "kind": "block", "title": "later",
        "executor": "sh", "script": "echo later", "no_gates": "demo" })
        .to_string(),
    );
    let mut pty = console(&f);
    pty.shows(&["recovery offered"]);
    let was = status(&f, &long);
    assert_eq!(
        (&was["state"], &was["reason"]),
        (&"interrupted".into(), &"operator-client-died".into())
    );
    refused(&mut pty, "later", "answer the recovery offer first");
    recover(&f, &mut pty, &long);
    take(&mut pty, "later");
    pty.shows(&["ended, exit 0"]);
    assert!(!f.root.join("stop-seen").exists(), "the step went on");
    quit(&mut pty);
}

/// Approves the open offer of `run`; its finally step runs in a run of its own.
fn recover(f: &Fixture, pty: &mut common::Pty, run: &str) {
    // The offer comes after the run's row "not released", which may be the selected one by then.
    go(pty, "1 Needs you");
    pty.shows_that("the offer in its list", |text| {
        let row = |l: &str| l.contains("recovery offered") && l.contains(run);
        text.contains("[1 Needs you]") && text.lines().any(row)
    });
    let offer = |text: &str| selected(text, "recovery offered");
    press_until(pty, b"\x1b[A", "the offer selected", offer, |_| true);
    enter_in(pty, "1 Needs you", "recovery offered");
    approve(pty);
    pty.shows(&["ended, exit 0"]);
    let by = status(f, run)["recovered_by"].clone();
    let by = by.as_str().unwrap_or_else(|| panic!("not recovered"));
    let steps = record(f, by)["finally"].clone();
    let ids: Vec<_> = steps.as_array().into_iter().flatten().collect();
    assert_eq!(ids.len(), 1, "{steps}");
    assert_eq!((&ids[0]["id"], &ids[0]["rc"]), (&"tidy".into(), &0.into()));
}

#[test]
fn a_run_that_fails_in_a_living_console_is_offered_and_refuses_takes_d128() {
    let f = project("living");
    queue(&f, "long");
    let mut pty = console(&f);
    take(&mut pty, "long");
    let long = run(&f, None);
    reaches(&f, &long, "running");
    // Where the second step keeps its output there is a file: ordo itself fails there.
    let steps = f.project_state().join("runs").join(&long).join("steps");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !steps.join("1").exists() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    std::fs::write(steps.join("2"), "").unwrap_or_else(|e| panic!("{e}"));
    touch(&f, "stop");
    pty.shows(&["exit 4"]);
    assert!(f.root.join("stop-seen").exists());
    let was = status(&f, &long);
    assert_eq!(
        (&was["state"], &was["reason"]),
        (&"interrupted".into(), &"internal-error".into())
    );

    let sub = holder(&f, "next");
    close(&mut pty);
    refused(&mut pty, "next", "answer the recovery offer first");
    assert_eq!(status(&f, &sub)["state"], "queued");
    recover(&f, &mut pty, &long);
    // The console lives on, and takes again.
    touch(&f, "next");
    take(&mut pty, "next");
    pty.shows(&["ended, exit 0"]);
    quit(&mut pty);
}
