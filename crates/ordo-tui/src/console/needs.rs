//! Tests of 1 Needs you: what waits for the human, and how each of it is answered.

use ordo_operator::human::Phase;
use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

/// A terminal that comes free only when the test says so.
struct Held(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);

impl ordo_operator::supervisor::Tty for Held {
    fn enter(&self, _: &str) {
        let free = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = free.recv_timeout(std::time::Duration::from_secs(20));
    }
    fn leave(&self, _: Option<i32>) {}
    fn write(&self, _: &[u8]) {}
    fn keys(&self) -> Option<Vec<u8>> {
        None
    }
}

#[test]
fn what_is_typed_before_the_step_has_the_terminal_is_no_key_of_the_console_d113() {
    let Some(mut o) = Operated::new("typed-ahead") else {
        return;
    };
    let (free, held) = std::sync::mpsc::channel();
    o.s.lend(std::sync::Arc::new(Held(held.into())));
    let block = serde_json::json!({ "schema": 1, "kind": "block", "title": "typed",
        "executor": "sh", "script": "true", "no_gates": "demo", "tty": true });
    let id = "s-20260101T000001Z-00aa";
    let queued = o.f.store().enqueue(id, block.to_string().as_bytes());
    queued.unwrap_or_else(|e| panic!("{e}"));
    let flow = o.take(id);
    o.until("approve: type the first 8 hex digits");
    o.approve();
    o.until("waits for the terminal");
    o.key(KeyCode::Esc);
    o.typed("1");
    o.until("wants the terminal");
    o.typed("f");
    // The start of a password: q closes nothing, 3 opens no tab.
    o.typed("q3:");
    let seen = o.see();
    assert!(seen.contains("[1 Needs you]"), "{seen}");
    assert!(!seen.contains("the console stays open"), "{seen}");
    // Ctrl-C asks, and its answer gets through.
    o.ctrl('c');
    o.until("cancel the run");
    o.typed("n");
    o.key(KeyCode::Enter);
    assert!(free.send(()).is_ok());
    let ended = |s: &ordo_operator::supervisor::Supervisor| {
        s.flows().iter().any(|f| f.id == flow && f.ended.is_some())
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !ended(&o.s) && std::time::Instant::now() < end {
        std::thread::yield_now();
    }
    assert!(ended(&o.s));
}

#[test]
fn a_question_is_listed_and_answered_from_here() {
    let Some(mut o) = Operated::new("needs") else {
        return;
    };
    assert!(o.see().contains("nothing needs you; m shows"));
    let subs = [o.f.queue(1, "true"), o.f.queue(2, "true")];
    let mut flows = Vec::new();
    for (n, sub) in (1..).zip(&subs) {
        flows.push(o.s.take(sub).unwrap_or_else(|f| panic!("{}", f.message)));
        // The oldest question is first.
        o.until(&format!("to answer {n}"));
    }
    let seen = o.until("to answer 2");
    assert!(seen.contains("! approve"), "{seen}");
    assert!(seen.contains("a answers it; Enter shows all of it"));
    // Enter shows the view, and the keys stay with it.
    o.key(KeyCode::Down);
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("document sha256: ") && seen.contains("step text:"),
        "{seen}"
    );
    o.key(KeyCode::Char('n'));
    assert!(o.s.flows().iter().all(|f| f.ended.is_none()));
    o.typed("1");
    // `a` answers the selected one.
    o.typed("a");
    o.until("approve: type");
    o.approve();
    let seen = o.until("ended, exit 0");
    assert!(seen.contains(&format!("approve {}", subs[1])), "{seen}");
    let ended = |o: &Operated, id| o.s.flows().iter().any(|f| f.id == id && f.ended.is_some());
    assert!(ended(&o, flows[1]) && !ended(&o, flows[0]));

    // Its record is one to release now.
    o.key(KeyCode::Esc);
    o.until("not released 1");
    o.key(KeyCode::End);
    o.see();
    o.typed("r");
    let seen = o.until("release the full record (output, gate values, infos) to the agent?");
    assert!(!seen.contains("not released 1"), "{seen}");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    assert!(o.see().contains("not released 0"));
}

#[test]
fn an_open_recovery_offer_refuses_a_take_and_is_answered_here_d127() {
    let Some(mut o) = Operated::with("offer", |f| _ = f.crashed()) else {
        return;
    };
    let seen = o.see();
    assert!(seen.contains("! recovery offered"), "{seen}");
    assert!(seen.contains("a run that was cut off"), "{seen}");
    o.f.queue(1, "true");
    o.typed("2");
    o.see();
    o.key(KeyCode::Enter);
    assert!(o.see().contains("answer the recovery offer first"));
    o.typed("1");
    o.key(KeyCode::Enter);
    o.until("approve: type");
    // Left, it stays an offer.
    o.key(KeyCode::Esc);
    o.until("! recovery offered");
    assert_eq!(o.s.offers().len(), 1);
    o.key(KeyCode::Enter);
    o.until("approve: type");
    o.approve();
    o.until("ended, exit 0");
    assert!(o.s.offers().is_empty());
}

