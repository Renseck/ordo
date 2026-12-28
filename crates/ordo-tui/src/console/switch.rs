//! Tests of the project switch (D106): what refuses it, what it keeps, and that nothing of the
//! project that was left reaches the other one.

use ordo_operator::testing::{Fixture, hold_console_lock, lock_is_free};
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

/// 9 Settings with `dir` typed on the project line.
fn go(o: &mut Operated, dir: &std::path::Path) {
    o.typed("9");
    o.see();
    o.key(KeyCode::Home);
    o.key(KeyCode::Enter);
    o.typed(&dir.to_string_lossy());
    o.key(KeyCode::Enter);
}

fn at_start(o: &mut Operated) {
    o.go_on();
    o.until("start: done");
    o.key(KeyCode::Enter);
}

fn dir_of(f: &Fixture, id: &str) -> std::path::PathBuf {
    f.store_of(id).dir().to_path_buf()
}

#[test]
fn nothing_of_the_old_project_reaches_the_new_one_d106() {
    let Some(mut o) = Operated::with("switch-clean", |f| {
        // The old one: a rule, a pipeline, a run to recover, and an entry.
        f.other("second", &[("name = \"", "name = \"The second: ")]);
        f.edit(
            "[policy.definitions]\n",
            "[[policy.redact]]\nname = \"mine\"\npattern = \"hush-[0-9]\"\n[policy.definitions]\n",
        );
        f.crashed();
        f.queue(1, "echo first");
        let second = f.store_of("second");
        let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "hush-1 in second",
            "executor": "sh", "script": "echo hush-2", "no_gates": "demo" });
        let queued = second.enqueue("s-20260101T000002Z-00cc", block.to_string().as_bytes());
        queued.unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    let old = o.s.clone();
    assert_eq!(old.offers().len(), 1);
    // Something typed, something validated, a filter, and an offer that is open.
    o.typed("8");
    o.see();
    o.typed("pfor the old one");
    o.key(KeyCode::F(2));
    o.until("NOT VALID");
    o.typed("3");
    o.typed("/crashed");
    o.key(KeyCode::Enter);
    let offer = old.offers()[0].clone();
    let flow = old
        .open_offer(&offer)
        .unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(flow, true);
    o.until("finally");
    o.key(KeyCode::Tab);
    let second = o.f.root.join("repo-second");
    go(&mut o, &second);
    // What was typed on is for no project.
    o.typed("ZZZ");
    at_start(&mut o);

    assert!(o.s.offers().is_empty() && o.s.flows().is_empty() && o.s.questions().is_empty());
    let project = o.s.session().project();
    assert_eq!(project.config.id, "second");
    assert!(project.config.policy.redact.is_empty());
    assert!(!o.s.notes().contains(&offer), "{}", o.s.notes());
    let seen = o.see();
    assert!(
        seen.contains("ordo │ second") && seen.contains("nothing needs you"),
        "{seen}"
    );
    for tab in ["1", "2", "3", "4", "5", "6", "7", "8", "9"] {
        o.typed(tab);
        o.see();
        let seen = o.see();
        for text in [
            "ZZZ",
            "crashed",
            &offer,
            "echo first",
            "block 1",
            "NOT VALID",
            "mine",
        ] {
            assert!(!seen.contains(text), "{tab}: {text}:\n{seen}");
        }
    }
    // Its own entry runs, and the old rule hides nothing of it.
    o.take("s-20260101T000002Z-00cc");
    let seen = o.until("approve: type");
    assert!(
        seen.contains("echo hush-2") && !seen.contains("REDACTED"),
        "{seen}"
    );
    o.approve();
    o.until("): exit 0");
    assert!(
        o.f.store().runs().is_ok_and(|r| r.len() == 1),
        "the old one got no run"
    );
    assert!(o.f.store_of("second").runs().is_ok_and(|r| r.len() == 1));

    // The old lock is held until the last of the old console is gone.
    assert!(!lock_is_free(&dir_of(&o.f, "second")));
    drop(old);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !lock_is_free(&dir_of(&o.f, "example")) {
        assert!(
            std::time::Instant::now() < end,
            "the old lock is still held"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn the_new_projects_rules_hold_from_its_first_text_on() {
    let Some(mut o) = Operated::with("switch-rules", |f| {
        let rule = "[[policy.redact]]\nname = \"theirs\"\npattern = \"hush-[0-9]\"\n\
            [policy.definitions]\n";
        f.other("second", &[("[policy.definitions]\n", rule)]);
        let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "one",
            "executor": "sh", "script": "echo hush-2", "no_gates": "demo" });
        let queued = f.store_of("second");
        let queued = queued.enqueue("s-20260101T000002Z-00cc", block.to_string().as_bytes());
        queued.unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    let second = o.f.root.join("repo-second");
    go(&mut o, &second);
    at_start(&mut o);
    o.take("s-20260101T000002Z-00cc");
    o.until("approve: type");
    o.approve();
    let seen = o.until("): exit 0");
    assert!(seen.contains("[REDACTED:theirs]"), "{seen}");
}

#[test]
fn what_refuses_a_close_refuses_the_switch_d135() {
    let Some(mut o) = Operated::with("switch-refused", |f| {
        f.other("second", &[]);
        f.queue(1, "until [ -e \"$GATE\" ]; do :; done");
    }) else {
        return;
    };
    let second = o.f.root.join("repo-second");
    let sub = "s-20260101T000001Z-00aa";
    o.take(sub);
    o.until("approve: type");
    // Tab gives the keys to the view, and Esc there would ask; another tab opens over it.
    o.key(KeyCode::Tab);
    go(&mut o, &second);
    let seen = o.see();
    assert!(seen.contains("the console stays open"), "{seen}");
    assert!(
        seen.contains(&format!("{sub} is taken and not answered")),
        "{seen}"
    );
    assert!(!o.c.left());
    let mut asked = o.s.questions().into_iter();
    assert!(
        asked.any(|a| a.question.subject.sha256.is_some()),
        "it is still asked"
    );
    // Once it runs, the run refuses it.
    let flow = o.s.flows().last().map(|f| f.id).unwrap_or_default();
    o.c.watch(flow, true);
    o.until("approve: type");
    o.approve();
    o.until("► 1 running");
    o.key(KeyCode::Esc);
    go(&mut o, &second);
    let seen = o.see();
    assert!(seen.contains("has not ended; cancel it first"), "{seen}");
    assert!(!o.c.left());
    assert!(lock_is_free(&dir_of(&o.f, "second")));
    let (s, end) = (
        o.s.clone(),
        std::time::Instant::now() + std::time::Duration::from_secs(20),
    );
    assert!(s.cancel(flow).is_ok());
    while s.flows().iter().any(|f| f.ended.is_none()) && std::time::Instant::now() < end {
        for asked in s.questions() {
            let _ = s.answer(&asked, ordo_operator::human::Line::Text("y".into()));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.flows().iter().all(|f| f.ended.is_some()));
}

#[test]
fn a_project_that_cannot_be_opened_leaves_the_console_where_it_was() {
    let Some(mut o) = Operated::with("switch-stays", |f| {
        f.other("second", &[]);
        let bad = f.other("bad", &[]);
        std::fs::write(bad.join(".ordo/project.toml"), "x").unwrap_or_else(|e| panic!("{e}"));
        f.queue(1, "true");
    }) else {
        return;
    };
    let root = o.f.root.clone();
    go(&mut o, &root.join("nowhere"));
    assert!(
        o.see()
            .contains("the console stays here: exit 13: no .ordo/project.toml in")
    );
    go(&mut o, &root.join("repo-bad"));
    assert!(o.see().contains("the console stays here: exit 10"));
    go(&mut o, &root.join("repo"));
    assert!(o.see().contains("shows this project already"));
    // In another spelling too (D182), through a folder that exists: Linux resolves no `..` after
    // one that does not.
    go(&mut o, &root.join("repo-bad"));
    assert!(o.see().contains("the console stays here: exit 10"));
    go(
        &mut o,
        &root.join("repo-bad").join("..").join("repo").join("."),
    );
    assert!(o.see().contains("shows this project already"));
    // Another client has it.
    let dir = dir_of(&o.f, "second");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let held = hold_console_lock(&dir);
    go(&mut o, &root.join("repo-second"));
    let seen = o.see();
    assert!(
        seen.contains("exit 13: another operator client holds console.lock"),
        "{seen}"
    );
    drop(held);
    assert!(!o.c.left() && !lock_is_free(&dir_of(&o.f, "example")));
    // It goes on: an entry is taken and run.
    o.take("s-20260101T000001Z-00aa");
    o.until("approve: type");
    o.approve();
    o.until("): exit 0");
}

#[test]
fn a_clone_of_the_same_project_keeps_its_lock_and_starts_anew() {
    let Some(mut o) = Operated::with("switch-clone", |f| {
        let clone = f.slashes(&f.root.join("repo-example"));
        // The path as the console makes it.
        let clone = std::path::absolute(clone).unwrap_or_else(|e| panic!("{e}"));
        let clones = format!("[[clones]]\npath = '{}'\n[resources]\n", clone.display());
        f.edit("[resources]\n", &clones);
        f.other("example", &[]);
    }) else {
        return;
    };
    let clone = o.f.root.join("repo-example");
    let old = o.s.clone();
    go(&mut o, &clone);
    at_start(&mut o);
    assert!(
        o.s.notes().contains("its console.lock is kept"),
        "{}",
        o.s.notes()
    );
    assert!(o.s.notes().contains("-- crash recovery --"));
    drop(old);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(!lock_is_free(&dir_of(&o.f, "example")), "never given up");
    assert!(o.see().contains("repo-example"));
}
