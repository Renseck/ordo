//! Blackout windows end to end (spec 11.2; D49, D88, D94): a run step inside a window waits as
//! `blocked`, `status` says until when, and the human overrides it with a note, recorded as
//! approval `override:<step>`; the record states the tz database.

mod common;

use common::{Fixture, document_hash, record};

const PIPE: &str = r#"schema = 1
id = "bo"
kind = "pipeline"
title = "bo"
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

/// A window around now, every day, in UTC.
fn window_now(f: &Fixture) {
    let now = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC);
    let fmt = |z: &jiff::Zoned| format!("{:02}:{:02}", z.hour(), z.minute());
    let from = now
        .checked_sub(jiff::SignedDuration::from_mins(60))
        .unwrap_or_else(|e| panic!("{e}"));
    let to = now
        .checked_add(jiff::SignedDuration::from_mins(60))
        .unwrap_or_else(|e| panic!("{e}"));
    f.edit_project(
        "[resources]\nallowed = [\"host:*\"]\n",
        &format!(
            "[resources]\nallowed = [\"host:*\"]\n[[resources.blackout]]\nresource = \"host:*\"\nweekdays = [\"Mon\", \"Tue\", \"Wed\", \"Thu\", \"Fri\", \"Sat\", \"Sun\"]\nfrom = \"{}\"\nto = \"{}\"\ntz = \"UTC\"\nmargin_minutes = 0\n",
            fmt(&from),
            fmt(&to)
        ),
    );
}

#[test]
fn a_step_in_a_blackout_waits_blocked_and_an_override_with_a_note_starts_it_d49_d88() {
    let f = Fixture::new("blackout");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/bo.toml", PIPE);
    window_now(&f);
    let mut pty = f.pty(&["start", "bo"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("blocked: blackout on host:a");
    let runs: Vec<String> = std::fs::read_dir(f.project_state().join("runs"))
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let o = f.run(&["status", &runs[0], "--json"], "");
    let v: serde_json::Value = serde_json::from_str(&common::out(&o)).unwrap_or_default();
    assert_eq!(v["state"], "blocked", "{v}");
    assert!(
        v["note"]
            .as_str()
            .unwrap_or_default()
            .starts_with("blocked by blackout until "),
        "{v}"
    );
    assert_eq!(v["next"], "none", "{v}");
    pty.type_bytes(b"\x03");
    pty.expect("o to override with a note");
    pty.type_line("o");
    pty.expect("override note");
    pty.type_line("backup checked by hand");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert!(pty.text().contains("ran-a"), "{}", pty.text());
    let r = record(&f);
    let a = r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["what"] == "override:a")
        .cloned()
        .unwrap_or_default();
    assert_eq!(a["note"], "backup checked by hand", "{r}");
    assert_eq!(r["tzdb"]["crate_version"], "0.1.10", "{r}");
    assert!(r["tzdb"]["iana"].as_str().is_some(), "{r}");
}

#[test]
fn an_overridden_window_is_not_asked_for_again_after_an_accepted_finally_offer_d123() {
    let f = Fixture::new("blackout-offer");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let main = PIPE
        .replace("echo ran-a", "exit 3")
        .replace("  locks = [\"host:a\"]\n", "");
    let finally = "[[finally]]\nid = \"after\"\ntype = \"run\"\nwhen = \"offer\"\nexecutor = \"sh\"\nscript = \"echo ran-after\"\nlocks = [\"host:a\"]\nno_gates = \"demo\"\n";
    f.put(".ordo/pipelines/bo.toml", &format!("{main}{finally}"));
    window_now(&f);
    let mut pty = f.pty(&["start", "bo"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("blocked: blackout on host:a");
    pty.type_bytes(b"\x03");
    pty.expect("o to override with a note");
    pty.type_line("o");
    pty.expect("override note");
    pty.type_line("agreed");
    pty.expect("run finally step after");
    pty.type_line("y");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    assert!(pty.text().contains("ran-after"), "{}", pty.text());
    assert_eq!(pty.text().matches("blocked: blackout").count(), 1);
    let r = record(&f);
    assert_eq!(r["finally"][0]["outcome"], "passed", "{r}");
    let overrides = r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["what"] == "override:after")
        .count();
    assert_eq!(overrides, 1, "{r}");
}
