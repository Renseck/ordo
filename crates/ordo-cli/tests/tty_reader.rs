//! A tty step whose output has cursor movements, through the operator client (spec 9.3, 9.4 and
//! 10.2). The movements are in the scripts: on Linux they reach ordo as they are, on Windows ConPTY
//! draws the same screen in its own way.

mod common;

use common::{Fixture, document_hash, out, record, submit};
use ordo_operator::facts::Stream;
use ordo_operator::watched::{Watch, watched};
use serde_json::{Value, json};

/// Submits a tty block with this script and these gates, approves it and gives its record.
fn run(f: &Fixture, script: &str, more: Value) -> Value {
    let mut block = json!({ "schema": 1, "kind": "block", "title": "moves", "executor": "box",
        "tty": true, "script": script });
    if let (Some(block), Some(more)) = (block.as_object_mut(), more.as_object()) {
        block.extend(more.clone());
    }
    let id = submit(f, &block.to_string());
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.wait();
    record(f)
}

/// Releases the run.
fn release(f: &Fixture, id: &str) {
    let mut pty = f.pty(&["release", id]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}

#[test]
fn a_gate_value_ends_where_its_row_ends() {
    let f = Fixture::new("tty-glued");
    let script = r#"printf "::gate $ORDO_NONCE added=1\033[3;1HTASK [a task] ****\r\n""#;
    let r = run(
        &f,
        script,
        json!({ "gates": [{ "name": "added", "eq": "1" }] }),
    );
    let gate = &r["steps"][0]["gates"][0];
    assert_eq!(gate["actual"], "1", "{gate}");
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["steps"][0]["normaliser"], 2);
}

#[test]
fn a_second_gate_after_an_empty_line_is_a_duplicate() {
    let f = Fixture::new("tty-duplicate");
    let script = r#"printf "::gate $ORDO_NONCE free=1\033[3;1H::gate $ORDO_NONCE free=0\r\n""#;
    let r = run(
        &f,
        script,
        json!({ "gates": [{ "name": "free", "ne": "0" }] }),
    );
    let gate = &r["steps"][0]["gates"][0];
    assert_eq!(gate["reason"], "duplicate", "{gate}");
    assert_eq!(r["state"], "failed", "{r}");
}

#[test]
fn a_task_header_after_an_empty_line_is_read_beside_an_intact_recap() {
    let f = Fixture::new("tty-task");
    let script = concat!(
        r#"printf 'TASK [one] ****\r\nok: [web]\033[4;1HTASK [two] ****\r\nchanged: [web]\r\n'"#,
        "\n",
        r#"printf 'PLAY RECAP ****\r\nweb : ok=2 changed=1 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0\r\n'"#,
    );
    let gates = json!([{ "name": "ansible.changed_tasks", "set": { "eq": ["two"] } }]);
    let parsers = json!([{ "parser": "ansible-recap", "gates": gates }]);
    let r = run(&f, script, json!({ "parsers": parsers }));
    let gate = &r["steps"][0]["gates"][0];
    assert_eq!(gate["actual"], json!(["two"]), "{gate}");
    assert_eq!(r["state"], "succeeded", "{r}");
}

#[test]
fn spaces_that_were_drawn_as_a_movement_are_in_the_value() {
    let f = Fixture::new("tty-spaces");
    let script = r#"printf "::gate $ORDO_NONCE v=a\033[12Cb\r\n""#;
    let r = run(
        &f,
        script,
        json!({ "gates": [{ "name": "v", "eq": "a            b" }] }),
    );
    let gate = &r["steps"][0]["gates"][0];
    assert_eq!(gate["result"], "pass", "{gate}");
}

/// Runs a script that moves the cursor, puts `version` in its record, releases it and gives the
/// text of `ordo log`.
fn log_of_version(tag: &str, version: u32) -> String {
    let f = Fixture::new(tag);
    let r = run(
        &f,
        r#"printf "one\033[3;1Hthree\r\n""#,
        json!({ "no_gates": "only its text" }),
    );
    let id = r["run"].as_str().unwrap_or_default();
    let path = f.project_state().join("runs").join(id).join("record.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    let (now, then) = (
        "\"normaliser\": 2".to_owned(),
        format!("\"normaliser\": {version}"),
    );
    assert_eq!(text.matches(&now).count(), 1, "{text}");
    std::fs::write(&path, text.replace(&now, &then)).unwrap_or_else(|e| panic!("{e}"));
    release(&f, id);
    let shown = out(&f.run(&["show", id, "--output"], ""));
    let log = out(&f.run(&["log", id], ""));
    assert!(shown.contains(&log), "{shown}\n---\n{log}");
    log
}

