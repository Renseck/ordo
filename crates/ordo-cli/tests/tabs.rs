//! The tabs 4 to 9 and the project switch on a real terminal (spec 17): what each of them does is
//! read from what is on disk afterwards, never from the screen.

mod common;

use common::console::{
    answer, approve, asks, close, console, enter_in, go, press, quit, selected, start, viewing,
};
use common::{Fixture, Pty, code, err, out, record, submit};
use serde_json::Value;

const ARM: &str = r#"schema = 1
id = "arm"
kind = "pipeline"
title = "opens one"
[inputs.count]
type = "int"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "echo counted"
  opens = "arm:x"
  no_gates = "demo"
"#;

/// Types `text` in the line that a tab asks for, and gives it once all of it is there.
fn line(pty: &mut Pty, asked: &str, text: &str) {
    pty.shows(&[asked]);
    pty.type_bytes(text.as_bytes());
    let from = text.char_indices().rev().nth(7).map_or(0, |(at, _)| at);
    let done = |screen: &str| {
        let mut rows = screen.lines().filter(|l| l.contains(asked));
        rows.any(|l| l.trim_end().ends_with(&text[from..])) || {
            let all: String = screen.lines().map(str::trim).collect();
            all.contains(&text[from..])
        }
    };
    let so_far = |screen: &str| screen.rfind(asked).map(|at| screen[at..].to_owned());
    common::console::types(pty, &format!("{text:?} typed"), so_far, done);
    pty.type_bytes(b"\r");
}

fn block(title: &str, script: &str) -> String {
    serde_json::json!({ "schema": 1, "kind": "block", "title": title, "executor": "sh",
        "script": script, "no_gates": "demo" })
    .to_string()
}

fn status(f: &Fixture) -> Value {
    let o = f.run(&["status", "--json"], "");
    serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}: {}", err(&o)))
}

#[test]
fn a_pipeline_started_from_its_tab_passes_the_gates_and_its_obligation_and_record_are_cleared() {
    let f = Fixture::new("tabs-start");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.edit_project(
        "[policy.definitions]\n",
        "[retention]\nkeep_days = 0\nkeep_failed_days = 0\nkeep_min_runs = 0\n\
         [policy.definitions]\n",
    );
    f.put(".ordo/pipelines/arm.toml", ARM);
    let mut pty = console(&f);
    enter_in(&mut pty, "4 Pipelines", "arm");
    // The form, then the hash of the whole document: the gates of a take.
    answer(&mut pty, "input count (", "many");
    pty.shows(&["count:"]);
    answer(&mut pty, "input count (", "3");
    asks(&pty, common::console::APPROVE);
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    assert_eq!(runs.map_or(0, Iterator::count), 0, "no run exists yet");
    approve(&mut pty);
    pty.shows(&["ended, exit 0"]);
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["inputs"]["count"]),
        (&"succeeded".into(), &"3".into()),
        "{r}"
    );
    assert_eq!(r["approvals"][0]["what"], "run", "{r}");
    let run = r["run"].as_str().unwrap_or_default().to_owned();

    // 5: a note dismisses the obligation.
    let open = status(&f)["obligations"].clone();
    assert!(open.to_string().contains("arm:x"), "{open}");
    go(&mut pty, "5 Status");
    pty.shows_that("the open one selected", |t| selected(t, "arm:x"));
    press(&mut pty, b"d", "dismissal note", |t| selected(t, "arm:x"));
    answer(&mut pty, "dismissal note", "done by hand");
    pty.shows(&["dismiss arm:x: exit 0"]);
    let open = status(&f)["obligations"].clone();
    assert!(!open.to_string().contains("arm:x"), "{open}");

    // 7: prune deletes the run on y, and Enter alone deletes nothing.
    let dir = f.project_state().join("runs").join(&run);
    for (text, there) in [("", true), ("y", false)] {
        close(&mut pty);
        go(&mut pty, "7 Health");
        let there_still = |t: &str| t.contains("[7 Health]") && !viewing(t);
        press(&mut pty, b"p", "delete these 1 runs?", there_still);
        answer(&mut pty, "delete these 1 runs? [y/N]", text);
        pty.shows(&["prune: exit 0"]);
        assert_eq!(dir.exists(), there, "after {text:?}");
    }
    quit(&mut pty);
}

