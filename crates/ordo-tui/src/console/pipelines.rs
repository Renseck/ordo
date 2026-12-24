//! Tests of 4 Pipelines: what it tells of a definition, and that a start from it is a start as
//! any other.

use ordo_operator::supervisor::FlowKind;
use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

const DEPLOY: &str = r#"schema = 1
id = "deploy"
kind = "pipeline"
title = "deploy {{ inputs.name }}"
locks = ["host:one"]
[inputs.name]
type = "string"
pattern = "[a-z]+"
[inputs.what]
type = "choice"
multi = true
choices = { glob = ".ordo/things/*.txt" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "echo hello $ORDO_INPUT_NAME"
  timeout = "5m"
  opens = "clean-up"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "offer"
executor = "sh"
script = "true"
no_gates = "cleanup"
"#;

const LISTED: &str = r#"schema = 1
id = "listed"
kind = "pipeline"
title = "a list from a command"
release = "none"
[inputs.which]
type = "choice"
choices = { command = { executor = "sh", script = "echo a", timeout = "5s" } }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
"#;

fn on_pipelines(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
    let mut o = Operated::with(tag, |f| {
        f.put("pipelines/deploy.toml", DEPLOY);
        f.put("pipelines/listed.toml", LISTED);
        f.put("things/a.txt", "");
        f.put("things/b.txt", "");
        before(f);
    })?;
    o.typed("4");
    Some(o)
}

#[test]
fn every_field_of_a_pipeline_is_there_and_one_that_needs_a_ref_is_not_hidden() {
    let Some(mut o) = on_pipelines("fields", |_| {}) else {
        return;
    };
    let seen = o.see();
    for text in [
        "[4 Pipelines]",
        "Pipelines: 2",
        "deploy {{ inputs.name }}",
        ".ordo/pipelines/deploy.toml",
        "required   (the project's default)",
        "host:one",
        "name: string, pattern [a-z]+",
        "what: choice, several values [a.txt, b.txt]",
        "-- stage only --",
        "run on sh, no gates: demo, timeout 5m, opens clean-up",
        "-- finally --",
        "offered after a failure",
        "(needs definitions ref) a list from a command",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.typed("J");
    let seen = o.see();
    assert!(seen.contains("ordo pipelines --json"), "{seen}");
    assert!(seen.contains("\"needs_definitions_ref\":true"), "{seen}");
    o.key(KeyCode::Esc);

    o.key(KeyCode::Down);
    let seen = o.see();
    assert!(seen.contains("none   (the pipeline's own)"), "{seen}");
    assert!(seen.contains("needs definitions ref: a choices command runs only from"));
    o.key(KeyCode::Enter);
    o.until("start listed");
    o.until("exit 11");
}

#[test]
fn a_start_goes_through_the_form_and_the_hash_of_its_document() {
    let Some(mut o) = on_pipelines("start", |_| {}) else {
        return;
    };
    // The definitions are not read yet when the command is typed.
    o.typed("2:start deploy");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("> deploy"));
    assert!(o.s.flows().is_empty(), "the palette starts nothing");
    o.key(KeyCode::Enter);
    let flows = o.s.flows();
    assert_eq!(flows[0].kind, FlowKind::Start("deploy".into()));
    o.until("name");
    o.typed("world");
    o.key(KeyCode::Enter);
    o.until("what");
    o.typed("1");
    o.key(KeyCode::Enter);
    let seen = o.until("approve: type");
    assert!(seen.contains("deploy world"), "{seen}");
    // Anything but the hash runs nothing.
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("that is not the document's hash");
    let run = o.s.flows()[0].run.clone().unwrap_or_default();
    assert!(!o.f.store().run_dir(&run).exists());
    o.approve();
    o.until("start deploy (r-");
    assert!(o.f.events(&run).iter().any(|e| e == "step-started"));
}

#[test]
fn what_is_typed_and_not_there_is_told_and_so_are_values_for_the_form() {
    let Some(mut o) = on_pipelines("typed", |_| {}) else {
        return;
    };
    o.typed("2:start nope");
    o.key(KeyCode::Enter);
    o.until("nope is not in 4 Pipelines (exit 12)");
    o.typed(":start deploy --input name=x");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("type the values of --input in its form"));
}

#[test]
fn definitions_that_cannot_be_read_are_an_error_and_never_no_pipelines() {
    let Some(mut o) = on_pipelines("broken", |_| {}) else {
        return;
    };
    assert!(o.see().contains("Pipelines: 2"));
    o.f.edit("schema = 1", "schema = 9");
    let seen = o.see();
    assert!(seen.contains("Pipelines: CANNOT BE READ"), "{seen}");
    assert!(seen.contains("exit 10") && !seen.contains("> deploy"));
    // The session's copy is another matter: only a take or a start reads that again.
    assert!(!seen.contains("CANNOT BE READ AGAIN"));
}