/// The console's reading: the notes come from the record as soon as there is one, though the stored
/// files are as long as before.
#[test]
fn a_reading_from_before_the_record_is_not_kept() {
    let f = Fixture::new("tty-watched");
    let r = run(
        &f,
        r#"printf "one\r\n""#,
        json!({ "no_gates": "only its text" }),
    );
    let id = r["run"].as_str().unwrap_or_default();
    let path = f.project_state().join("runs").join(id).join("record.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_file(&path).unwrap_or_else(|e| panic!("{e}"));
    let store = ordo_store::ProjectStore::new(f.project_state());
    let watch = Watch {
        id: id.to_owned(),
        step: Some(1),
        stream: Stream::Out,
        raw: false,
        tail: None,
    };
    let before = watched(&store, &watch, None);
    assert_eq!((before.output.trim_end(), before.notes.len()), ("one", 0));
    let newer = text.replace("\"normaliser\": 2", "\"normaliser\": 3");
    assert_ne!(newer, text);
    std::fs::write(&path, newer).unwrap_or_else(|e| panic!("{e}"));
    let after = watched(&store, &watch, Some(&before));
    assert_eq!(after.output, before.output);
    assert_eq!(after.notes.len(), 1, "{:?}", after.notes);
    assert!(after.notes[0].contains("version 3"), "{:?}", after.notes);
}

#[test]
fn a_stored_output_is_read_with_the_version_of_its_record() {
    assert_eq!(log_of_version("tty-v2", 2), "one\n\nthree\n");
    assert_eq!(log_of_version("tty-v1", 1), "onethree\n");
    let newer = log_of_version("tty-v3", 3);
    let (note, text) = newer.split_once('\n').unwrap_or_default();
    assert!(note.contains("version 3"), "{note}");
    assert_eq!(text, "one\n\nthree\n");
}

#[test]
fn a_rule_for_the_start_of_a_line_sees_the_start_of_a_row() {
    let f = Fixture::new("tty-redact");
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"start\"\npattern = '^SECRET-[0-9]+'\n[[policy.redact]]\nname = \"gap\"\npattern = 'key: +[a-z]+'\n[policy.release]",
    );
    let script = r#"printf 'x\033[3;1HSECRET-1 tail\r\nkey:\033[12Cabc\r\nlast\r\n'"#;
    let r = run(&f, script, json!({ "no_gates": "only its text" }));
    let id = r["run"].as_str().unwrap_or_default();
    let step = f.project_state().join("runs").join(id).join("steps/1");
    let raw = std::fs::read(step.join("out.raw")).unwrap_or_else(|e| panic!("{e}"));
    let raw = String::from_utf8_lossy(&raw).into_owned();
    assert!(!raw.contains("SECRET-1"), "{raw:?}");
    assert!(!raw.contains("abc"), "{raw:?}");
    assert_eq!(r["steps"][0]["redactions"], json!({ "gap": 1, "start": 1 }));
    release(&f, id);
    assert_eq!(
        out(&f.run(&["log", id], "")),
        "x\n\n[REDACTED:start] tail\n[REDACTED:gap]\nlast\n"
    );
}

/// The program pauses inside the secret. ConPTY then ends a frame there, with the sequences that the
/// script itself writes for Linux. The script's text, which is redacted and counted as well, does not
/// have the secret.
#[test]
fn a_secret_that_was_drawn_in_two_frames_is_redacted_whole() {
    let f = Fixture::new("tty-frames");
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"key\"\npattern = 'SECRET-[0-9]+'\n[policy.release]",
    );
    let script = concat!(
        "printf 'SECRET-%s\\033[?25h\\033[?25l' 1\n",
        "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done\n",
        "printf '23456 x\\r\\nlast\\r\\n'\n",
    );
    let r = run(&f, script, json!({ "no_gates": "only its text" }));
    let id = r["run"].as_str().unwrap_or_default();
    let step = f.project_state().join("runs").join(id).join("steps/1");
    let raw = std::fs::read(step.join("out.raw")).unwrap_or_else(|e| panic!("{e}"));
    let raw = String::from_utf8_lossy(&raw).into_owned();
    assert!(raw.contains("[REDACTED:key]"), "{raw:?}");
    assert!(!raw.contains("23456"), "{raw:?}");
    assert_eq!(r["steps"][0]["redactions"], json!({ "key": 1 }));
}

