//! Tests of a refresh from the console (spec 16.2, 16.5): the choice of its probes, its document, and
//! its runs.

use ordo_operator::human::Kind;
use ordo_operator::supervisor::{About, Asked, Cause, FlowKind};
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

/// A probe with a value per file in `.ordo/hosts`; its runs end once GO exists.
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
  script = """
echo "looks at $ORDO_INPUT_HOST"
PATH=/usr/bin:/bin:$PATH
while [ ! -e 'GO' ]; do sleep 0.2; done
ordo_gate used 12
"""
  [[stages.steps.gates]]
  name = "used"
  int = { lt = 80 }
"#;

/// A probe without values.
const CLOCK: &str = r#"schema = 1
id = "clock"
kind = "probe"
title = "the clock"
stale_after = "1h"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  script = "ordo_gate used 1"
  [[stages.steps.gates]]
  name = "used"
  int = { lt = 80 }
"#;

/// A probe whose values come from a command.
const LISTED: &str = r#"schema = 1
id = "listed"
kind = "probe"
title = "values of a command"
stale_after = "1h"
for_each = "target"
[inputs.target]
type = "choice"
choices.command = { executor = "sh", script = "echo west", timeout = "30s" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  script = "ordo_gate used 1"
  [[stages.steps.gates]]
  name = "used"
  int = { lt = 80 }
"#;

fn go(o: &Operated) {
    std::fs::write(o.f.root.join("go"), "").unwrap_or_else(|e| panic!("{e}"));
}

fn with_probes(tag: &str) -> Option<Operated> {
    Operated::with(tag, |f| {
        let go = f.slashes(&f.root.join("go"));
        f.put("pipelines/disk.toml", &DISK.replace("GO", &go));
        f.put("pipelines/clock.toml", CLOCK);
        f.put("hosts/a", "");
        f.put("hosts/b", "");
    })
}

/// The refresh of both values of `disk`, its document on the screen.
fn shown(o: &mut Operated) -> String {
    o.typed("5");
    o.see();
    o.typed(":refresh disk");
    o.key(KeyCode::Enter);
    o.until("Refresh: which probes? 1 of 2 chosen");
    o.key(KeyCode::Enter);
    o.until("approve 2 runs: type")
}

/// Its runs, in their order, once it is approved.
fn runs(o: &Operated) -> Vec<String> {
    let flows = o.s.flows();
    let flow = flows.last().unwrap_or_else(|| panic!("no flow"));
    let doc = o.s.refreshed(flow.id);
    let doc = doc.unwrap_or_else(|| panic!("not approved"));
    doc.runs.iter().map(|r| r.run.clone()).collect()
}

/// The question that has the keys.
fn asked(o: &Operated) -> Asked {
    let active = o.s.questions().into_iter().find(|a| a.active);
    active.unwrap_or_else(|| panic!("no question"))
}

fn reason(o: &Operated, run: &str) -> (String, Option<String>) {
    let record = o.f.store().read_record(run);
    let record = record.ok().flatten();
    let record = record.unwrap_or_else(|| panic!("no record of {run}"));
    (record.state.as_str().to_owned(), record.reason)
}

#[test]
fn the_choice_marks_probes_and_starts_nothing() {
    let Some(mut o) = with_probes("choice") else {
        return;
    };
    o.typed("5");
    // The rows: clock, disk a, disk b. The choice opens at the probe of the selected one.
    o.see();
    o.key(KeyCode::Down);
    o.typed("r");
    let seen = o.see();
    for text in [
        "Refresh: which probes? 2 of 2 chosen",
        "  [x] clock",
        "> [x] disk",
        "2 values, from a glob",
        "Space mark",
        "a all or none",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.typed(" ");
    let seen = o.see();
    assert!(seen.contains("1 of 2 chosen"), "{seen}");
    assert!(seen.contains("> [ ] disk"), "{seen}");
    o.typed("a");
    assert!(o.see().contains("2 of 2 chosen"));
    o.typed("a");
    assert!(o.see().contains("0 of 2 chosen"));
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("no probe is chosen"), "{seen}");
    // One that appears while the human chooses is not chosen.
    let next = CLOCK.replace("clock", "later");
    o.f.put("pipelines/later.toml", &next);
    let seen = o.until("0 of 3 chosen");
    assert!(seen.contains("[ ] later"), "{seen}");
    o.key(KeyCode::Esc);
    let seen = o.see();
    assert!(!seen.contains("which probes?"), "{seen}");
    assert!(o.s.flows().is_empty() && o.s.questions().is_empty());
}

#[test]
fn the_palette_opens_the_choice_with_what_was_typed() {
    let Some(mut o) = with_probes("choice-palette") else {
        return;
    };
    o.typed(":refresh clock");
    o.key(KeyCode::Enter);
    let seen = o.until("1 of 2 chosen");
    assert!(seen.contains("> [x] clock"), "{seen}");
    assert!(seen.contains("[ ] disk"), "{seen}");
    o.typed(":refresh");
    o.key(KeyCode::Enter);
    o.until("2 of 2 chosen");
    o.typed(":refresh nope");
    o.key(KeyCode::Enter);
    let seen = o.until("probe nope is not defined (exit 12)");
    assert!(!seen.contains("which probes?"), "{seen}");
    // Another command of the same tab opens none.
    o.typed(":status");
    o.key(KeyCode::Enter);
    o.typed("5");
    assert!(!o.see().contains("which probes?"));
    assert!(o.s.flows().is_empty(), "the palette started something");
}

#[test]
fn only_the_hash_of_the_document_approves_and_a_run_in_full_lies_over_it() {
    let Some(mut o) = with_probes("refresh-hash") else {
        return;
    };
    let seen = shown(&mut o);
    assert!(seen.contains("Esc q back from a run in full"), "{seen}");
    let first = asked(&o);
    assert_eq!(
        (first.question.kind, first.about.clone()),
        (Kind::RunHash, About::Flow)
    );
    let sha = first.question.subject.sha256.clone().unwrap_or_default();
    o.key(KeyCode::End);
    let seen = o.see();
    let line = format!("refresh document sha256: {sha}");
    assert!(seen.contains(&line), "{seen}");
    o.typed("v 2");
    o.key(KeyCode::Enter);
    let seen = o.until("run 2 of 2 in full: r-");
    assert!(seen.contains("Esc: back to the document"), "{seen}");
    o.until("approve 2 runs: type");
    // Neither a run's own hash nor a yes is one of the refresh.
    for wrong in ["y", "a", "00000000"] {
        let before = asked(&o).question.id;
        o.see();
        o.typed(wrong);
        o.key(KeyCode::Enter);
        o.until("that is not the refresh document's hash");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while o.s.questions().iter().all(|a| a.question.id == before) {
            assert!(std::time::Instant::now() < end, "it does not ask again");
            std::thread::yield_now();
        }
        o.see();
    }
    // Esc goes back to the document before it asks whether to leave.
    o.key(KeyCode::Esc);
    let seen = o.see();
    assert!(!seen.contains("in full: r-"), "{seen}");
    assert_eq!(asked(&o).about, About::Flow);
    o.key(KeyCode::Esc);
    let leave = "leave without approving? the refresh is declined; no probe's result changes [y/N]";
    o.until(leave);
    o.key(KeyCode::Enter);
    o.until("approve 2 runs: type");
    assert_eq!(asked(&o).question.subject.sha256, Some(sha));
    o.key(KeyCode::Esc);
    o.until(leave);
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");
    let history = o.f.store().refreshes();
    let history = history.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(history.map(|h| h.len()), Some(1));
    let left = o.f.store().runs();
    let left = left.unwrap_or_else(|e| panic!("{e}"));
    assert!(left.is_empty(), "a run was made: {left:?}");
}

#[test]
fn a_cancel_names_the_run_whose_turn_it_is_and_y_is_for_that_one_only_d152() {
    let Some(mut o) = with_probes("refresh-cancel") else {
        return;
    };
    shown(&mut o);
    o.approve();
    o.until("looks at a");
    let runs = runs(&o);
    let seen = o.see();
    assert!(seen.contains(&format!("refresh · {}", runs[0])), "{seen}");
    assert!(seen.contains("○ waiting"), "{seen}");
    assert_eq!(o.s.close(), Err(vec![Cause::Run(runs[0].clone())]));
    o.typed("q");
    assert!(o.see().contains("the console stays open"));
    let prompt = |run: &str| format!("cancel {run} (y), the whole refresh (a), or nothing [N] ");
    o.typed("c");
    o.until("the whole refresh (a)");
    assert_eq!(asked(&o).question.prompt, prompt(&runs[0]));
    o.key(KeyCode::Enter);
    o.until("no question is open");
    o.typed("c");
    o.until("the whole refresh (a)");
    o.typed("y");
    o.key(KeyCode::Enter);
    // The next one has its turn.
    o.until("looks at b");
    o.typed("c");
    o.until("the whole refresh (a)");
    assert_eq!(asked(&o).question.prompt, prompt(&runs[1]));
    o.key(KeyCode::Enter);
    go(&o);
    o.until("ended, exit 1");
    assert_eq!(reason(&o, &runs[0]).0, "cancelled");
    assert_eq!(reason(&o, &runs[1]).0, "succeeded");
}

#[test]
fn a_cancels_the_whole_refresh_and_its_other_runs_never_start_d152() {
    let Some(mut o) = with_probes("refresh-cancel-all") else {
        return;
    };
    shown(&mut o);
    o.approve();
    o.until("looks at a");
    let runs = runs(&o);
    // In 3 Runs the other one waits; the messages of the refresh are one key away.
    o.key(KeyCode::Esc);
    o.typed("3");
    // The header counts the one that runs.
    let seen = o.until_all(&["waits for its turn", "○ waiting", "► 1 running"]);
    assert!(seen.contains(&runs[1]), "{seen}");
    o.typed("s");
    o.typed("waiting");
    o.key(KeyCode::Enter);
    let seen = o.until("Runs: 1 of 1 · state waiting");
    assert!(seen.contains(&runs[1]), "{seen}");
    o.typed("s");
    o.typed("all");
    o.key(KeyCode::Enter);
    o.until("Runs: 2 of 2 · state all");
    o.typed("m");
    o.until("m messages or output");
    o.typed("c");
    o.until("the whole refresh (a)");
    o.typed("a");
    o.key(KeyCode::Enter);
    o.until("ended, exit 3");
    assert_eq!(reason(&o, &runs[0]).0, "cancelled");
    let never = ("cancelled".to_owned(), Some("refresh-cancelled".to_owned()));
    assert_eq!(reason(&o, &runs[1]), never);
}

#[test]
fn a_second_refresh_is_refused_with_the_reason_and_the_choice_stays_d157() {
    let Some(mut o) = with_probes("refresh-twice") else {
        return;
    };
    shown(&mut o);
    o.approve();
    o.until("looks at a");
    o.key(KeyCode::Esc);
    o.typed("5");
    o.see();
    o.typed("r");
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.until("refresh: exit 13: it is open already");
    assert!(seen.contains("which probes?"), "{seen}");
    go(&o);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while o.s.flows().iter().any(|f| f.ended.is_none()) {
        assert!(std::time::Instant::now() < end, "it does not end");
        std::thread::yield_now();
    }
}

#[test]
fn an_open_recovery_offer_refuses_a_refresh_from_the_choice_d157() {
    let mut run = String::new();
    let Some(mut o) = Operated::with("refresh-offer", |f| {
        f.put("pipelines/clock.toml", CLOCK);
        run = f.crashed();
    }) else {
        return;
    };
    o.typed(":refresh clock");
    o.key(KeyCode::Enter);
    o.until("1 of 1 chosen");
    o.key(KeyCode::Enter);
    let why = format!("refresh: exit 13: answer the recovery offer first: {run}");
    o.until(&why);
    assert!(o.s.flows().iter().all(|f| f.kind != FlowKind::Refresh));
}

/// The one run that is not in `known`, which has it from then on.
fn newest(o: &Operated, known: &mut Vec<String>) -> String {
    let runs = o.f.store().runs().unwrap_or_else(|e| panic!("{e}"));
    let new: Vec<_> = runs.into_iter().filter(|r| !known.contains(r)).collect();
    let [run] = &new[..] else {
        panic!("{new:?}");
    };
    known.push(run.clone());
    run.clone()
}

/// Goes to `run` in 3 Runs, with the keys on the list.
fn select(o: &mut Operated, run: &str) {
    o.typed(&format!(":status {run}"));
    o.key(KeyCode::Enter);
    o.until(&format!("id            {run}"));
    o.key(KeyCode::BackTab);
}

#[test]
fn the_messages_of_a_run_of_an_earlier_client_are_not_kept() {
    let mut run = String::new();
    let Some(mut o) = Operated::with("not-here", |f| run = f.crashed()) else {
        return;
    };
    select(&mut o, &run);
    o.typed("m");
    let why = format!("{run} did not run in this console; the messages of a run are not kept");
    o.until(&why);
}

#[test]
fn a_command_of_a_probe_asks_its_own_yes_and_no_leaves_the_probe_out() {
    let Some(mut o) = Operated::with("refresh-command", |f| {
        f.put("pipelines/listed.toml", LISTED);
        f.put("pipelines/clock.toml", CLOCK);
        f.edit(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.commit();
    }) else {
        return;
    };
    let ask = "run choices command for target? [y/N] >";
    let mut known = Vec::new();
    // Enter, and anything that is not y: the refresh goes on without that probe.
    for no in ["", "a"] {
        o.typed("5");
        o.see();
        o.typed("r");
        let seen = o.see();
        assert!(seen.contains("asks its own y/N"), "{seen}");
        o.key(KeyCode::Enter);
        let seen = o.until(ask);
        assert!(seen.contains("Esc leave this probe out"), "{seen}");
        o.typed(no);
        o.key(KeyCode::Enter);
        o.until("approve 1 run: type");
        o.typed("n");
        o.key(KeyCode::Enter);
        o.until("ended, exit 5");
        o.key(KeyCode::Esc);
        // The run of the command ran here, and its messages are those of the refresh (O19).
        let run = newest(&o, &mut known);
        select(&mut o, &run);
        o.typed("m");
        o.until("declined; no probe's result changes");
        o.key(KeyCode::Esc);
        o.typed("c");
        let seen = o.see();
        assert!(seen.contains("there is nothing to cancel"), "{seen}");
    }
    o.typed("5");
    o.see();
    o.typed("r");
    o.see();
    o.key(KeyCode::Enter);
    o.until(ask);
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("approve 2 runs: type");
    // Before the answer its run waits for no turn, and has not ended.
    let run = newest(&o, &mut known);
    o.key(KeyCode::Tab);
    select(&mut o, &run);
    o.typed("c");
    let seen = o.see();
    let why = format!("{run} is of a refresh that is not answered yet; m shows it");
    assert!(seen.contains(&why), "{seen}");
    assert!(!seen.contains("waits for its turn"), "{seen}");
    o.typed("m");
    o.until("a Tab answer its question");
    o.key(KeyCode::Tab);
    o.until("approve 2 runs: type");
    o.approve();
    o.until("ended, exit 0");
}
