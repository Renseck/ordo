//! Parser scripts end to end (spec 10.7, D42, D45, D82): `terraform-plan` through the step's
//! executor, stdout in memory only, stderr stored and redacted, rc, `parser-not-run`.

mod common;

use common::{Fixture, document_hash, record};

const PLAN: &str = r#"schema = 1
id = "plan"
kind = "pipeline"
title = "plan"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "plan"
  type = "run"
  executor = "sh"
  script = '''
printf '%s\n' '{"format_version":"1.2","errored":false,"complete":true,"resource_changes":[{"address":"x.y","change":{"actions":["create"]}}]}' > "$ORDO_ARTIFACT_PLAN"
STEP_EXIT
'''
  produces = [{ name = "plan", path = "plan.json" }]
  [[stages.steps.parsers]]
  parser = "terraform-plan"
  artifact = "plan"
  script = '''
printf 'reading TOKEN-123\n' >&2
while IFS= read -r line; do printf '%s\n' "$line"; done < "$ORDO_ARTIFACT_PLAN"
PARSER_EXIT
'''
  [[stages.steps.parsers.gates]]
  name = "tf.add"
  int = { eq = 1 }
  [[stages.steps.parsers.gates]]
  name = "tf.no_changes"
  eq = "false"
  [[stages.steps.parsers.gates]]
  name = "tf.addresses.destroy"
  set = { empty = true }
"#;

fn setup(f: &Fixture, step_exit: &str, parser_exit: &str) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let root = f
        .root
        .join("artifacts")
        .to_string_lossy()
        .replace('\\', "/");
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    f.edit_project(
        "[executors.box]\n",
        &format!(
            "[executors.sh.artifacts]\nroot = '{root}'\nconsole_root = '{root}'\n\n[executors.box]\n"
        ),
    );
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"tok\"\npattern = 'TOKEN-[0-9]+'\n[policy.release]",
    );
    let text = PLAN
        .replace("STEP_EXIT", step_exit)
        .replace("PARSER_EXIT", parser_exit);
    f.put(".ordo/pipelines/plan.toml", &text);
}

fn start(f: &Fixture) -> (u32, String) {
    let mut pty = f.pty(&["start", "plan"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains("parser 1 terraform-plan on artifact plan"),
        "{text}"
    );
    assert!(text.contains("parser script text:"), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    let rc = pty.wait();
    (rc, pty.text())
}

#[test]
fn a_parser_script_reads_the_artifact_and_its_gates_pass() {
    let f = Fixture::new("pscript");
    setup(&f, "true", "true");
    let (rc, text) = start(&f);
    assert_eq!(rc, 0, "{text}");
    let after = text
        .rfind("approve: type")
        .map_or(text.as_str(), |i| &text[i..]);
    assert!(
        !after.contains("format_version"),
        "parser stdout is never shown"
    );
    let r = record(&f);
    assert_eq!(r["state"], "succeeded", "{r}");
    let step = &r["steps"][0];
    assert_eq!(step["parsed"]["tf.add"], "1");
    assert_eq!(step["parsed"]["tf.addresses.change"], serde_json::json!([]));
    let p = &step["parsers"][0];
    assert_eq!(p["outcome"], "parsed");
    assert_eq!(p["rc"], 0);
    let ptext = p["text"].as_str().unwrap_or_default();
    assert!(ptext.contains("ORDO_ARTIFACT_PLAN="), "{ptext}");
    assert!(!ptext.contains("ORDO_NONCE="), "{ptext}");
    let run = r["run"].as_str().unwrap_or_default();
    let dir = f.project_state().join("runs").join(run).join("steps/1");
    let err = std::fs::read_to_string(dir.join("parser-1.err.raw")).unwrap_or_default();
    assert_eq!(err, "reading [REDACTED:tok]\n");
    assert_eq!(p["stderr"]["bytes"], 23);
    let out = std::fs::read_to_string(dir.join("out.raw")).unwrap_or_default();
    assert!(!out.contains("format_version"), "{out}");
    let names: Vec<String> = std::fs::read_dir(&dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        !names.iter().any(|n| n.starts_with("parser-1.out")),
        "{names:?}"
    );
}

#[test]
fn a_failing_parser_script_is_a_parser_error() {
    let f = Fixture::new("pscriptrc");
    setup(&f, "true", "exit 2");
    let (rc, text) = start(&f);
    assert_ne!(rc, 0, "{text}");
    let r = record(&f);
    let step = &r["steps"][0];
    assert_eq!(step["parsers"][0]["outcome"], "parser-error", "{r}");
    assert_eq!(step["parsers"][0]["rc"], 2);
    assert_eq!(step["gates"][0]["reason"], "parser-error");
}

#[test]
fn after_a_failed_rc_the_parser_script_does_not_run_d42() {
    let f = Fixture::new("pscriptnotrun");
    setup(&f, "exit 3", "true");
    let (rc, text) = start(&f);
    assert_ne!(rc, 0, "{text}");
    let r = record(&f);
    let step = &r["steps"][0];
    assert_eq!(step["reason"], "rc", "{r}");
    assert_eq!(step["parsers"][0]["outcome"], "parser-not-run");
    assert!(step["parsers"][0].get("text").is_none());
    assert_eq!(step["gates"][0]["reason"], "parser-not-run");
    assert!(step["artifacts"].as_array().is_some_and(Vec::is_empty));
}

/// D147: a step keeps its result and gets a warning; a parser script's gates need all of its stdout.
#[cfg(target_os = "linux")]
#[test]
fn a_stream_left_open_warns_for_a_step_and_fails_a_parser_script_d147() {
    let f = Fixture::new("pscript-held");
    let holds = |tag: &str| common::holds_the_streams(&f, tag);
    setup(&f, &holds("step"), &holds("parser"));
    let (rc, text) = start(&f);
    assert_eq!(rc, 1, "{text}");
    let r = record(&f);
    let step = &r["steps"][0];
    assert_eq!(step["rc"], 0, "{r}");
    let warned = |w: &serde_json::Value| w["code"] == "stream-left-open";
    let warnings = step["warnings"].as_array().cloned().unwrap_or_default();
    let warning = warnings
        .iter()
        .find(|w| warned(w))
        .cloned()
        .unwrap_or_default();
    let detail = warning["detail"].as_str().unwrap_or_default();
    assert!(
        detail.starts_with("stdout and stderr still open 5 s after"),
        "{r}"
    );
    let p = &step["parsers"][0];
    assert_eq!(
        (&p["outcome"], &p["rc"]),
        (&"parser-error".into(), &0.into()),
        "{r}"
    );
    let why = p["error"].as_str().unwrap_or_default();
    assert!(
        why.starts_with("stream-left-open: terraform-plan: stdout and stderr"),
        "{why}"
    );
}
