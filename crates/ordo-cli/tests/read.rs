//! The agent's read commands: nothing unreleased is shown; wait's codes and notes.

mod common;

use std::time::Instant;

use common::{Fixture, approve, code, err, out, record, submit};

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
fn doctor_reports_executors_and_the_definitions_policy_and_runs_no_check_d121() {
    let f = Fixture::new("doctor-defs");
    let mark = f.root.join("checked");
    let path = mark.to_string_lossy().replace('\\', "/");
    f.edit_project(
        "[executors.box]\n",
        &format!(
            "[executors.probe]\nos = \"{}\"\nprogram = \"no-such-program\"\nargs = []\nhandoff = \"stdin\"\ndialect = \"sh\"\ntarget = \"local\"\ncheck = [\"sh\", \"-c\", \"echo x > '{path}'\"]\ncheck_timeout = \"10s\"\n\n[executors.box]\n",
            if cfg!(windows) { "windows" } else { "linux" }
        ),
    );
    let doctor = || json(&f.run(&["doctor", "--json"], ""));
    let find = |v: &serde_json::Value, name: &str| {
        let list = v["executors"].as_array().cloned().unwrap_or_default();
        list.into_iter().find(|e| e["name"] == name)
    };
    let v = doctor();
    assert_eq!(v["definitions"]["source"], "worktree", "{v}");
    let probe = find(&v, "probe").unwrap_or_default();
    assert_eq!(probe["program_resolves"], false, "{v}");
    assert_eq!(probe["check_declared"], true, "{v}");
    assert_eq!(probe["can_be_verified"], false, "{v}");
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let v = doctor();
    assert_eq!(v["definitions"]["source"], "ref", "{v}");
    assert_eq!(v["definitions"]["policy"], "passed", "{v}");
    assert_eq!(v["definitions"]["commit"].as_str().map(str::len), Some(40));
    let probe = find(&v, "probe").unwrap_or_default();
    assert_eq!(probe["can_be_verified"], true, "{v}");
    assert_eq!(
        find(&v, "sh").unwrap_or_default()["why_not"],
        "no check declared"
    );
    f.edit_project("ref = \"main\"\n", "ref = \"gone\"\n");
    let v = doctor();
    assert_eq!(v["definitions"]["policy"], "refused", "{v}");
    assert!(!common::exists(&mark), "doctor ran a check");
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

/// Approves `BLOCK` and returns (submission id, run id, run dir).
fn approved_run(f: &Fixture) -> (String, String, std::path::PathBuf) {
    let id = submit(f, BLOCK);
    assert_eq!(approve(f, &id), 0);
    let waited = f.run(&["wait", &id, "--json"], "");
    let run = json(&waited)["run"].as_str().unwrap_or_default().to_owned();
    let dir = f.project_state().join("runs").join(&run);
    (id, run, dir)
}

fn release(f: &Fixture, run: &str) {
    let mut pty = f.pty(&["release", run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}

#[test]
fn a_record_changed_after_release_reads_as_withheld_with_a_warning() {
    let f = Fixture::new("tamper");
    let (id, run, dir) = approved_run(&f);
    release(&f, &run);
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(json(&shown)["steps"][0]["gates"][0]["actual"], "7");
    assert!(!err(&shown).contains("mismatch"), "{}", err(&shown));

    let path = dir.join("record.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(text.matches("\"actual\": \"7\"").count(), 1, "{text}");
    std::fs::write(
        &path,
        text.replace("\"actual\": \"7\"", "\"actual\": \"9\""),
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let warning = format!("ordo: release hash mismatch for {run}");
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(code(&shown), 0);
    assert!(err(&shown).contains(&warning), "{}", err(&shown));
    let v = json(&shown);
    assert_eq!(
        (&v["released"], &v["release_mismatch"]),
        (&false.into(), &true.into())
    );
    assert!(!out(&shown).contains("\"actual\""), "{}", out(&shown));
    let log = f.run(&["log", &id], "");
    assert_eq!(code(&log), 8);
    assert!(err(&log).contains(&warning), "{}", err(&log));
    let waited = f.run(
        &[
            "wait",
            &id,
            "--until",
            "released",
            "--timeout",
            "1s",
            "--json",
        ],
        "",
    );
    assert_eq!(code(&waited), 6);
    assert!(err(&waited).contains(&warning), "{}", err(&waited));
    assert_eq!(json(&waited)["release_mismatch"], true);
}

#[test]
fn a_released_event_without_a_record_release_releases_nothing() {
    let f = Fixture::new("forged");
    let (id, _run, dir) = approved_run(&f);
    let journal = dir.join("events.jsonl");
    let mut text = std::fs::read_to_string(&journal).unwrap_or_else(|e| panic!("{e}"));
    text.push_str("{\"t\":\"2026-12-19T00:00:00.000Z\",\"mono_ms\":1,\"ev\":\"released\",\"sha256\":\"00\",\"by\":\"x\"}\n");
    std::fs::write(&journal, text).unwrap_or_else(|e| panic!("{e}"));
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(json(&shown)["released"], false);
    assert!(!out(&shown).contains("hello-42"), "{}", out(&shown));
    assert_eq!(code(&f.run(&["log", &id], "")), 8);
    let waited = f.run(&["wait", &id, "--until", "released", "--timeout", "1s"], "");
    assert_eq!(code(&waited), 6);
}

#[test]
fn a_raw_file_changed_after_release_reads_as_withheld_d54() {
    let f = Fixture::new("rawtamper");
    let (id, run, dir) = approved_run(&f);
    release(&f, &run);
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(json(&shown)["released"], true);
    let raw = dir.join("steps").join("1").join("out.raw");
    let text = std::fs::read_to_string(&raw).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&raw, text.replace("hello-42", "hello-43")).unwrap_or_else(|e| panic!("{e}"));
    let warning = format!("ordo: output hash mismatch for {run} step 1 out");
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(code(&shown), 0);
    assert!(err(&shown).contains(&warning), "{}", err(&shown));
    assert_eq!(json(&shown)["released"], false);
    assert_eq!(json(&shown)["release_mismatch"], true);
    assert!(json(&shown)["steps"][0]["gates"][0].get("actual").is_none());
    let logged = f.run(&["log", &id], "");
    assert_eq!(code(&logged), 8);
    assert!(err(&logged).contains(&warning), "{}", err(&logged));
}

#[test]
fn release_refuses_when_a_raw_file_no_longer_matches_d54() {
    let f = Fixture::new("rawrelease");
    let (_id, run, dir) = approved_run(&f);
    let raw = dir.join("steps").join("1").join("out.raw");
    std::fs::write(&raw, "changed\n").unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["release", &run]);
    pty.expect("output hash mismatch");
    assert_eq!(pty.wait(), 13, "{}", pty.text());
    let text = std::fs::read_to_string(dir.join("record.json")).unwrap_or_else(|e| panic!("{e}"));
    assert!(text.contains("\"release\": null"), "{text}");
}

/// The bytes the console's Agent view shows for `run` (D101).
fn agent_view(f: &Fixture, run: &str) -> String {
    let store = ordo_store::ProjectStore::new(f.project_state());
    let mut seen = ordo_store::view::seen(&store, run).unwrap_or_else(|e| panic!("{}", e.message));
    seen.rehash(&store, run);
    ordo_store::view::show_json(run, &seen).to_string()
}

#[test]
fn show_json_and_the_agent_view_are_the_same_bytes_in_every_release_state_d101() {
    let f = Fixture::new("agentview");
    let (_, run, dir) = approved_run(&f);
    let same = |state: &str, released: bool, mismatch: bool| {
        let shown = out(&f.run(&["show", &run, "--json"], ""));
        assert_eq!(shown, format!("{}\n", agent_view(&f, &run)), "{state}");
        let v: serde_json::Value = serde_json::from_str(&shown).unwrap_or_default();
        assert_eq!(v["released"], released, "{state}");
        assert_eq!(v["release_mismatch"] == true, mismatch, "{state}");
        assert_eq!(shown.contains("\"shown-2\""), released, "{state}: {shown}");
    };
    same("unreleased", false, false);
    release(&f, &run);
    same("released", true, false);
    let raw = dir.join("steps").join("1").join("out.raw");
    let bytes = std::fs::read(&raw).unwrap_or_default();
    std::fs::write(&raw, "changed\n").unwrap_or_else(|e| panic!("{e}"));
    same("raw file changed", false, true);
    std::fs::write(&raw, bytes).unwrap_or_else(|e| panic!("{e}"));
    let path = dir.join("record.json");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(
        &path,
        text.replace("\"actual\": \"7\"", "\"actual\": \"9\""),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    same("record changed", false, true);
}

#[test]
fn what_cannot_be_read_is_told_on_stderr_and_a_raw_tail_is_a_tail_d126() {
    let f = Fixture::new("unread");
    let id = submit(&f, BLOCK);
    assert_eq!(approve(&f, &id), 0);
    let shown = f.run(&["show", &id, "--json"], "");
    assert!(json(&shown).get("choices").is_none(), "{}", out(&shown));
    let run = record(&f)["run"].as_str().unwrap_or_default().to_owned();
    let mut pty = f.pty(&["release", &run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let log = |args: &[&str]| f.run(&[&["log", id.as_str()][..], args].concat(), "");
    let all = log(&["--raw", "--stream", "out"]).stdout;
    let tail = log(&["--raw", "--stream", "out", "--tail", "1"]);
    let lines: Vec<&[u8]> = all.split_inclusive(|b| *b == b'\n').collect();
    assert_eq!(Some(&&tail.stdout[..]), lines.last(), "{}", err(&tail));
    let told = format!("-- {} earlier lines omitted --", lines.len() - 1);
    assert!(
        lines.len() > 1 && err(&tail).contains(&told),
        "{}",
        err(&tail)
    );

    // A stream that is no file, a run without a journal that parses, and a queue that is none.
    let runs = f.project_state().join("runs");
    let bad = runs.join("r-20260101T000000Z-0bad");
    std::fs::create_dir_all(bad.join("record.json")).unwrap_or_else(|e| panic!("{e}"));
    let index = runs.join(&run).join("steps").join("1").join("index.jsonl");
    std::fs::remove_file(&index).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir(&index).unwrap_or_else(|e| panic!("{e}"));
    let o = log(&["--stream", "merged"]);
    assert!(
        err(&o).contains("the output of step 1 is incomplete: index.jsonl"),
        "{}",
        err(&o)
    );
    let queue = f.project_state().join("queue");
    let _ = std::fs::remove_dir_all(&queue);
    std::fs::write(&queue, "").unwrap_or_else(|e| panic!("{e}"));
    for args in [&["status"][..], &["status", "--json"]] {
        let o = f.run(args, "");
        assert_eq!(code(&o), 0);
        assert!(
            err(&o).contains("the queue cannot be read: "),
            "{}",
            err(&o)
        );
        assert!((out(&o) + &err(&o)).contains("0bad"), "{}", err(&o));
    }
    assert!(out(&f.run(&["status"], "")).contains("queued: unreadable"));
    for args in [&["runs"][..], &["runs", "--json"]] {
        let o = f.run(args, "");
        assert!(
            err(&o).contains("run unreadable: r-20260101T000000Z-0bad"),
            "{}",
            err(&o)
        );
        assert!(out(&o).contains(&run) && !out(&o).contains("0bad"));
    }
}
