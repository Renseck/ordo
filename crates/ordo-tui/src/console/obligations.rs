//! Tests of the obligations in 5 Status: every state of one, and the dismissal with a note.

use ordo_operator::human::Line;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

const OPENS: &str = r#"schema = 1
id = "arm"
kind = "pipeline"
title = "arm it"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  opens = "arm:x"
  closes = "never-opened"
  no_gates = "demo"
"#;

const AT: &str = "2026-01-01T00:00:00Z";

fn with_two(tag: &str) -> Option<Operated> {
    let mut o = Operated::with(tag, |f| {
        f.put("pipelines/arm.toml", OPENS);
        let open = |name: &str, run: &str| {
            let opened = f.store().open_obligation(name, run, "main", AT);
            opened.unwrap_or_else(|e| panic!("{e}"));
        };
        open("arm:x", "r-1");
        open("arm:x", "r-2");
        open("other", "r-3");
    })?;
    o.typed("5");
    Some(o)
}

#[test]
fn an_open_one_names_its_openers_and_a_note_dismisses_it() {
    let Some(mut o) = with_two("obligations") else {
        return;
    };
    let seen = o.see();
    for text in [
        "open 2 · warnings of runs 0 · dismissed 0",
        "◆ open",
        "opened by     run r-2 step main at 2026-01-01 00:00:00 UTC",
        "before that   run r-1 step main at 2026-01-01 00:00:00 UTC",
        "◆ 2 obligations",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    // Without a note nothing is dismissed.
    o.typed("d");
    let seen = o.until("dismissal note (empty: dismiss nothing)");
    assert!(seen.contains("obligation arm:x: opened by run r-2"));
    o.key(KeyCode::Enter);
    o.until("dismiss arm:x: exit 5");
    o.key(KeyCode::Esc);
    assert!(o.see().contains("open 2"));

    // The palette selects it and dismisses nothing.
    o.typed("2:dismiss other");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("Obligation: open other"));
    o.typed("d");
    o.until("dismissal note");
    o.typed("done by hand");
    o.key(KeyCode::Enter);
    o.until("dismiss other: exit 0");
    o.key(KeyCode::Esc);
    let seen = o.see();
    assert!(
        seen.contains("open 1 · warnings of runs 0 · dismissed 1"),
        "{seen}"
    );
    assert!(seen.contains("– dismissed") && seen.contains("done by hand"));
    o.key(KeyCode::End);
    o.typed("d");
    assert!(o.see().contains("only an open obligation can be dismissed"));
    o.typed(":dismiss other");
    o.key(KeyCode::Enter);
    o.until("other is not in 5 Status (exit 12)");
}

#[test]
fn a_run_that_warned_is_listed_and_g_goes_to_it() {
    let Some(mut o) = with_two("obligation-warnings") else {
        return;
    };
    let flow =
        o.s.start("arm", &[])
            .unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(flow, true);
    o.until("approve: type");
    o.approve();
    o.until("start arm (r-");
    o.key(KeyCode::Esc);
    let run = o.s.flows()[0].run.clone().unwrap_or_default();
    let seen = o.until("warnings of runs 2");
    assert!(seen.contains("obligation-reopened") && seen.contains("obligation-not-open"));
    assert!(seen.contains(&format!("run {run} step main")), "{seen}");
    o.typed("g");
    let seen = o.see();
    assert!(seen.contains("[3 Runs]") && seen.contains(&run), "{seen}");
}

#[test]
fn what_cannot_be_read_is_never_none_open() {
    let Some(mut o) = with_two("obligations-broken") else {
        return;
    };
    let dir = o.f.store().dir().join("obligations");
    std::fs::write(dir.join("bad.json"), "{").unwrap_or_else(|e| panic!("{e}"));
    let line = "{\"name\":\"old\",\"by\":\"me\",\"at\":\"then\",\"note\":\"fine\"}\nbroken\n";
    std::fs::write(dir.join("dismissed.jsonl"), line).unwrap_or_else(|e| panic!("{e}"));
    let seen = o.see();
    assert!(seen.contains("open CANNOT BE READ"), "{seen}");
    assert!(
        seen.contains("▲ unreadable") && seen.contains("line 2"),
        "{seen}"
    );
    assert!(seen.contains("dismissed 1") && seen.contains("fine"));
}

#[test]
fn a_close_answers_an_open_dismissal_with_nothing_d135() {
    let Some(mut o) = with_two("obligation-close") else {
        return;
    };
    assert!(o.see().contains("> ◆ open"));
    o.typed("d");
    o.until("dismissal note");
    let asked = o.s.questions();
    assert!(o.s.close().is_ok());
    assert!(o.s.answer(&asked[0], Line::Text("late".into())).is_err());
    let open = o.f.store().open_obligations();
    assert_eq!(open.unwrap_or_default().len(), 2);
}
