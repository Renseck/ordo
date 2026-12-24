//! Tests of 3 Runs: the list, what the agent sees, a step's output, and cancelling.

use ordo_operator::facts::{Stream, output};
use ordo_operator::human::Phase;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

const TWO: &str = r#"schema = 1
id = "two"
kind = "pipeline"
title = "two steps"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "first"
  type = "run"
  executor = "sh"
  script = '''
i=0
while [ $i -lt 300 ]; do echo "line $i"; i=$((i+1)); done
echo to-stderr >&2
'''
  no_gates = "demo"
  [[stages.steps]]
  id = "second"
  type = "run"
  executor = "sh"
  script = '''
printf 'live\033[31m\n'
while [ ! -e 'ROOT/stop' ]; do :; done
'''
  no_gates = "demo"
"#;

/// Starts `two` and waits until its second step runs.
fn running(o: &mut Operated) -> String {
    let flow = o.s.start("two", &[]);
    let flow = flow.unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(flow, true);
    o.until("approve: type");
    o.approve();
    let second = |p: &Phase| matches!(p, Phase::Step { id, .. } if id == "second");
    while !o.s.flows().iter().any(|f| second(&f.phase)) {
        std::thread::yield_now();
    }
    let run = o.s.flows()[0].run.clone();
    o.until("--- step 2 second");
    o.typed("3");
    run.unwrap_or_default()
}

fn two(tag: &str) -> Option<Operated> {
    Operated::with(tag, |f| {
        let root = f.slashes(&f.root);
        f.put("pipelines/two.toml", &TWO.replace("ROOT", &root));
    })
}

fn stop(o: &Operated) {
    std::fs::write(o.f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_running_step_is_read_while_it_writes_and_every_step_can_be_chosen() {
    let Some(mut o) = two("log") else {
        return;
    };
    let run = running(&mut o);
    let seen = o.until_all(&["► running", "step second", "live"]);
    assert!(
        seen.contains("step 2 second · merged · text · last 200 · follows"),
        "{seen}"
    );
    assert!(seen.contains("1 first: ✓ passed rc 0"), "{seen}");
    assert!(seen.contains("wait          keeps waiting"), "{seen}");
    assert!(!seen.contains("\u{1b}"));

    // The log pane: the step before, its streams, its form, how much of it.
    o.key(KeyCode::BackTab);
    o.typed("p");
    let seen = o.until("line 299");
    assert!(!seen.contains("line 250 "), "{seen}");
    // Where the line of the other stream stands among these is not certain (spec 9.2).
    let both = output(&o.f.store(), &run, 1, Stream::Merged).bytes;
    let both = String::from_utf8_lossy(&both).into_owned();
    assert!(both.contains("to-stderr\n") && both.lines().count() == 301);
    o.key(KeyCode::Home);
    o.until("-- 101 earlier lines omitted --");
    o.typed("o");
    o.until("step 1 first · out");
    o.typed("t");
    assert!(o.see().contains("how many lines (all, or a number) >"));
    o.typed("0");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("\"0\" is not a number above 0"));
    o.typed("tall");
    o.key(KeyCode::Enter);
    o.key(KeyCode::Home);
    let seen = o.until_all(&["all lines", "line 0"]);
    assert!(!seen.contains("omitted"), "{seen}");
    o.typed("oR");
    o.until_all(&["step 1 first · err · raw", "to-stderr"]);
    o.typed("noo");
    o.until("step 2 second · out");
    o.until("live\\x1b[31m");

    // Another terminal can name it, and Ctrl-C asks as it does in line mode.
    o.ctrl('c');
    let seen = o.until(&format!("cancel the run {run}? [y/N]"));
    assert!(seen.contains("[3 Runs]"));
    o.key(KeyCode::Enter);
    o.until("no question is open");
    o.typed("c");
    o.until("cancel the run");
    o.typed("y");
    o.key(KeyCode::Enter);
    // The record says so first; the flow ends, and is told, a moment later.
    let told = format!("({run}): exit 3");
    let seen = o.until_all(&["■ cancelled", "exits 3 now", &told]);
    assert!(seen.contains("wait released keeps waiting"), "{seen}");
    o.typed("c");
    assert!(o.see().contains("there is nothing to cancel"));
    // Its messages can still be read.
    o.key(KeyCode::Tab);
    o.typed("m");
    o.until("--- step 1 first");
}

#[test]
fn the_list_has_every_run_and_entry_with_its_state_and_a_filter_never_hides_what_is_asked_for() {
    let Some(mut o) = two("list") else {
        return;
    };
    for n in 1..=3 {
        o.f.queue(n, "true");
    }
    o.take("s-20260101T000001Z-00aa");
    o.until("approve: type");
    o.approve();
    o.until("ended, exit 0");
    assert!(o.f.store().withdraw("s-20260101T000002Z-00aa").is_ok());
    o.typed("3");
    let seen = o.see();
    for text in [
        "✓ succeeded",
        "○ queued",
        "– withdrawn",
        "withheld",
        "Runs: 1 of 1 · state all · limit 50",
        "exits 0 now",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.typed("s");
    o.typed("nope");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("\"nope\": all, queued, awaiting_start"));
    o.typed("sfailed");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("Runs: 0 of 0 · state failed"), "{seen}");
    // The submission's id finds its run, as `ordo status` does.
    o.typed(":status s-20260101T000001Z-00aa");
    o.key(KeyCode::Enter);
    let seen = o.until("id            r-");
    assert!(seen.contains("state all"), "{seen}");
    // An entry without a run is one the agent waits for too.
    o.typed(":status s-20260101T000003Z-00aa");
    o.key(KeyCode::Enter);
    let seen = o.until("id            s-20260101T000003Z-00aa");
    assert!(seen.contains("next          start"), "{seen}");
    o.typed(":status s-none");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("s-none is not in 3 Runs (exit 12)"));
}

#[test]
fn the_json_of_the_list_and_of_the_agent_is_the_command_lines_d101() {
    let Some(mut o) = Operated::new("json") else {
        return;
    };
    let sub = o.f.queue(1, "true");
    o.take(&sub);
    o.until("approve: type");
    o.approve();
    o.until("ended, exit 0");
    o.typed("3");
    o.until("exits 0 now");
    o.typed("J");
    let runs = ordo_operator::facts::runs(&o.f.store(), None, 20);
    let runs = runs.unwrap_or_else(|f| panic!("{}", f.message));
    let json = serde_json::to_string(&runs).unwrap_or_default();
    assert!(o.see().contains(json.get(..100).unwrap_or(&json)), "{json}");
    o.key(KeyCode::Esc);
    o.key(KeyCode::Tab);
    o.typed("J");
    let seen = o.see();
    let head = "{\"schema\":1,\"id\":\"r-";
    assert!(
        seen.contains("ordo wait --json") && seen.contains(head),
        "{seen}"
    );
}

#[test]
fn the_runs_at_their_design_size() {
    let Some(mut o) = two("runs-view") else {
        return;
    };
    let run = running(&mut o);
    o.until_all(&["► running", "live"]);
    stop(&o);
    // The list and what the agent sees are read one after the other.
    let seen = o.until_all(&["✓ succeeded", "exits 0 now", &format!("({run}): exit 0")]);
    let below: Vec<_> = seen.lines().skip(1).collect();
    insta::assert_snapshot!(
        "runs_140x40",
        below.join("\n").replace(&run, "r-20260101T000000Z-0000")
    );
}
