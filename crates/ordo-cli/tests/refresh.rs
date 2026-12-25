//! `ordo refresh` end to end (spec 16, 13.1): one hash for every run, the exit codes, and what a
//! client that dies halfway leaves.

mod common;

use common::{Fixture, code, document_hash, err};
use serde_json::Value;

/// A probe: `SCRIPT` is its step.
const PROBE: &str = r#"schema = 1
id = "ID"
kind = "probe"
title = "the ID"
stale_after = "1h"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = "SCRIPT"
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
timeout = "1m"
script = "echo tidied ID"
no_gates = "cleanup"
"#;

fn define(f: &Fixture, probes: &[(&str, &str)]) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    for (id, script) in probes {
        let text = PROBE.replace("ID", id).replace("SCRIPT", script);
        f.put(&format!(".ordo/pipelines/{id}.toml"), &text);
    }
}

/// The hash of the refresh document. Each run in the view has a document hash of its own.
fn refresh_hash(text: &str) -> String {
    let at = text.find("refresh document sha256: ");
    document_hash(&text[at.unwrap_or_else(|| panic!("no hash in {text}"))..])
}

/// The record of each probe's only run.
fn record(f: &Fixture, probe: &str) -> Value {
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    let runs = runs.unwrap_or_else(|e| panic!("{e}")).flatten();
    let texts = runs.filter_map(|e| std::fs::read_to_string(e.path().join("record.json")).ok());
    let mut all = texts.map(|t| serde_json::from_str(&t).unwrap_or_else(|e| panic!("{e}")));
    let of = |r: &Value| r["probe"]["id"] == probe && r["kind"] == "probe";
    all.find(of)
        .unwrap_or_else(|| panic!("no record of {probe}"))
}

#[test]
fn one_hash_runs_every_probe_and_the_exit_code_says_what_became_of_them() {
    let f = Fixture::new("refresh");
    define(&f, &[("bad", "echo seen; exit 3"), ("good", "echo looked")]);
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    assert!(
        text.contains("ordo cannot verify that a probe only reads"),
        "{text}"
    );
    pty.type_line(&refresh_hash(&text)[..8]);
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let text = pty.text();
    assert!(text.contains("=== bad (1 of 2): r-"), "{text}");
    assert!(text.contains("=== good (2 of 2): r-"), "{text}");
    assert_eq!(record(&f, "bad")["reason"], "rc");
    assert_eq!(record(&f, "good")["state"], "succeeded");

    let mut pty = f.pty(&["refresh", "good"]);
    let text = pty.expect("or n to decline");
    assert!(!text.contains("probe bad"), "{text}");
    pty.type_line(&refresh_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());

    let mut pty = f.pty(&["refresh", "good"]);
    pty.expect("or n to decline");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert!(pty.text().contains("declined; no probe's result changes"));

    let mut pty = f.pty(&["refresh", "absent"]);
    assert_eq!(pty.wait(), 12, "{}", pty.text());
    // Not in an agent's hands (hard rule 4).
    let o = f.run(&["refresh"], "");
    assert_eq!(code(&o), 14, "{}", err(&o));
}

#[test]
fn a_client_that_dies_halfway_leaves_every_run_with_an_end_and_one_offer_d156() {
    let f = Fixture::new("refkill");
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    let hang = format!("echo b is here; while [ ! -e '{stop}' ]; do :; done");
    define(&f, &[("a", "echo a"), ("b", &hang), ("c", "echo c")]);
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    pty.type_line(&refresh_hash(&text)[..8]);
    // Its script is in the view too.
    pty.expect("=== b (2 of 3)");
    pty.expect("\nb is here");
    pty.kill();
    std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));

    // Nothing goes on by itself; of the two without an end only the one that started a step has a
    // clean-up to offer.
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("or n to decline: ");
    let run = |probe: &str| {
        record(&f, probe)["run"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {}", run("b"))),
        "{text}"
    );
    pty.type_line("n");
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let text = pty.text();
    assert_eq!(
        text.matches("RECOVERY of interrupted run").count(),
        1,
        "{text}"
    );
    assert_eq!(record(&f, "a")["state"], "succeeded");
    for probe in ["b", "c"] {
        let r = record(&f, probe);
        assert_eq!(r["state"], "interrupted", "{r}");
        assert_eq!(r["reason"], "operator-client-died", "{r}");
        assert!(
            r["refresh"]["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("f-")),
            "{r}"
        );
        assert!(!text.contains(&format!("=== {probe} (")), "{text}");
    }
    assert!(record(&f, "c")["started"].is_null());
}