/// More rows than the window has, empty lines among them, contract lines and a recap.
#[test]
fn gates_and_a_recap_after_more_rows_than_the_window_has() {
    let f = Fixture::new("tty-long");
    let script = concat!(
        "i=1; while [ $i -le 70 ]; do printf \"row $i\\r\\n\\r\\n\"; i=$((i+1)); done\n",
        "printf \"::gate $ORDO_NONCE free=12\\r\\n\\r\\n\"\n",
        r#"printf 'PLAY [all] ****\r\n\r\nTASK [one] ****\r\nok: [web]\r\n\r\nTASK [two] ****\r\nchanged: [web]\r\n\r\n'"#,
        "\n",
        r#"printf 'PLAY RECAP ****\r\nweb : ok=2 changed=1 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0\r\n\r\n'"#,
        "\nprintf \"::gate $ORDO_NONCE last=yes\\r\\n\"",
    );
    let recap = json!([
        { "name": "ansible.changed_tasks", "set": { "eq": ["two"] } },
        { "name": "ansible.total.changed", "eq": "1" }
    ]);
    let r = run(
        &f,
        script,
        json!({ "gates": [{ "name": "free", "eq": "12" }, { "name": "last", "eq": "yes" }],
                "parsers": [{ "parser": "ansible-recap", "gates": recap }] }),
    );
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["steps"][0]["warnings"], json!([]));
    assert_eq!(r["steps"][0]["gates"][0]["line"], 141);
    let id = r["run"].as_str().unwrap_or_default();
    release(&f, id);
    let log = out(&f.run(&["log", id], ""));
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!((lines[0], lines[1], lines[2]), ("row 1", "", "row 2"));
    assert_eq!((lines[138], lines[139]), ("row 70", ""));
    assert!(lines[140].starts_with("::gate "), "{}", lines[140]);
    assert_eq!(
        lines[142..146],
        ["PLAY [all] ****", "", "TASK [one] ****", "ok: [web]"]
    );
    assert_eq!(lines.len(), 154, "{log}");
}

/// Draws over a row that has text below it. The pause lets ConPTY draw what came before.
const OVER: &str = concat!(
    "printf \"first\\r\\n::gate $ORDO_NONCE n=1\\r\\n::set $ORDO_NONCE v=1\\r\\n\"\n",
    "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done\n",
    "printf '\\033[1;1Hother\\033[5;1Hend\\r\\n'\n",
);

const UNRESOLVED: &str = "cursor-unresolved: line 1: text above other text was changed";

fn warned(step: &Value) -> bool {
    let warnings = step["warnings"].as_array();
    warnings.is_some_and(|w| w.iter().any(|w| w["code"] == "cursor-unresolved"))
}

#[test]
fn no_gate_passes_on_a_terminal_that_was_not_followed() {
    let f = Fixture::new("tty-unresolved");
    let r = run(
        &f,
        OVER,
        json!({ "gates": [{ "name": "n", "eq": "1", "waivable": true }],
                "parsers": [{ "parser": "ansible-recap",
                              "gates": [{ "name": "ansible.total.changed", "eq": "0" }] }] }),
    );
    let step = &r["steps"][0];
    assert_eq!(r["state"], "failed", "{r}");
    assert_eq!((&step["rc"], &step["reason"]), (&json!(0), &json!("gate")));
    for gate in step["gates"].as_array().into_iter().flatten() {
        assert_eq!(gate["reason"], "cursor-unresolved", "{gate}");
        assert_eq!(gate["actual"], Value::Null, "{gate}");
    }
    assert_eq!(step["gates"].as_array().map(Vec::len), Some(2));
    assert_eq!(step["parsers"][0]["outcome"], "parser-not-run");
    assert_eq!(step["parsers"][0]["error"], "cursor-unresolved");
    assert!(warned(step), "{step}");
    let id = r["run"].as_str().unwrap_or_default();
    release(&f, id);
    for args in [&["show", id, "--output"][..], &["log", id]] {
        let text = out(&f.run(args, ""));
        assert!(text.contains(&format!("-- step 1: {UNRESOLVED}")), "{text}");
    }
}

#[test]
fn without_gates_an_unresolved_movement_is_only_a_warning() {
    let f = Fixture::new("tty-warning");
    let r = run(&f, OVER, json!({ "no_gates": "only its text" }));
    assert_eq!(r["state"], "succeeded", "{r}");
    assert!(warned(&r["steps"][0]), "{r}");
}

/// A pipeline whose tty step runs `OVER`; `more` is what else the step has.
fn start(f: &Fixture, more: &str) -> common::Pty {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let pipeline = format!(
        r#"schema = 1
id = "over"
kind = "pipeline"
title = "over"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "draw"
  type = "run"
  executor = "box"
  tty = true
  script = '''
{OVER}'''
  no_gates = "only its text"
  {more}
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["draw.output"]
"#
    );
    f.put(".ordo/pipelines/over.toml", &pipeline);
    let mut pty = f.pty(&["start", "over"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty
}

#[test]
fn a_step_that_declares_sets_fails_on_a_terminal_that_was_not_followed() {
    let f = Fixture::new("tty-sets");
    let mut pty = start(&f, "sets = [\"v\"]");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    let step = &r["steps"][0];
    assert_eq!(step["outcome"], "failed", "{r}");
    assert_eq!(step["reason"], "cursor-unresolved", "{r}");
}

#[test]
fn an_approve_step_tells_that_the_output_was_not_followed() {
    let f = Fixture::new("tty-approve-step");
    let mut pty = start(&f, "");
    let text = pty.expect("approve step ok: type");
    assert!(
        text.contains(&format!("draw.output: {UNRESOLVED}")),
        "{text}"
    );
    let at = text.rfind("step document sha256: ").map_or(0, |at| at + 22);
    pty.type_line(&text[at..at + 8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}
