//! The agent's read commands: nothing unreleased is shown; wait's codes and notes.

mod common;

use std::time::Instant;

use common::{Fixture, approve, code, err, out, submit};

const BLOCK: &str = r#"{"schema":1,"kind":"block","title":"read","executor":"sh",
  "script":"echo hello-$((40+2))\nordo_info secretish \"shown-$((1+1))\"\nordo_gate n $((3+4))","gates":[{"name":"n","eq":"7"}]}"#;

fn json(o: &std::process::Output) -> serde_json::Value {
    serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("{e}: {}", out(o)))
}

#[test]
fn output_values_and_infos_stay_withheld_until_the_human_releases() {
    let f = Fixture::new("withheld");
    let id = submit(&f, BLOCK);
    assert_eq!(approve(&f, &id), 0);
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(code(&shown), 0, "{}", err(&shown));
    let text = out(&shown);
    assert!(
        !text.contains("hello-42") && !text.contains("shown-2"),
        "{text}"
    );
    assert!(!text.contains("\"actual\""), "{text}");
    assert_eq!(json(&shown)["released"], false);
    let human = f.run(&["show", &id], "");
    assert!(out(&human).contains("output withheld until release"));
    assert!(!out(&human).contains("shown-2"));
    assert_eq!(code(&f.run(&["show", &id, "--output"], "")), 8);
    assert_eq!(code(&f.run(&["log", &id], "")), 8);
    let waited = f.run(&["wait", &id, "--json"], "");
    assert_eq!(code(&waited), 0);
    assert_eq!(json(&waited)["next"], "release");
    let started = Instant::now();
    let pending = f.run(&["wait", &id, "--until", "released", "--timeout", "1s"], "");
    assert_eq!(code(&pending), 6);
    assert!(started.elapsed().as_secs() < 10);

    let run = json(&waited)["run"].as_str().unwrap_or_default().to_owned();
    let mut pty = f.pty(&["release", &run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let after = f.run(&["show", &id, "--json"], "");
    assert_eq!(json(&after)["steps"][0]["gates"][0]["actual"], "7");
    assert_eq!(json(&after)["steps"][0]["infos"][0]["value"], "shown-2");
    let log = f.run(&["log", &id, "--tail", "5"], "");
    assert!(out(&log).contains("hello-42"), "{}", out(&log));
    assert_eq!(code(&f.run(&["wait", &id, "--until", "released"], "")), 0);
    let runs = f.run(&["runs", "--json"], "");
    assert_eq!(json(&runs)["runs"][0]["state"], "succeeded");
}

#[test]
fn wait_on_a_queued_block_notes_the_missing_operator_client_and_a_withdrawal_ends_it() {
    let f = Fixture::new("queuedwait");
    let id = submit(&f, BLOCK);
    let o = f.run(&["wait", &id, "--timeout", "1s", "--json"], "");
    assert_eq!(code(&o), 6);
    assert!(
        err(&o).contains("ordo: no operator client running; waiting"),
        "{}",
        err(&o)
    );
    assert_eq!(json(&o)["next"], "start");
    assert_eq!(code(&f.run(&["withdraw", &id], "")), 0);
    let w = f.run(&["wait", &id], "");
    assert_eq!(code(&w), 5);
    assert_eq!(code(&f.run(&["wait", "s-20261219T000000Z-0000"], "")), 12);
}

#[test]
fn a_started_run_without_an_end_and_a_free_console_lock_means_the_operator_client_died() {
    let f = Fixture::new("died");
    let store = ordo_store::ProjectStore::new(f.project_state());
    let run = "r-20261219T000000Z-abcd";
    store.create_run(run).unwrap_or_else(|e| panic!("{e}"));
    for ev in ["created", "approved", "step-started"] {
        let e = ordo_store::Event {
            t: "2026-12-19T00:00:00.000Z".into(),
            mono_ms: 0,
            ev: ev.into(),
            fields: serde_json::json!({ "title": "t" })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        };
        store
            .append_event(run, &e)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let o = f.run(&["wait", run, "--json"], "");
    assert_eq!(code(&o), 4);
    assert_eq!(
        json(&o)["note"],
        "operator client not running; outcome recorded at next console start"
    );
    let status = f.run(&["status", "--json"], "");
    assert_eq!(json(&status)["active"][0]["state"], "running");
    assert_eq!(json(&status)["operator_client"], "not running");
}

#[test]
fn doctor_reports_the_override_and_changes_nothing() {
    let f = Fixture::new("doctor");
    let o = f.run(&["doctor", "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    let v = json(&o);
    assert_eq!(v["state_dir_how"], "ORDO_STATE_DIR");
    assert_eq!(v["project"], "example");
    let outer = if cfg!(windows) {
        "available"
    } else {
        "not needed (process groups)"
    };
    assert_eq!(v["outer_job"], outer);
    assert!(!f.project_state().exists());
}

#[test]
fn wait_until_released_exits_with_the_run_s_outcome_once_released() {
    let f = Fixture::new("releasedcode");
    let failing = BLOCK.replace(r#""eq":"7""#, r#""eq":"8""#);
    let id = submit(&f, &failing);
    assert_eq!(approve(&f, &id), 1);
    let waited = f.run(&["wait", &id, "--json"], "");
    assert_eq!(code(&waited), 1);
    let pending = f.run(&["wait", &id, "--until", "released", "--timeout", "1s"], "");
    assert_eq!(code(&pending), 6);
    let run = json(&waited)["run"].as_str().unwrap_or_default().to_owned();
    let mut pty = f.pty(&["release", &run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(code(&f.run(&["wait", &id, "--until", "released"], "")), 1);
}
