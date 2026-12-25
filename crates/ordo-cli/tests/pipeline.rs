//! Pipeline runs in the operator client, end to end in a pseudo-terminal (spec 11; D28-D31,
//! D35, D38, D46): the input form, the approval document, approve steps, `::set` values reaching
//! later steps, references to earlier gates, waivers and finally steps.

mod common;

use common::{Fixture, code, document_hash, record};

const FLOW: &str = r#"schema = 1
id = "flow"
kind = "pipeline"
title = "flow {{ inputs.target }}"
locks = ["host:{{ inputs.target }}"]
[inputs.target]
type = "choice"
choices.glob = ".ordo/targets/*"
[inputs.count]
type = "int"
[[stages]]
id = "check"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "sh"
  script = "echo checking $ORDO_INPUT_TARGET $ORDO_INPUT_COUNT\nordo_set x seven\nordo_gate n 7"
  sets = ["x"]
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["check.output", "check.gates"]
[[stages]]
id = "real"
  [[stages.steps]]
  id = "real"
  type = "run"
  executor = "sh"
  script = "echo got $ORDO_VAR_CHECK_X\nordo_gate m 7"
  [[stages.steps.gates]]
  name = "m"
  eq = "${steps.check.gates.n}"
[[finally]]
id = "cleanup"
type = "run"
when = "always"
executor = "sh"
script = "echo cleanup"
no_gates = "cleanup"
"#;

const FAIL: &str = r#"schema = 1
id = "fail"
kind = "pipeline"
title = "fail"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 8"
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  waivable = true
[[finally]]
id = "always1"
type = "run"
when = "always"
executor = "sh"
script = "echo always"
no_gates = "cleanup"
[[finally]]
id = "offer1"
type = "run"
when = "offer"
executor = "sh"
script = "echo offered"
no_gates = "cleanup"
"#;

const GATE_FIRST: &str = r#"schema = 1
id = "gatefirst"
kind = "pipeline"
title = "approve first"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "go"
  type = "approve"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo a"
  no_gates = "demo"
[[finally]]
id = "cleanup"
type = "run"
when = "always"
executor = "sh"
script = "echo cleanup"
no_gates = "cleanup"
"#;

fn with_pipelines(f: &Fixture) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/flow.toml", FLOW);
    f.put(".ordo/pipelines/fail.toml", FAIL);
    f.put(".ordo/pipelines/gatefirst.toml", GATE_FIRST);
    f.put(".ordo/targets/alpha", "");
    f.put(".ordo/targets/beta", "");
}

/// The last hash printed after `label`.
fn last_hash(text: &str, label: &str) -> String {
    let at = text
        .rfind(label)
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    text[at + label.len()..].chars().take(64).collect()
}

