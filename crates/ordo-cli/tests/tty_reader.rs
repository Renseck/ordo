//! A tty step whose output has cursor movements, through the operator client (spec 9.3, 9.4 and
//! 10.2). The movements are in the scripts: on Linux they reach ordo as they are, on Windows ConPTY
//! draws the same screen in its own way.

mod common;

use common::{Fixture, document_hash, out, record, submit};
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
    let mut pty = f.pty(&["release", id]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let shown = out(&f.run(&["show", id, "--output"], ""));
    let log = out(&f.run(&["log", id], ""));
    assert!(shown.contains(&log), "{shown}\n---\n{log}");
    log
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
    let mut pty = f.pty(&["release", id]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(
        out(&f.run(&["log", id], "")),
        "x\n\n[REDACTED:start] tail\n[REDACTED:gap]\nlast\n"
    );
}