#[test]
fn an_offer_that_could_not_be_prepared_is_tried_again_and_refuses_nothing_d127() {
    let mut run = String::new();
    let Some(mut o) = Operated::with("refused", |f| {
        run = f.crashed();
        let path = f.store().run_dir(&run).join("approval.json");
        let _ = std::fs::rename(&path, path.with_extension("kept"));
    }) else {
        return;
    };
    let seen = o.see();
    assert!(seen.contains("△ recovery not offered"), "{seen}");
    assert!(
        seen.contains("Needs you: to answer 0"),
        "it refuses nothing"
    );
    o.key(KeyCode::Enter);
    let seen = o.until("exit 13");
    assert!(seen.contains(&format!("recovery {run}")), "{seen}");
    let path = o.f.store().run_dir(&run).join("approval.json");
    let _ = std::fs::rename(path.with_extension("kept"), &path);
    o.until("△ recovery not offered");
    o.key(KeyCode::Enter);
    o.until("approve: type");
    assert_eq!(o.s.offers(), [run]);
}

#[test]
fn a_blocked_run_is_listed_with_its_reason_and_needs_no_answer() {
    let Some(mut o) = Operated::with("blocked", |f| {
        let stop = f.slashes(&f.root.join("stop"));
        let wait = format!("while [ ! -e '{stop}' ]; do :; done");
        for (n, script) in [(1, wait.as_str()), (2, "true")] {
            enqueue_locked(f, n, script);
        }
    }) else {
        return;
    };
    o.take("s-1");
    o.until("approve: type");
    o.approve();
    let runs = |o: &Operated| {
        let step = |p: &Phase| matches!(p, Phase::Step { .. });
        o.s.flows().iter().any(|f| step(&f.phase))
    };
    while !runs(&o) {
        std::thread::yield_now();
    }
    o.take("s-2");
    o.until("approve: type");
    o.approve();
    o.until("blocked: lock host:a is held by run");
    o.typed("1");
    let holder = o.s.flows()[0].run.clone().unwrap_or_default();
    let seen = o.until("‖ blocked");
    assert!(
        seen.contains(&format!("lock host:a (holder: {holder})")),
        "{seen}"
    );
    assert!(seen.contains("it needs no answer"), "{seen}");
    o.typed("a");
    assert!(o.see().contains("there is nothing to answer"));
    std::fs::write(o.f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
    o.until("not released 2");
}

fn enqueue_locked(f: &Fixture, n: u8, script: &str) {
    let block = serde_json::json!({ "schema": 1, "kind": "block", "title": format!("block {n}"),
        "executor": "sh", "script": script, "no_gates": "demo", "locks": ["host:a"] });
    let queued = f
        .store()
        .enqueue(&format!("s-{n}"), block.to_string().as_bytes());
    queued.unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn what_belongs_to_no_run_can_be_read_after_the_start_screen_too_d142() {
    let Some(mut o) = Operated::with("messages", |f| {
        let dir = f.store().run_dir("r-20260101T000000Z-00aa");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("events.jsonl"), "no json\n").unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    assert!(o.see().contains("▲ "), "the header counts it");
    o.typed("m");
    let seen = o.see();
    for text in [
        "messages of this console",
        "-- health --",
        "run unreadable: r-20260101T000000Z-00aa",
        "-- crash recovery --",
        "-- recovery offers --",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.key(KeyCode::Esc);
    assert!(o.see().contains("Needs you: to answer 0"));
}

/// A probe with a value per file in `.ordo/hosts`.
const DISK: &str = r#"schema = 1
id = "disk"
kind = "probe"
title = "disk of {{ inputs.host }}"
stale_after = "1h"
for_each = "host"
[inputs.host]
type = "choice"
choices.glob = ".ordo/hosts/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = "true"
"#;

#[test]
fn the_unreleased_runs_of_probes_are_one_line_that_opens() {
    let Some(mut o) = Operated::with("needs-probes", |f| {
        f.put("pipelines/disk.toml", DISK);
        // More than the list has rows for; each is a real run, so no more than that.
        for n in 1..=12 {
            f.put(&format!("hosts/h{n:02}"), "");
        }
    }) else {
        return;
    };
    let sub = o.f.queue(1, "true");
    let flow = o.take(&sub);
    o.until("approve: type");
    o.approve();
    let ended = |o: &Operated, id| o.s.flows().iter().any(|f| f.id == id && f.ended.is_some());
    while !ended(&o, flow) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let refresh = o.s.refresh(&[]).unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(refresh, true);
    o.until("approve 12 runs: type");
    o.approve();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !ended(&o, refresh) {
        assert!(std::time::Instant::now() < end, "{}", o.see());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Esc closes the view once the console knows of the end.
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    o.typed("1");
    let seen = o.until("not released 13");
    // The other run is still in sight, and the probes' runs are one line under it.
    let at = |text: &str| seen.find(text).unwrap_or_else(|| panic!("{text}:\n{seen}"));
    assert!(
        at("block 1 (succeeded)") < at("12 runs of probes"),
        "{seen}"
    );
    assert!(!seen.contains("disk of h"), "{seen}");

    o.key(KeyCode::End);
    o.typed("r");
    assert!(o.see().contains("these are several runs; Enter lists them"));
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(
        seen.contains("disk of h") && seen.contains("12 runs of probes"),
        "{seen}"
    );
    // Each is released on its own.
    o.key(KeyCode::Down);
    o.see();
    o.typed("r");
    o.until("release the full record (output, gate values, infos) to the agent?");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    let seen = o.until("not released 12");
    assert!(seen.contains("11 runs of probes"), "{seen}");
    // Hidden again.
    o.key(KeyCode::Home);
    o.key(KeyCode::Down);
    let seen = o.see();
    assert!(
        seen.contains("> ⊘ not released            11 runs"),
        "{seen}"
    );
    o.key(KeyCode::Enter);
    assert!(!o.see().contains("disk of h"), "{}", o.see());
}
