//! Tests of 7 Health: doctor and status as they are, what is left and tried again, integrity and
//! pruning.

use ordo_model::facts::field_names;
use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::read::{Snapshot, Watching};
use crate::testing::Operated;

const SECRET: &str = "schema = 1\nid = \"secret\"\nkind = \"pipeline\"\ntitle = \"a secret file\"\n\
    [[stages]]\nid = \"only\"\n[[stages.steps]]\nid = \"make\"\ntype = \"run\"\nexecutor = \"sh\"\n\
    script = 'echo x > \"$ORDO_ARTIFACT_KEY\"'\nno_gates = \"demo\"\n\
    produces = [{ name = \"key\", path = \"key.bin\", sensitive = true }]\n";

fn project(f: &Fixture) {
    f.edit(
        "[resources]\n",
        "[retention]\nkeep_days = 0\nkeep_failed_days = 0\nkeep_min_runs = 0\n[resources]\n",
    );
    f.put("pipelines/secret.toml", SECRET);
}

/// Runs the pipeline to its end, and has its sensitive file as one that could not be deleted.
fn with_leftover(o: &mut Operated) -> (String, std::path::PathBuf) {
    let flow = o.s.start("secret", &[]);
    let flow = flow.unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(flow, true);
    o.until("approve: type");
    o.approve();
    o.until_all(&["start secret (", "): exit 0"]);
    let of = o.s.flows().into_iter().find(|f| f.id == flow);
    let run = of.and_then(|f| f.run).unwrap_or_else(|| panic!("no run"));
    o.key(KeyCode::Esc);
    let file = o.f.root.join("art").join(&run).join("key.bin");
    assert!(!file.exists(), "the run deletes it");
    std::fs::write(&file, "x").unwrap_or_else(|e| panic!("{e}"));
    let failed = serde_json::json!({ "t": "2026-01-01T00:00:00Z", "mono_ms": 1,
        "ev": "artifact-deleted", "n": 1, "name": "key", "deleted": false,
        "detail": "PermissionDenied" });
    let journal = o.f.store().run_dir(&run).join("events.jsonl");
    let mut text = std::fs::read_to_string(&journal).unwrap_or_else(|e| panic!("{e}"));
    text.push_str(&format!("{failed}\n"));
    std::fs::write(journal, text).unwrap_or_else(|e| panic!("{e}"));
    (run, file)
}

#[test]
fn doctor_and_status_show_every_field_and_their_json() {
    let Some(mut o) = Operated::new("health-fields") else {
        return;
    };
    let watching = Watching {
        health: Some(std::sync::Arc::default()),
        definitions: true,
        ..Watching::default()
    };
    let seen = Snapshot::read(&o.s, &watching, &Snapshot::default());
    let mut tab = crate::health::HealthTab::default();
    tab.update(&o.s, &seen, "ordo 1.2.3\n");
    let ids = tab.ids();
    let doctor = seen.diagnosis.as_ref().and_then(|d| d.read.as_ref().ok());
    let doctor = serde_json::to_value(doctor).unwrap_or_default();
    // Those doctor has here: the state dir of a test is not one that the environment names.
    for name in doctor.as_object().into_iter().flatten().map(|(k, _)| k) {
        assert!(ids.contains(&format!("doctor {name}")), "{name}: {ids:?}");
    }
    for name in field_names("status").iter().filter(|n| !n.contains('.')) {
        // The two errors have a line only while there is one.
        let there = ids.contains(&format!("status {name}"));
        assert!(there || name.ends_with("_error"), "{name}: {ids:?}");
    }
    o.typed("7");
    let seen = o.see();
    for text in ["1.2.3", "write probe", "outer job", "✓ fine"] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.typed(":doctor");
    o.key(KeyCode::Enter);
    let seen = o.see();
    // The two rules of the state dir at the least: the fixture has no settings file.
    assert!(seen.contains("rules missing"), "{seen}");
    o.typed("J");
    let seen = o.see();
    assert!(seen.contains("ordo doctor --json") && seen.contains("\"agent_context\":false"));
    o.key(KeyCode::Esc);
    o.typed("/start report");
    o.key(KeyCode::Enter);
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("-- crash recovery --"), "{seen}");
}

#[test]
fn a_folder_that_the_state_dir_refuses_now_is_told_as_doctor_does_d182() {
    let Some(mut o) = Operated::new("health-root") else {
        return;
    };
    // The entry of this folder is taken out while the console runs.
    let other = o.f.slashes(&o.f.root.join("other"));
    let file =
        serde_json::json!({ "id": "example", "roots": [{ "path": other, "first_seen": "" }] });
    let at = o.f.store().dir().join("project.json");
    std::fs::write(&at, file.to_string()).unwrap_or_else(|e| panic!("{e}"));
    o.typed("7");
    o.see();
    o.typed("/root_error");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("REFUSED") && seen.contains("already used by"),
        "{seen}"
    );
}

