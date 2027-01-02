//! Tests of 2 Queue: every state of an entry, the submission as written, and the take.

use ordo_operator::human::Line;
use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

const PIPELINE: &str = r#"schema = 1
id = "form"
kind = "pipeline"
title = "a form"
[inputs.name]
type = "string"
pattern = "[a-z]+"
[inputs.other]
type = "string"
pattern = "[a-z]+"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
"#;

fn enqueue(f: &Fixture, id: &str, bytes: &[u8]) {
    let queued = f.store().enqueue(id, bytes);
    queued.unwrap_or_else(|e| panic!("{e}"));
}

fn on_queue(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
    let mut o = Operated::with(tag, before)?;
    o.typed("2");
    Some(o)
}

#[test]
fn every_state_of_an_entry_has_its_mark_and_enter_says_what_it_can_do() {
    let Some(mut o) = on_queue("states", |f| {
        let (gone, left) = (f.queue(1, "true"), f.queue(2, "true"));
        assert!(f.store().withdraw(&gone).is_ok());
        assert!(f.store().take(&left).is_ok());
        f.queue(3, "true");
    }) else {
        return;
    };
    let seen = o.see();
    for text in [
        "queued 1",
        "taken 1",
        "withdrawn 1 (shown)",
        "○ queued",
        "! taken, no run",
        "– withdrawn",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.key(KeyCode::Home);
    o.key(KeyCode::Enter);
    assert!(o.see().contains("was withdrawn by the agent"));
    o.key(KeyCode::Down);
    o.key(KeyCode::Enter);
    assert!(o.see().contains("died before creating its run"));
    assert!(o.s.flows().is_empty(), "neither is taken");
    o.typed("w");
    let seen = o.see();
    assert!(
        seen.contains("(hidden)") && !seen.contains("– withdrawn"),
        "{seen}"
    );

    // A command of the palette selects its entry; an unknown one is told.
    o.typed(":approve s-20260101T000003Z-00aa");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("Submission s-20260101T000003Z-00aa"));
    o.typed(":approve s-none");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("s-none is not in 2 Queue (exit 12)"));

    o.key(KeyCode::Enter);
    o.until("approve: type");
    o.key(KeyCode::Tab);
    o.typed("2");
    let seen = o.see();
    assert!(seen.contains("! taken, in this console"), "{seen}");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("approve: type"), "Enter shows its view");
    assert_eq!(o.s.flows().len(), 1);
}

#[test]
fn an_entry_that_goes_meanwhile_is_told_with_exit_12() {
    let Some(mut o) = on_queue("meanwhile", |f| _ = f.queue(1, "true")) else {
        return;
    };
    assert!(o.see().contains("○ queued"));
    let sub = "s-20260101T000001Z-00aa";
    assert!(o.f.store().withdraw(sub).is_ok());
    // The list on the screen is still the one from before.
    o.key(KeyCode::Enter);
    let seen = o.until("exit 12");
    assert!(seen.contains(&format!("approve {sub}")), "{seen}");
}

#[test]
fn a_submission_is_shown_as_written_with_what_a_take_would_refuse() {
    let Some(mut o) = on_queue("written", |f| {
        f.put("pipelines/form.toml", PIPELINE);
        enqueue(f, "s-1", b"{\"title\": \"\xff\x1b[2J\"}");
        let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "b\u{202e}x",
            "executor": "nope", "script": "echo one\necho two", "no_gates": "a reason",
            "context": "why it is here", "submitted_by": "somebody", "timeout": "5m" });
        enqueue(f, "s-2", block.to_string().as_bytes());
        let start = serde_json::json!({ "schema": 1, "kind": "start", "pipeline": "form",
            "inputs": { "name": "given" }, "context": "from a request" });
        enqueue(f, "s-3", start.to_string().as_bytes());
    }) else {
        return;
    };
    o.key(KeyCode::Home);
    let seen = o.see();
    assert!(seen.contains("a take ends it now: exit 10: the submission is not valid UTF-8"));
    assert!(seen.contains("\\xff\\x1b[2J"), "{seen}");
    o.typed("J");
    let seen = o.see();
    assert!(seen.contains("s-1 as written, 18 bytes"), "{seen}");
    assert!(seen.contains("{\"title\": \"\\xff\\x1b[2J\"}"), "{seen}");
    o.key(KeyCode::Esc);

    o.key(KeyCode::Down);
    let seen = o.see();
    for text in [
        "b\\u{202e}x",
        "why it is here",
        "somebody   (a label, not verified)",
        "nope",
        "5m   rc expected 0",
        "a reason",
        "a take ends it now: exit 10",
        // The executor is not one of the project: numbers, as for any script (D207).
        "\"1  echo one",
        "\"2  echo two",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }

    o.key(KeyCode::Down);
    let seen = o.see();
    for text in [
        "from a request",
        "given   (fixed by the request)",
        "asked in the input form (string)",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
}