fn whats(r: &serde_json::Value) -> Vec<String> {
    r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| a["what"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn start_refuses_in_an_agent_context() {
    let f = Fixture::new("start-agent");
    with_pipelines(&f);
    let o = f.run(&["start", "flow"], "");
    assert_eq!(code(&o), 14);
}

#[test]
fn a_pipeline_runs_with_an_approve_step_set_values_and_references() {
    let f = Fixture::new("flow");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "flow", "--input", "count=3"]);
    pty.expect("input target (number");
    pty.type_line("1");
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("flow: flow alpha"), "{text}");
    assert!(
        text.contains("# ORDO_VAR_CHECK_X: assigned at step start from step check"),
        "{text}"
    );
    let hash = document_hash(&text);
    pty.type_line(&hash[..8]);
    let text = pty.expect("approve step ok: type");
    assert!(text.contains("checking alpha 3"), "{text}");
    let step_hash = last_hash(&text, "step document sha256: ");
    pty.type_line(&step_hash[..8]);
    pty.expect("succeeded");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["kind"], "pipeline");
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["title"], "flow alpha");
    assert_eq!(r["inputs"]["target"], "alpha");
    assert_eq!(r["inputs"]["count"], "3");
    assert_eq!(whats(&r), ["run", "step:ok"]);
    assert_eq!(r["approvals"][0]["sha256"], hash.as_str());
    assert_eq!(r["approvals"][1]["sha256"], step_hash.as_str());
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = steps.iter().filter_map(|s| s["id"].as_str()).collect();
    assert_eq!(ids, ["check", "ok", "real"]);
    assert_eq!(steps[1]["type"], "approve");
    for k in [
        "executor",
        "handoff",
        "io",
        "killed",
        "normaliser",
        "lossy_chars",
        "output",
    ] {
        assert!(steps[1].get(k).is_none(), "D72: {k} in an approve step");
        assert!(steps[0].get(k).is_some(), "{k} missing in a step that ran");
    }
    assert!(
        steps[2]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("seven"),
        "{}",
        steps[2]["text"]
    );
    assert_eq!(steps[2]["gates"][0]["resolved"]["eq"], "7");
    assert_eq!(steps[2]["gates"][0]["result"], "pass");
    assert_eq!(steps[2]["locks"][0], "host:alpha");
    assert_eq!(r["finally"][0]["id"], "cleanup");
    assert_eq!(r["finally"][0]["n"], 4);
    assert_eq!(r["finally"][0]["outcome"], "passed");
}

#[test]
fn declining_at_an_approve_step_rejects_the_run_and_runs_always_finally_steps() {
    let f = Fixture::new("flow-decline");
    with_pipelines(&f);
    let mut pty = f.pty(&[
        "start",
        "flow",
        "--input",
        "count=3",
        "--input",
        "target=beta",
    ]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step ok: type");
    pty.type_line("n");
    pty.expect("earlier steps ran");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["reason"], "declined");
    assert_eq!(r["steps"][0]["outcome"], "passed");
    assert_eq!(r["steps"][1]["outcome"], "failed");
    assert_eq!(r["finally"][0]["outcome"], "passed");
}

#[test]
fn a_waiver_in_a_pipeline_is_recorded_per_step_and_gate() {
    let f = Fixture::new("pwaive");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "fail"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("a: gate n failed and is waivable");
    pty.type_line("eight is fine");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(whats(&r), ["run", "waiver:a/n"]);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    let finally: Vec<&str> = r["finally"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["outcome"].as_str())
        .collect();
    assert_eq!(finally, ["passed", "passed"]);
}

#[test]
fn after_a_failure_always_steps_run_and_offer_steps_are_asked_d46() {
    let f = Fixture::new("poffer");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "fail"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("note to waive it");
    pty.type_line("");
    pty.expect("run finally step offer1");
    pty.type_line("y");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(whats(&r), ["run", "finally:offer1"]);
    assert_eq!(r["finally"][0]["outcome"], "passed");
    assert_eq!(r["finally"][1]["outcome"], "passed");
    assert_eq!(r["finally"][1]["n"], 3);
}

