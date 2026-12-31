//! Tests of 9 Settings: what is told of the project and the state dir, the view defaults and
//! their file.

use ordo_operator::testing::Fixture;
use ordo_operator::view::QueueSound;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

fn on_settings(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
    let mut o = Operated::with(tag, before)?;
    o.typed("9");
    o.see();
    Some(o)
}

fn file(o: &Operated) -> String {
    std::fs::read_to_string(o.f.root.join("console.toml")).unwrap_or_default()
}

/// Selects a view default.
fn on(o: &mut Operated, key: &str) {
    o.typed("/");
    o.typed(key);
    o.key(KeyCode::Enter);
    o.see();
}

#[test]
fn the_project_and_the_state_dir_are_told_with_their_sources() {
    let Some(mut o) = on_settings("settings-places", |f| {
        // Another project of this state dir, and one that cannot be read.
        let projects = f.root.join("state/projects");
        for (id, text) in [
            (
                "other",
                "{\"id\":\"other\",\"roots\":[{\"path\":\"/x/other\",\"first_seen\":\"\"}]}",
            ),
            ("torn", "{"),
            // This one, as it was submitted from Git Bash (D182).
            (
                "example",
                &format!(
                    "{{\"id\":\"example\",\"roots\":[{{\"path\":\"{}\",\"first_seen\":\"\"}}]}}",
                    f.slashes(&f.root.join("repo"))
                ),
            ),
        ] {
            let dir = projects.join(id);
            std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
            std::fs::write(dir.join("project.json"), text).unwrap_or_else(|e| panic!("{e}"));
        }
    }) else {
        return;
    };
    let seen = o.see();
    for text in [
        "> project         example ",
        "--project",
        "ORDO_STATE_DIR",
        "✓ this console",
        "/x/other",
        "no client runs",
        "▲ not known",
        "view defaults",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    // A client that starts now is seen at the next opening or refresh only (D106).
    let other = o.f.root.join("state/projects/other");
    let held = ordo_operator::testing::hold_console_lock(&other);
    let before = o.c.watching().places;
    o.typed("r");
    assert_ne!(o.c.watching().places, before);
    assert!(o.see().contains("► a client runs"));
    assert_eq!(o.c.watching().places, o.c.watching().places);
    drop(held);
}

#[test]
fn a_relative_directory_of_a_known_project_is_nowhere_to_go_d182() {
    let Some(mut o) = on_settings("settings-relative", |f| {
        let dir = f.root.join("state/projects/other");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let file = r#"{"id":"other","roots":[{"path":".","first_seen":""}]}"#;
        std::fs::write(dir.join("project.json"), file).unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    on(&mut o, "other");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains(r#""." is not absolute"#), "{seen}");
}

#[test]
fn a_changed_default_is_used_at_once_and_saved_only_after_the_diff_and_a_yes_d108() {
    let Some(mut o) = on_settings("settings-save", |_| {}) else {
        return;
    };
    let before = file(&o);
    on(&mut o, "glyphs");
    assert!(o.see().contains("from default"));
    o.key(KeyCode::Enter);
    o.see();
    let seen = o.see();
    assert!(
        seen.contains("from session") && seen.contains("NOT SAVED"),
        "{seen}"
    );
    assert!(
        seen.contains("----") && !seen.contains("────"),
        "ASCII at once: {seen}"
    );
    assert_eq!(file(&o), before);
    // u undoes it.
    o.typed("u");
    o.see();
    assert!(o.see().contains("────"));
    o.typed("S");
    assert!(o.see().contains("nothing was changed"));

    o.key(KeyCode::Enter);
    o.see();
    o.typed("S");
    let seen = o.until("console.toml? [y/N]");
    assert!(seen.contains("+ glyphs = \"ascii\""), "{seen}");
    assert!(seen.contains("  time = \"utc\""), "{seen}");
    o.key(KeyCode::Enter);
    // The end is told after the text; told later it would pass for the end of the next save.
    o.until_all(&["nothing was written", "save console.toml: exit 0"]);
    assert_eq!(file(&o), before);
    o.key(KeyCode::Esc);
    o.typed("S");
    o.until("[y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until_all(&["wrote ", "save console.toml: exit 0"]);
    assert_eq!(file(&o), format!("{before}glyphs = \"ascii\"\n"));
    o.key(KeyCode::Esc);
    o.see();
    let seen = o.see();
    assert!(
        seen.contains("from console.toml") && !seen.contains("NOT SAVED"),
        "{seen}"
    );
}

#[test]
fn a_file_that_changed_meanwhile_is_not_written_over() {
    let Some(mut o) = on_settings("settings-other", |_| {}) else {
        return;
    };
    on(&mut o, "log_tail");
    o.key(KeyCode::Enter);
    o.see();
    o.typed("0");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("console.toml: "), "0 is refused");
    o.key(KeyCode::Enter);
    o.typed("12");
    o.key(KeyCode::Enter);
    o.see();
    assert!(o.see().contains("from session"));
    o.typed("S");
    o.until("[y/N]");
    let theirs = "schema = 1\ntime = \"utc\"\n";
    std::fs::write(o.f.root.join("console.toml"), theirs).unwrap_or_else(|e| panic!("{e}"));
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("save console.toml: exit 13");
    let seen = o.see();
    assert!(seen.contains("nothing was written"), "{seen}");
    assert_eq!(file(&o), theirs);
}

#[test]
fn every_default_is_listed_and_changes_what_it_names() {
    let Some(mut o) = on_settings("settings-each", |f| {
        let text = "schema = 1\ncolour = \"never\"\ntime = \"utc\"\nlog_stream = \"err\"\n\
            log_tail = 7\nruns_state = \"failed\"\nruns_limit = 3\nagent_view = true\n\
            log_mode = \"raw\"\nlog_follow = false\n";
        std::fs::write(f.root.join("console.toml"), text).unwrap_or_else(|e| panic!("{e}"));
        f.queue(1, "echo one");
    }) else {
        return;
    };
    o.typed("D");
    let seen = o.see();
    for key in &ordo_operator::view::KEYS {
        assert!(
            seen.contains(&format!("{} = {}", key.name, key.default)),
            "{seen}"
        );
    }
    o.key(KeyCode::Esc);
    o.take("s-20260101T000001Z-00aa");
    o.until("approve: type");
    o.approve();
    o.until("): exit 0");
    o.typed("3");
    let seen = o.see();
    assert!(
        seen.contains("state failed") && seen.contains("limit 3"),
        "{seen}"
    );
    assert!(seen.contains("err · raw · last 7 · still"), "{seen}");
    // The filter as the human sets it here stays when another default changes.
    o.typed("s");
    o.typed("all");
    o.key(KeyCode::Enter);
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("AGENT VIEW") && seen.contains(" UTC"),
        "{seen}"
    );
    o.key(KeyCode::Esc);
    o.typed("9");
    o.see();
    on(&mut o, "log_stream");
    o.key(KeyCode::Enter);
    o.see();
    o.typed("3");
    let seen = o.see();
    assert!(
        seen.contains("state all") && seen.contains("merged · raw"),
        "{seen}"
    );
}

#[test]
fn the_queue_sound_is_played_once_when_it_is_chosen_and_not_when_it_is_off_d197() {
    let Some(mut o) = on_settings("settings-sound", |_| {}) else {
        return;
    };
    assert_eq!(o.c.sound(), QueueSound::Every);
    assert!(!o.c.plays(), "a start is no change");
    on(&mut o, "queue_sound");
    for (now, plays) in [
        (QueueSound::First, true),
        (QueueSound::Off, false),
        (QueueSound::Every, true),
    ] {
        o.key(KeyCode::Enter);
        o.see();
        assert_eq!((o.c.sound(), o.c.plays()), (now, plays));
        o.see();
        assert!(!o.c.plays(), "once");
    }
}
