//! Tests of 8 Tools: validate with its kinds, the schemas, the exit codes and the help.

use ordo_operator::Exit;
use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

const BLOCK: &str = "{ \"schema\": 1, \"kind\": \"block\", \"title\": \"t\", \"executor\": \"sh\", \
    \"script\": \"true\", \"no_gates\": \"demo\" }";

fn on_tools(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
    let mut o = Operated::with(tag, before)?;
    o.typed("8");
    o.see();
    Some(o)
}

#[test]
fn a_file_is_validated_by_its_path_and_from_the_list() {
    let Some(mut o) = on_tools("tools-file", |f| {
        f.put("block.json", BLOCK);
        f.put("bad.toml", "schema = 1\nid = 3\n");
    }) else {
        return;
    };
    o.typed("v.ordo/block.json");
    o.key(KeyCode::Enter);
    let seen = o.until("✓ valid");
    assert!(seen.contains("read as       block") && seen.contains("exit code     0"));
    o.typed("v.ordo/bad.toml");
    o.key(KeyCode::Enter);
    let seen = o.until("NOT VALID");
    assert!(seen.contains("read as       project") && seen.contains("exit code     10"));
    assert!(seen.contains("project config: "), "{seen}");
    o.typed("vno/such.json");
    o.key(KeyCode::Enter);
    let seen = o.until("no/such.json: ");
    assert!(
        seen.contains("exit code     12") && seen.contains("not read"),
        "{seen}"
    );
    o.typed("v.ordo");
    o.key(KeyCode::Enter);
    o.until(".ordo: it is not a file");

    // One of the definitions, picked.
    o.key(KeyCode::Down);
    let seen = o.see();
    assert!(seen.contains("as it is in the working tree"), "{seen}");
    o.key(KeyCode::Enter);
    o.until("valid project config");
}

#[test]
fn a_typed_text_is_validated_with_the_kind_that_is_set() {
    let Some(mut o) = on_tools("tools-typed", |_| {}) else {
        return;
    };
    o.typed("p");
    let seen = o.see();
    assert!(
        seen.contains("text to validate") && seen.contains("F2 validate it"),
        "{seen}"
    );
    // Letters that are keys elsewhere are text here, a pasted line end too.
    o.typed("q:8");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("4 characters"));
    for _ in 0..4 {
        o.key(KeyCode::Backspace);
    }
    o.pasted(BLOCK);
    o.key(KeyCode::F(2));
    let seen = o.until("✓ valid");
    assert!(seen.contains("typed text") && seen.contains("found from the text"));
    // The same once more, as another kind.
    o.typed("k");
    o.until_all(&["kind          block", "✓ valid"]);
    o.typed("k");
    let seen = o.until_all(&["kind          start", "NOT VALID"]);
    assert!(seen.contains("start request: "), "{seen}");

    o.typed("px");
    o.key(KeyCode::Esc);
    let seen = o.see();
    assert!(
        seen.contains("[8 Tools]") && seen.contains("NOT VALID"),
        "dropped: {seen}"
    );
}

#[test]
fn the_typed_command_does_the_same() {
    let Some(mut o) = on_tools("tools-command", |f| f.put("block.json", BLOCK)) else {
        return;
    };
    o.typed(":validate .ordo/block.json --kind start");
    o.key(KeyCode::Enter);
    let seen = o.until("NOT VALID");
    assert!(seen.contains("read as       start"), "{seen}");
    o.typed(":validate - --kind block");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("text to validate: 0 characters"));
    o.key(KeyCode::Esc);
    o.typed(":validate x --kind run");
    o.key(KeyCode::Enter);
    assert!(
        o.see()
            .contains("--kind run: block, start, pipeline or project")
    );
}

#[test]
fn every_schema_exit_code_and_command_is_there_in_full() {
    let Some(mut o) = on_tools("tools-lists", |_| {}) else {
        return;
    };
    for name in ordo_model::SCHEMA_NAMES {
        o.typed(&format!(":schema {name}"));
        o.key(KeyCode::Enter);
        let seen = o.see();
        let schema = ordo_model::schema_json(name).unwrap_or_default();
        for line in schema.lines().take(20) {
            assert!(seen.contains(line), "{line}:\n{seen}");
        }
        o.key(KeyCode::Esc);
    }
    o.typed(":schema nothing");
    o.key(KeyCode::Enter);
    assert!(
        o.see()
            .contains("no schema \"nothing\"; known: pipeline, project")
    );
    o.key(KeyCode::Esc);
    for (exit, meaning) in Exit::TABLE {
        o.typed("/exit codes");
        o.key(KeyCode::Enter);
        o.see();
        o.key(KeyCode::Home);
        let at = Exit::TABLE.iter().position(|(e, _)| e == exit);
        for _ in 0..at.unwrap_or_default() {
            o.key(KeyCode::Down);
        }
        let seen = o.see();
        let start: String = meaning.chars().take(60).collect();
        assert!(
            seen.contains(&format!("{}  {start}", exit.code())),
            "{seen}"
        );
        assert!(seen.contains(Exit::GAPS), "{seen}");
        o.key(KeyCode::Esc);
    }
    o.typed("/Check a file");
    o.key(KeyCode::Enter);
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("ordo validate") && seen.contains("Agent: safe"),
        "{seen}"
    );
    assert!(seen.contains("--kind"), "{seen}");
}

#[test]
fn what_a_claude_code_session_is_told_is_there() {
    let Some(mut o) = on_tools("tools-claude", |_| {}) else {
        return;
    };
    o.typed(":claude context");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("ordo is installed."), "{seen}");
    o.key(KeyCode::Esc);
    o.typed(":claude plugin");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("command line only (D168)"), "{}", o.see());
}