#[test]
fn finally_steps_are_skipped_when_no_run_step_was_spawned_d46() {
    let f = Fixture::new("pskip");
    with_pipelines(&f);
    let mut pty = f.pty(&["start", "gatefirst"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step go: type");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(r["finally"][0]["outcome"], "skipped");
    assert_eq!(r["finally"][0]["rc"], serde_json::Value::Null);
    assert!(r["finally"][0].get("executor").is_none(), "D72");
    assert!(r["finally"][0].get("output").is_none(), "D72");
}

const SECRET: &str = r#"schema = 1
id = "secret"
kind = "pipeline"
title = "secret"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_gate tok \"tok-$(echo abc)\""
  [[stages.steps.gates]]
  name = "tok"
  match = "tok-.*"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "ordo_gate same \"tok-$(echo abc)\""
  [[stages.steps.gates]]
  name = "same"
  eq = "${steps.a.gates.tok}"
"#;

#[test]
fn references_resolve_from_raw_values_and_the_record_holds_them_redacted() {
    let f = Fixture::new("predact");
    with_pipelines(&f);
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"tok\"\npattern = 'tok-[a-z]+'\n[policy.release]",
    );
    f.put(".ordo/pipelines/secret.toml", SECRET);
    let mut pty = f.pty(&["start", "secret"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["steps"][1]["gates"][0]["result"], "pass");
    assert_eq!(
        r["steps"][1]["gates"][0]["resolved"]["eq"],
        "[REDACTED:tok]"
    );
    assert_eq!(r["steps"][1]["gates"][0]["actual"], "[REDACTED:tok]");
    assert!(!r.to_string().contains("tok-abc"), "{r}");
}

const PARSED: &str = r#"schema = 1
id = "parsed"
kind = "pipeline"
title = "parsed"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "play"
  type = "run"
  executor = "sh"
  script = "echo 'TASK [one] ***'\necho 'changed: [web]'\necho 'PLAY RECAP ***'\necho 'web : ok=2 changed=1 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0'"
  [[stages.steps.parsers]]
  parser = "ansible-recap"
  [[stages.steps.parsers.gates]]
  name = "ansible.web.failed"
  int = { eq = 0 }
  [[stages.steps]]
  id = "after"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 1\nordo_gate tasks 'one'"
  [[stages.steps.gates]]
  name = "n"
  int = { eq = "${steps.play.parsed.ansible.web.changed}" }
  [[stages.steps.gates]]
  name = "tasks"
  set = { eq = "${steps.play.parsed.ansible.changed_tasks}" }
"#;

#[test]
fn later_steps_reference_parsed_values_d78() {
    let f = Fixture::new("pparsed");
    with_pipelines(&f);
    f.put(".ordo/pipelines/parsed.toml", PARSED);
    let mut pty = f.pty(&["start", "parsed"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded", "{r}");
    assert_eq!(r["steps"][0]["parsed"]["ansible.web.changed"], "1");
    assert_eq!(
        r["steps"][0]["parsed"]["ansible.changed_tasks"],
        serde_json::json!(["one"])
    );
    assert_eq!(r["steps"][1]["gates"][0]["resolved"]["int"]["eq"], "1");
    assert_eq!(r["steps"][1]["gates"][1]["result"], "pass");
}

const NUL_VALUE: &str = r#"schema = 1
id = "crvalue"
kind = "pipeline"
title = "cr value"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "printf '::set %s x=one\\000two\\n' \"$ORDO_NONCE\"\nexit 1"
  sets = ["x"]
  no_gates = "demo"
[[finally]]
id = "after"
type = "run"
when = "always"
executor = "sh"
script = "echo \"got [$ORDO_VAR_A_X]\""
no_gates = "cleanup"
"#;

#[test]
fn a_value_with_nul_is_never_exported_and_the_run_goes_on_d28() {
    let f = Fixture::new("pcr");
    with_pipelines(&f);
    f.put(".ordo/pipelines/crvalue.toml", NUL_VALUE);
    let mut pty = f.pty(&["start", "crvalue"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("got []");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    let warnings = r["steps"][0]["warnings"].to_string();
    assert!(warnings.contains("var-not-exported"), "{warnings}");
    assert_eq!(r["finally"][0]["outcome"], "passed");
    let text = r["finally"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("# ORDO_VAR_A_X:"), "{text}");
    assert!(text.contains("unset ORDO_VAR_A_X"), "{text}");
}

#[test]
fn an_approve_step_refuses_an_output_that_changed_since_the_step_ran_d29() {
    let f = Fixture::new("ptamper");
    with_pipelines(&f);
    let runs = f.project_state().join("runs");
    let runs = runs.to_string_lossy().replace('\\', "/");
    let tamper = format!(
        r#"schema = 1
id = "tamper"
kind = "pipeline"
title = "tamper"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo hello"
  no_gates = "demo"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "for f in '{runs}'/*/steps/1/out.raw; do echo changed >> \"$f\"; done"
  no_gates = "demo"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["a.output"]
"#
    );
    f.put(".ordo/pipelines/tamper.toml", &tamper);
    let mut pty = f.pty(&["start", "tamper"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("n to decline, Ctrl-C to cancel:");
    let doc = &text[text.find("approve step ok").unwrap_or_default()..];
    assert!(
        doc.contains("a.output: output changed or unreadable since the step ran"),
        "{text}"
    );
    assert!(!doc.contains("hello"), "{text}");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    pty.expect("that is not the step document's hash");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected");
    assert_eq!(whats(&r), ["run"]);
}

const CANCEL_FINALLY: &str = r#"schema = 1
id = "cfin"
kind = "pipeline"
title = "cancel in finally"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "exit 1"
  no_gates = "demo"
[[finally]]
id = "slow"
type = "run"
when = "always"
executor = "sh"
script = "echo slow-$((1 + 1))\nwhile :; do :; done"
no_gates = "cleanup"
[[finally]]
id = "two"
type = "run"
when = "always"
executor = "sh"
script = "echo two-ran"
no_gates = "cleanup"
[[finally]]
id = "three"
type = "run"
when = "offer"
executor = "sh"
script = "echo three-ran"
no_gates = "cleanup"
"#;

#[test]
fn a_cancel_during_finally_offers_the_remaining_finally_steps_d66() {
    let f = Fixture::new("pcfin");
    with_pipelines(&f);
    f.put(".ordo/pipelines/cfin.toml", CANCEL_FINALLY);
    let mut pty = f.pty(&["start", "cfin"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("slow-2");
    pty.type_bytes(b"\x03");
    pty.expect("cancel the run? [y/N]");
    pty.type_line("y");
    let text = pty.expect("run finally step two");
    assert!(
        text.contains("ALWAYS: finally step two is a cleanup"),
        "{text}"
    );
    pty.type_line("y");
    pty.expect("run finally step three");
    pty.type_bytes(b"\x03");
    // The run had failed before the cancel: its result stays failed.
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    let outcomes: Vec<&str> = r["finally"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["cancelled", "passed", "skipped"]);
    assert_eq!(whats(&r), ["run", "finally:two"]);
}

#[test]
fn a_cancel_during_finally_after_a_succeeded_main_phase_ends_cancelled_d95() {
    let f = Fixture::new("pcfin2");
    with_pipelines(&f);
    f.put(
        ".ordo/pipelines/cfin.toml",
        &CANCEL_FINALLY.replace("script = \"exit 1\"", "script = \"exit 0\""),
    );
    let mut pty = f.pty(&["start", "cfin"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("slow-2");
    pty.type_bytes(b"\x03");
    pty.expect("cancel the run? [y/N]");
    pty.type_line("y");
    pty.expect("run finally step two");
    pty.type_line("y");
    pty.expect("run finally step three");
    pty.type_line("y");
    // The offers after the cancel do not change the state: cancelled, exit 3.
    assert_eq!(pty.wait(), 3, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "cancelled");
    assert_eq!(r["reason"], "finally-cancelled");
}

#[test]
fn a_step_whose_started_event_cannot_be_written_is_not_spawned() {
    let f = Fixture::new("pjournal");
    with_pipelines(&f);
    let flag = f.project_state().join("go");
    let broken = format!(
        r#"schema = 1
id = "broken"
kind = "pipeline"
title = "journal breaks"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo a-$((1 + 1))\nwhile [ ! -e '{}' ]; do :; done"
  no_gates = "demo"
  [[stages.steps]]
  id = "b"
  type = "run"
  executor = "sh"
  script = "echo b-$((1 + 1))"
  no_gates = "demo"
"#,
        flag.to_string_lossy().replace('\\', "/")
    );
    f.put(".ordo/pipelines/broken.toml", &broken);
    let mut pty = f.pty(&["start", "broken"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("a-2");
    // The journal becomes unwritable while step a runs: a directory where the file was.
    let runs = f.project_state().join("runs");
    for run in std::fs::read_dir(&runs).unwrap_or_else(|e| panic!("{e}")) {
        let events = run
            .unwrap_or_else(|e| panic!("{e}"))
            .path()
            .join("events.jsonl");
        std::fs::remove_file(&events).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir(&events).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::write(&flag, "").unwrap_or_else(|e| panic!("{e}"));
    pty.expect("journal-failed");
    pty.wait();
    assert!(!pty.text().contains("b-2"), "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed");
    assert_eq!(r["reason"], "journal-failed");
    assert_eq!(r["steps"][0]["outcome"], "passed");
    assert_eq!(r["steps"][1]["outcome"], "failed");
    assert_eq!(r["steps"][1]["rc"], serde_json::Value::Null);
    assert_eq!(r["steps"][1]["warnings"][0]["code"], "journal-failed");
}

#[test]
fn pipelines_lists_inputs_and_discovered_glob_choices() {
    let f = Fixture::new("plist");
    with_pipelines(&f);
    let o = f.run(&["pipelines", "--json"], "");
    assert_eq!(code(&o), 0, "{}", common::err(&o));
    let v: serde_json::Value =
        serde_json::from_str(&common::out(&o)).unwrap_or_else(|e| panic!("{e}"));
    let flow = v["pipelines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == "flow")
        .cloned()
        .unwrap_or_default();
    assert_eq!(flow["title"], "flow {{ inputs.target }}");
    assert_eq!(flow["needs_definitions_ref"], false);
    let target = flow["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["name"] == "target")
        .cloned()
        .unwrap_or_default();
    assert_eq!(target["type"], "choice");
    assert_eq!(target["choices"], serde_json::json!(["alpha", "beta"]));
}

#[test]
fn submit_pipeline_checks_inputs_and_the_operator_takes_the_request() {
    let f = Fixture::new("psubmit");
    with_pipelines(&f);
    for bad in [
        vec!["submit", "pipeline", "flow", "--input", "target=gamma"],
        vec!["submit", "pipeline", "flow", "--input", "count=three"],
        vec!["submit", "pipeline", "flow", "--input", "nope=1"],
        vec!["submit", "pipeline", "absent"],
    ] {
        let o = f.run(&bad, "");
        assert_eq!(code(&o), 10, "{bad:?}: {}", common::err(&o));
    }
    let o = f.run(
        &[
            "submit",
            "pipeline",
            "flow",
            "--input",
            "target=beta",
            "--input",
            "count=2",
            "--context",
            "from a test",
        ],
        "",
    );
    assert_eq!(code(&o), 0, "{}", common::err(&o));
    let id = common::out(&o).trim().to_owned();
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("(fixed by the request)"), "{text}");
    assert!(text.contains("context: from a test"), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("approve step ok: type");
    let w = f.run(&["wait", &id, "--json", "--timeout", "1s"], "");
    assert_eq!(code(&w), 6, "{}", common::err(&w));
    let v: serde_json::Value =
        serde_json::from_str(&common::out(&w)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["state"], "waiting_human");
    assert_eq!(v["next"], "approve ok");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let w = f.run(&["wait", &id, "--json"], "");
    assert_eq!(code(&w), 5, "{}", common::err(&w));
    let v: serde_json::Value =
        serde_json::from_str(&common::out(&w)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        v["note"],
        "declined at approve step ok; earlier steps may have run, see the record"
    );
    let r = record(&f);
    assert_eq!(r["definition"]["context"], "from a test");
    assert_eq!(r["inputs"]["target"], "beta");
}

#[test]
fn a_queued_request_or_block_that_is_not_utf8_is_invalid() {
    let block = r#"{"schema":1,"kind":"block","title":"t","executor":"sh","script":"echo hi","no_gates":"x"}"#;
    for kind in ["start", "block"] {
        let f = Fixture::new(&format!("putf8-{kind}"));
        with_pipelines(&f);
        let o = match kind {
            "start" => f.run(
                &["submit", "pipeline", "flow", "--input", "target=beta"],
                "",
            ),
            _ => f.run(&["submit", "block", "-"], block),
        };
        assert_eq!(code(&o), 0, "{}", common::err(&o));
        let id = common::out(&o).trim().to_owned();
        let queued = f.project_state().join("queue").join(format!("{id}.json"));
        let mut bytes = std::fs::read(&queued).unwrap_or_else(|e| panic!("{e}"));
        let at = bytes.len() / 2;
        bytes.insert(at, 0xff);
        std::fs::write(&queued, bytes).unwrap_or_else(|e| panic!("{e}"));
        let mut pty = f.pty(&["approve", &id]);
        pty.expect("not valid UTF-8");
        assert_eq!(pty.wait(), 10, "{kind}: {}", pty.text());
        assert_eq!(record(&f)["state"], "rejected", "{kind}");
    }
}

#[test]
fn validate_detects_what_it_reads_d53() {
    let f = Fixture::new("pvalidate");
    with_pipelines(&f);
    let block = "\u{feff}  {\"schema\":1,\"kind\":\"block\",\"title\":\"t\",\"executor\":\"sh\",\"script\":\"true\",\"no_gates\":\"x\"}";
    let start = r#"{"schema":1,"kind":"start","pipeline":"flow","inputs":{"target":"alpha"}}"#;
    let cases: Vec<(String, Vec<&str>, &str)> = vec![
        (block.to_owned(), vec![], "valid\n"),
        (start.to_owned(), vec![], "valid start request\n"),
        (FLOW.to_owned(), vec![], "valid pipeline\n"),
        (
            common::PROJECT_MINIMAL.to_owned(),
            vec![],
            "valid project config\n",
        ),
        (FLOW.to_owned(), vec!["--kind", "project"], ""),
    ];
    for (text, extra, said) in cases {
        let mut args = vec!["validate", "-"];
        args.extend(extra.iter().copied());
        let o = f.run(&args, &text);
        if said.is_empty() {
            assert_eq!(code(&o), 10, "{args:?}: {}", common::out(&o));
            continue;
        }
        assert_eq!(code(&o), 0, "{args:?}: {}", common::err(&o));
        assert_eq!(common::out(&o), said);
    }
    let bad = start.replace("alpha", "gamma");
    assert_eq!(code(&f.run(&["validate", "-"], &bad)), 10);
}

/// The record of `run`, taken for that of a probe: `show`, `show --json` and the console's Agent
/// view give what they gave for a pipeline, `was` (D150).
fn a_probe_withholds_as_much(f: &Fixture, run: &str, was: &str) {
    let path = f.project_state().join("runs").join(run).join("record.json");
    let before = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    let text = common::out(&f.run(&["show", run], ""));
    assert!(before.contains("seven"), "{before}");
    let kind = |k: &str| format!("\"kind\": \"{k}\",\n  \"title\"");
    assert!(before.contains(&kind("pipeline")), "{before}");
    let probe = before.replacen(&kind("pipeline"), &kind("probe"), 1);
    std::fs::write(&path, probe).unwrap_or_else(|e| panic!("{e}"));
    let shown = common::out(&f.run(&["show", run, "--json"], ""));
    let same = was.replacen("\"kind\":\"pipeline\",\"obl", "\"kind\":\"probe\",\"obl", 1);
    assert_ne!(same, was);
    assert_eq!(shown, same);
    let store = ordo_store::ProjectStore::new(f.project_state());
    let seen = ordo_store::view::seen(&store, run).unwrap_or_else(|e| panic!("{}", e.message));
    let agent = ordo_store::view::show_json(run, &seen).to_string();
    assert_eq!(format!("{agent}\n"), same);
    assert_eq!(common::out(&f.run(&["show", run], "")), text);
    std::fs::write(&path, before).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn before_release_a_pipeline_record_withholds_values_in_every_step() {
    let f = Fixture::new("pwithhold");
    with_pipelines(&f);
    let mut pty = f.pty(&[
        "start",
        "flow",
        "--input",
        "count=3",
        "--input",
        "target=alpha",
    ]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("approve step ok: type");
    pty.type_line(&last_hash(&text, "step document sha256: ")[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let run = record(&f)["run"].as_str().unwrap_or_default().to_owned();
    let o = f.run(&["show", &run, "--json"], "");
    assert_eq!(code(&o), 0, "{}", common::err(&o));
    let v: serde_json::Value =
        serde_json::from_str(&common::out(&o)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["released"], false);
    for s in v["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(v["finally"].as_array().into_iter().flatten())
    {
        for k in ["text", "vars", "infos", "output"] {
            assert!(s.get(k).is_none(), "{k} visible in {s}");
        }
        for g in s["gates"].as_array().into_iter().flatten() {
            assert!(
                g.get("actual").is_none() && g.get("resolved").is_none(),
                "{g}"
            );
        }
    }
    assert!(!common::out(&o).contains("seven"), "{}", common::out(&o));
    a_probe_withholds_as_much(&f, &run, &common::out(&o));
    let o = f.run(&["show", &run], "");
    let text = common::out(&o);
    assert!(text.contains("step 4 cleanup (finally): passed"), "{text}");
    assert!(
        text.contains("step 2 ok (stage check): approve, passed"),
        "{text}"
    );
    assert!(text.contains("output withheld until release"), "{text}");
    assert_eq!(code(&f.run(&["log", &run, "--step", "4"], "")), 8);
    let mut pty = f.pty(&["release", &run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let o = f.run(&["show", &run, "--json"], "");
    assert!(common::out(&o).contains("seven"), "{}", common::out(&o));
    let o = f.run(&["show", &run, "--output"], "");
    assert!(common::out(&o).contains("cleanup"), "{}", common::out(&o));
}

const MULTI: &str = r#"schema = 1
id = "multi"
kind = "pipeline"
title = "prune {{ inputs.prune }}"
[inputs.prune]
type = "choice"
multi = true
choices.glob = ".ordo/targets/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo prune=[$ORDO_INPUT_PRUNE]"
  no_gates = "demo"
"#;

fn run_multi(f: &Fixture, args: &[&str], answer: Option<&str>) -> String {
    let mut pty = f.pty(args);
    if let Some(a) = answer {
        pty.expect("input prune (numbers or values, space-separated; - for none");
        pty.type_line(a);
    }
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    pty.text()
}

#[test]
fn a_multi_choice_is_one_canonical_set_from_the_command_line_and_the_form_d37_d89() {
    let f = Fixture::new("pmulti");
    with_pipelines(&f);
    f.put(".ordo/pipelines/multi.toml", MULTI);
    let text = run_multi(
        &f,
        &[
            "start",
            "multi",
            "--input",
            "prune=beta",
            "--input",
            "prune=alpha",
        ],
        None,
    );
    assert!(text.contains("prune=[alpha beta]"), "{text}");
    assert!(text.contains("multi: prune alpha beta"), "{text}");
    let text = run_multi(&f, &["start", "multi"], Some("2 1"));
    assert!(text.contains("prune=[alpha beta]"), "{text}");
    let text = run_multi(&f, &["start", "multi"], Some("-"));
    assert!(text.contains("prune=[]"), "{text}");
    let o = f.run(
        &[
            "submit",
            "pipeline",
            "multi",
            "--input",
            "prune=alpha",
            "--input",
            "prune=alpha",
        ],
        "",
    );
    assert_eq!(code(&o), 10, "{}", common::err(&o));
}

/// A lock file that cannot be opened: a directory stands in its place.
#[test]
fn a_lock_error_ends_the_run_failed_with_its_reason_and_finally_steps_follow() {
    let step = |id: &str, locks: &str| {
        format!(
            "id = \"{id}\"\ntype = \"run\"\nexecutor = \"sh\"\nscript = \"echo ran-{id}\"\n{locks}no_gates = \"demo\"\n"
        )
    };
    let lock = "locks = [\"host:a\"]\n";
    let pipe = format!(
        "schema = 1\nid = \"err\"\nkind = \"pipeline\"\ntitle = \"err\"\n[[stages]]\nid = \"only\"\n[[stages.steps]]\n{}[[stages.steps]]\n{}[[finally]]\nwhen = \"always\"\n{}[[finally]]\nwhen = \"always\"\n{}",
        step("a", ""),
        step("b", lock),
        step("c", lock),
        step("d", "")
    );
    let f = Fixture::new("lockerr");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/err.toml", &pipe);
    std::fs::create_dir_all(f.project_state().join("locks").join("host%3Aa.lock"))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["start", "err"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    assert!(pty.text().contains("ordo: lock host:a: "), "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed", "{r}");
    assert_eq!(r["reason"], "lock-failed", "{r}");
    assert!(
        r.get("cancel").is_none_or(serde_json::Value::is_null),
        "{r}"
    );
    let done = |i: usize| {
        (
            r["finally"][i]["outcome"].clone(),
            r["finally"][i]["reason"].clone(),
        )
    };
    assert_eq!(done(0), ("failed".into(), "lock-failed".into()), "{r}");
    assert_eq!(done(1).0, "passed", "{r}");
}

const LOOK: &str = r#"schema = 1
id = "look"
kind = "probe"
title = "a probe"
stale_after = "1h"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo looked"
  timeout = "1m"
  no_gates = "demo"
"#;

#[test]
fn a_probe_is_refused_wherever_a_pipeline_starts_d52() {
    let f = Fixture::new("pprobe");
    with_pipelines(&f);
    f.put(".ordo/pipelines/look.toml", LOOK);
    let why = "look: a probe runs only from a refresh, which a human starts: ordo refresh look";
    let entries = |dir: &str| {
        let all = std::fs::read_dir(f.project_state().join(dir));
        all.map_or(0, Iterator::count)
    };
    let mut pty = f.pty(&["start", "look"]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    assert!(pty.text().contains(why), "{}", pty.text());
    let o = f.run(&["submit", "pipeline", "look"], "");
    assert_eq!(code(&o), 10, "{}", common::out(&o));
    assert!(common::err(&o).contains(why), "{}", common::err(&o));
    let request = r#"{"schema":1,"kind":"start","pipeline":"look","inputs":{}}"#;
    assert_eq!(code(&f.run(&["validate", "-"], request)), 10);
    assert_eq!((entries("runs"), entries("queue")), (0, 0));

    // A request that is in the queue already, as an older ordo could have written it.
    let o = f.run(&["submit", "pipeline", "gatefirst"], "");
    assert_eq!(code(&o), 0, "{}", common::err(&o));
    let id = common::out(&o).trim().to_owned();
    let queued = f.project_state().join("queue").join(format!("{id}.json"));
    let text = std::fs::read_to_string(&queued).unwrap_or_else(|e| panic!("{e}"));
    assert!(text.contains("\"gatefirst\""), "{text}");
    let text = text.replace("\"gatefirst\"", "\"look\"");
    std::fs::write(&queued, text).unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    assert!(pty.text().contains(why), "{}", pty.text());
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["reason"]),
        (&"rejected".into(), &"invalid".into())
    );
    assert_eq!(r["steps"], serde_json::json!([]), "{r}");
    assert_eq!(code(&f.run(&["wait", &id, "--json"], "")), 10);
}