#[test]
fn x_deletes_what_is_left_only_after_a_yes_d112() {
    let Some(mut o) = Operated::with("health-left", project) else {
        return;
    };
    o.typed("7");
    o.see();
    o.typed("x");
    o.until_all(&[
        "no sensitive file is known to be left",
        "leftover deletion: exit 0",
    ]);
    o.key(KeyCode::Esc);

    let (run, file) = with_leftover(&mut o);
    let seen = o.see();
    assert!(seen.contains("sensitive files"), "{seen}");
    o.typed("/NOT DELETED");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("PermissionDenied") && seen.contains(&format!("{run} step 1 key")));
    o.typed("x");
    o.until("retry deleting 1 sensitive files now? [y/N]");
    o.key(KeyCode::Enter);
    // Refused as long as this one has not ended.
    o.until_all(&["nothing was tried", "leftover deletion: exit 0"]);
    assert!(file.exists());
    o.key(KeyCode::Esc);
    o.typed("x");
    o.until("[y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until(&format!("{run}: retried key: deleted"));
    assert!(!file.exists());
    assert!(o.f.store().events(&run).is_ok_and(|e| {
        let last = e.iter().rfind(|e| e.ev == "artifact-deleted");
        last.is_some_and(|e| e.fields["deleted"] == true)
    }));
}

#[test]
fn files_that_changed_since_the_question_are_not_what_was_agreed_to() {
    let Some(mut o) = Operated::with("health-changed", project) else {
        return;
    };
    let (_, first) = with_leftover(&mut o);
    o.typed("7");
    o.see();
    o.typed("x");
    o.until("retry deleting 1 sensitive files now? [y/N]");
    let asked = o.s.flows().last().map(|f| f.id);
    o.key(KeyCode::Tab);
    o.key(KeyCode::Esc);
    let (_, second) = with_leftover(&mut o);
    let asked = asked.unwrap_or_else(|| panic!("no flow"));
    o.c.watch(asked, true);
    o.until("retry deleting 1 sensitive files now? [y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("changed since the question; nothing was tried");
    assert!(first.exists() && second.exists());
}

#[test]
fn a_changed_output_of_a_released_run_is_told_and_g_goes_there() {
    let Some(mut o) = Operated::with("health-hashes", |f| {
        f.queue(1, "echo one");
    }) else {
        return;
    };
    let flow = o.take("s-20260101T000001Z-00aa");
    o.until("approve: type");
    o.approve();
    o.until(": exit 0");
    let of = o.s.flows().into_iter().find(|f| f.id == flow);
    let run = of.and_then(|f| f.run).unwrap_or_else(|| panic!("no run"));
    o.key(KeyCode::Esc);
    let release =
        o.s.release(&run)
            .unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(release, true);
    o.until("release the full record");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until(&format!("released {run}"));
    o.key(KeyCode::Esc);
    o.typed("7");
    o.typed("/output hash");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("the output of 1 released runs was hashed"),
        "{seen}"
    );
    assert!(!seen.contains("MISMATCH"), "{seen}");
    let raw = o.f.store().run_dir(&run).join("steps/1/out.raw");
    std::fs::write(raw, "two\n").unwrap_or_else(|e| panic!("{e}"));
    o.see();
    o.key(KeyCode::Home);
    let seen = o.see();
    let warning = format!("output hash mismatch for {run} step 1 out");
    assert!(
        seen.contains(&warning) && seen.contains("▲ MISMATCH"),
        "{seen}"
    );
    o.typed("g");
    assert!(o.see().contains("[3 Runs]"));
}

#[test]
fn p_prunes_as_the_command_does_after_a_yes() {
    let Some(mut o) = Operated::with("health-prune", project) else {
        return;
    };
    let (run, file) = with_leftover(&mut o);
    o.typed(":prune");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("[7 Health]") && seen.contains("keep_days = 0"),
        "{seen}"
    );
    o.typed("p");
    let seen = o.until("delete these 1 runs? [y/N]");
    assert!(seen.contains(&run) && seen.contains("artifacts "), "{seen}");
    o.key(KeyCode::Enter);
    o.until("prune: exit 0");
    assert!(file.exists(), "Enter alone is no");
    o.key(KeyCode::Esc);
    o.typed("p");
    o.until("[y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("pruned 1");
    assert!(!file.exists() && !o.f.store().run_dir(&run).exists());
}

#[test]
fn an_unreadable_run_is_listed_with_its_reason() {
    let Some(mut o) = Operated::with("health-unreadable", |f| {
        let run = f.store().run_dir("r-broken");
        std::fs::create_dir_all(run).unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    o.typed("7");
    o.typed("/unreadable runs");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert_eq!(seen.matches("▲ unreadable").count(), 1, "{seen}");
    assert!(seen.contains("cannot be read") && seen.contains("r-broken"));
}