/// The parity rule: the Agent view has what `ordo show` gives, from the same code (D187).
#[test]
fn a_shows_an_entry_as_the_agent_sees_it() {
    let Some(mut o) = on_queue("agent", |f| {
        let rule = "[[policy.redact]]\nname = \"tok\"\npattern = 'hush-[0-9]+'\n[policy.release]";
        f.edit("[policy.release]", rule);
        f.put("pipelines/form.toml", PIPELINE);
        let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "b\u{9b}x hush-1",
            "executor": "sh", "script": "echo one\necho hush-2", "no_gates": "a reason" });
        enqueue(f, "s-20260101T000001Z-00aa", block.to_string().as_bytes());
        let start = serde_json::json!({ "schema": 1, "kind": "start", "pipeline": "form",
            "inputs": { "name": "given" } });
        enqueue(f, "s-20260101T000002Z-00aa", start.to_string().as_bytes());
        enqueue(f, "s-20260101T000003Z-00aa", b"{\"title\": \"half-told\"}");
    }) else {
        return;
    };
    o.key(KeyCode::Home);
    for (n, part) in [
        (1, "| echo one"),
        (2, "title: a form"),
        (3, "error: damaged: "),
    ] {
        let id = format!("s-20260101T00000{n}Z-00aa");
        o.typed("A");
        let seen = o.see_in(140, 60);
        assert!(
            seen.contains(&format!("{id} as the agent sees it")),
            "{seen}"
        );
        assert!(seen.contains(part), "{part}:\n{seen}");
        assert!(
            !seen.contains("hush-") && !seen.contains("half-told"),
            "{seen}"
        );
        let project = o.s.session().project();
        let found = ordo_operator::queued::find(&project, &o.f.store(), &id);
        let Ok(ordo_operator::queued::Found::Unstarted(entry)) = found else {
            panic!("{id} has a run");
        };
        let json = serde_json::to_string_pretty(&entry.json()).unwrap_or_default();
        let json = ordo_exec::visible::json(&json);
        for line in entry.text().lines().chain(json.lines()) {
            assert!(seen.contains(line), "{line:?}:\n{seen}");
        }
        o.key(KeyCode::Esc);
        o.key(KeyCode::Down);
    }
}

#[test]
fn the_filter_narrows_the_list_and_esc_drops_it() {
    let Some(mut o) = on_queue("filter", |f| {
        f.queue(1, "true");
        f.queue(2, "true");
    }) else {
        return;
    };
    o.typed("/block 2");
    let seen = o.see();
    assert!(seen.contains("filter > block 2"), "{seen}");
    assert!(!seen.contains("s-20260101T000001Z-00aa"), "{seen}");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("filter: block 2"));
    o.key(KeyCode::Esc);
    assert!(o.see().contains("s-20260101T000001Z-00aa"));
}

#[test]
fn a_queue_that_cannot_be_read_is_never_an_empty_one() {
    let Some(mut o) = on_queue("unreadable", |_| {}) else {
        return;
    };
    assert!(o.see().contains("nothing is queued"));
    let dir = o.f.store().dir().join("queue");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::write(&dir, "").unwrap_or_else(|e| panic!("{e}"));
    let seen = o.see();
    assert!(seen.contains("Queue: CANNOT BE READ"), "{seen}");
    assert!(!seen.contains("nothing is queued"));
}

#[test]
fn the_queue_and_the_approval_view_at_their_design_size() {
    let Some(mut o) = on_queue("views", |f| {
        f.queue(1, "echo one\necho two");
        f.queue(2, "true");
    }) else {
        return;
    };
    o.key(KeyCode::Home);
    // The header names the project's directory, which differs per run.
    let seen = o.see();
    let below: Vec<_> = seen.lines().skip(1).collect();
    insta::assert_snapshot!("queue_140x40", below.join("\n"));
    o.key(KeyCode::Enter);
    let seen = o.until("approve: type");
    let mut asked = o.s.questions().into_iter();
    let asked = asked.next().unwrap_or_else(|| panic!("no question"));
    let run = asked.question.subject.run.clone().unwrap_or_default();
    let sha = asked.question.subject.sha256.clone().unwrap_or_default();
    let root = o.f.slashes(&o.f.root);
    let seen = seen
        .replace(&run, "r-RUN")
        .replace(&sha, "SHA256")
        .replace(&root, "ROOT");
    for part in ["echo two", "document sha256: SHA256", "approve: type"] {
        assert!(seen.contains(part), "{part}:\n{seen}");
    }
    assert!(o.s.answer(&asked, Line::Text("n".into())).is_ok());
    o.until("exit 5");
}