#[test]
fn a_view_default_is_saved_after_a_yes_and_the_next_console_has_it() {
    let f = Fixture::new("tabs-settings");
    let file = f.root.join("config").join("ordo").join("console.toml");
    f.put("block.json", &block("one", "true"));
    let mut pty = console(&f);
    // 8: what validate says.
    go(&mut pty, "8 Tools");
    pty.type_bytes(b"v");
    line(&mut pty, "file to validate", "block.json");
    pty.shows(&["✓ valid", "block.json"]);
    go(&mut pty, "9 Settings");
    pty.type_bytes(b"/glyphs\r");
    pty.shows_that("glyphs selected", |t| selected(t, "glyphs"));
    pty.type_bytes(b"\r");
    pty.shows(&["NOT SAVED"]);
    pty.type_bytes(b"S");
    answer(&mut pty, "write ", "y");
    pty.shows(&["exit 0"]);
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        text,
        "schema = 1\nqueue_sound = \"off\"\nglyphs = \"ascii\"\n"
    );
    quit(&mut pty);
    let mut pty = console(&f);
    pty.shows_that("ASCII only", |t| t.contains("----") && t.is_ascii());
    quit(&mut pty);

    // One that is not valid refuses the console, as an invalid user config does.
    std::fs::write(&file, "schema = 1\nnope = 1\n").unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty_of(&["console"], 140, 40, &[]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    assert!(pty.text().contains("console.toml"));
}

/// A second project of the same state dir, at `<root>/second`.
fn second(f: &Fixture) -> std::path::PathBuf {
    let text = std::fs::read_to_string(f.repo().join(".ordo").join("project.toml"));
    let text = text.unwrap_or_else(|e| panic!("{e}"));
    let text = text.replacen("id = \"example\"", "id = \"second\"", 1);
    let root = f.root.join("second");
    std::fs::create_dir_all(root.join(".ordo")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join(".ordo").join("project.toml"), text).unwrap_or_else(|e| panic!("{e}"));
    root
}

#[test]
fn the_project_switch_is_refused_while_a_run_lives_and_gives_the_old_lock_back() {
    let f = Fixture::new("tabs-switch");
    let root = second(&f);
    let dir = root.to_string_lossy().into_owned();
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    submit(
        &f,
        &block(
            "loops",
            &format!("PATH=/usr/bin:/bin:$PATH; while [ ! -e '{stop}' ]; do sleep 0.2; done"),
        ),
    );
    let o = f.run(
        &["--project", &dir, "submit", "block", "-"],
        &block("theirs", "echo in-second"),
    );
    assert_eq!(code(&o), 0, "{}", err(&o));

    let mut pty = console(&f);
    common::console::take(&mut pty, "loops");
    pty.shows(&["► 1 running"]);
    let switch = |pty: &mut Pty| {
        go(pty, "9 Settings");
        pty.type_bytes(b"\r");
        line(pty, "directory of the project", &dir);
    };
    close(&mut pty);
    switch(&mut pty);
    pty.shows(&["the console stays open", "has not ended"]);
    std::fs::write(f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
    pty.shows(&["): exit 0"]);
    close(&mut pty);
    switch(&mut pty);
    pty.shows(&["start: done", "second"]);
    start(&mut pty);
    // The first project is free for another client now, and this one has the second.
    let mut first = console(&f);
    quit(&mut first);
    let mut other = f.pty_of(&["--project", &dir, "console"], 140, 40, &[]);
    assert_eq!(other.wait(), 13, "{}", other.text());
    common::console::take(&mut pty, "theirs");
    pty.shows(&["ended, exit 0"]);
    quit(&mut pty);
    let runs = |id: &str| {
        let dir = f.root.join("state").join("projects").join(id).join("runs");
        std::fs::read_dir(dir).map_or(0, Iterator::count)
    };
    assert_eq!((runs("example"), runs("second")), (1, 1));
}
