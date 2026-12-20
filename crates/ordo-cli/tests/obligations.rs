//! Obligations end to end (spec 11.7; D50, D90): a passing step opens one, a later run closes
//! it, the edge cases are warnings on a step that still passes, `status` lists what is open,
//! an invalid rendered name rejects the run before approval, and `ordo dismiss` asks for a note.

mod common;

use common::{Fixture, document_hash};
use serde_json::Value;

const OPEN: &str = r#"schema = 1
id = "open"
kind = "pipeline"
title = "open"
[inputs.host]
type = "string"
pattern = '^[a-z ]+$'
[[stages]]
id = "only"
  [[stages.steps]]
  id = "arm"
  type = "run"
  executor = "sh"
  script = "echo armed"
  opens = "arm:{{ inputs.host }}"
  no_gates = "demo"
"#;

const CLOSE: &str = r#"schema = 1
id = "close"
kind = "pipeline"
title = "close"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "disarm"
  type = "run"
  executor = "sh"
  script = "echo disarmed"
  closes = "arm:a"
  no_gates = "demo"
"#;

fn fixture(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/open.toml", OPEN);
    f.put(".ordo/pipelines/close.toml", CLOSE);
    f
}

/// Starts a pipeline through a PTY, approves it, and returns the exit code and the run's record.
fn start(f: &Fixture, args: &[&str]) -> (u32, Value) {
    let mut pty = f.pty(args);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let rc = pty.wait();
    let text = pty.text();
    let run = text
        .lines()
        .find_map(|l| l.trim().strip_suffix(": succeeded"))
        .unwrap_or_else(|| panic!("no run in {text}"))
        .to_owned();
    let path = f
        .project_state()
        .join("runs")
        .join(&run)
        .join("record.json");
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{e}"));
    (rc, serde_json::from_slice(&bytes).unwrap_or_default())
}

fn warnings(r: &Value) -> Vec<String> {
    r["steps"][0]["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w["code"].as_str().map(str::to_owned))
        .collect()
}

fn open_names(f: &Fixture) -> Vec<String> {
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
fn a_passing_step_opens_and_a_later_run_closes_with_warnings_for_the_edge_cases_d50() {
    let f = fixture("obl-open");
    let (rc, first) = start(&f, &["start", "open", "--input", "host=a"]);
    assert_eq!(rc, 0);
    assert_eq!(first["obligations"]["opened"][0], "arm:a", "{first}");
    let file = f.project_state().join("obligations").join("arm%3Aa.json");
    assert!(file.is_file());
    assert_eq!(open_names(&f), ["arm:a"]);

    let (rc, again) = start(&f, &["start", "open", "--input", "host=a"]);
    assert_eq!(rc, 0);
    assert_eq!(warnings(&again), ["obligation-reopened"], "{again}");
    let doc: Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap_or_default()).unwrap_or_default();
    assert_eq!(doc["run"], again["run"], "{doc}");
    assert_eq!(doc["previous"][0]["run"], first["run"], "{doc}");

    let (rc, closed) = start(&f, &["start", "close"]);
    assert_eq!(rc, 0);
    assert_eq!(closed["obligations"]["closed"][0], "arm:a", "{closed}");
    assert!(warnings(&closed).is_empty(), "{closed}");
    assert!(open_names(&f).is_empty());

    let (rc, none) = start(&f, &["start", "close"]);
    assert_eq!(rc, 0, "the step still passes");
    assert_eq!(none["steps"][0]["outcome"], "passed", "{none}");
    assert_eq!(warnings(&none), ["obligation-not-open"], "{none}");
}

#[test]
fn an_invalid_rendered_name_rejects_the_run_before_approval_d90() {
    let f = fixture("obl-invalid");
    let mut pty = f.pty(&["start", "open", "--input", "host=a b"]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    assert!(pty.text().contains("invalid: step arm"), "{}", pty.text());
    assert!(!pty.text().contains("approve: type"), "{}", pty.text());
}

#[test]
fn dismiss_asks_for_a_note_and_records_it_d50_d90() {
    let f = fixture("obl-dismiss");
    let mut pty = f.pty(&["dismiss", "arm:a"]);
    assert_eq!(pty.wait(), 12, "{}", pty.text());
    let (rc, _) = start(&f, &["start", "open", "--input", "host=a"]);
    assert_eq!(rc, 0);

    let mut pty = f.pty(&["dismiss", "arm:a"]);
    pty.expect("dismissal note");
    pty.type_line("");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert_eq!(open_names(&f), ["arm:a"]);

    let mut pty = f.pty(&["dismiss", "arm:a"]);
    pty.expect("dismissal note");
    pty.type_line("disarmed by hand");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert!(open_names(&f).is_empty());
    let log = std::fs::read_to_string(
        f.project_state()
            .join("obligations")
            .join("dismissed.jsonl"),
    )
    .unwrap_or_default();
    assert!(log.contains("disarmed by hand"), "{log}");
}
