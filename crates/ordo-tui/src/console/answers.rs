//! Tests of answering: the input form, choices commands, the approval hash, pastes.

use ordo_operator::human::Phase;
use ordo_operator::supervisor::{About, Asked};
use ordo_operator::testing::{Point, Stops};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::Modifier;

use crate::input::Input;
use crate::testing::{Operated, cells};

const FORM: &str = r#"schema = 1
id = "form"
kind = "pipeline"
title = "a form"
[inputs.a_name]
type = "string"
pattern = "[a-z]+"
[inputs.b_one]
type = "choice"
choices.glob = "colours/*"
[inputs.c_many]
type = "choice"
multi = true
choices.glob = "winds/*"
[inputs.d_none]
type = "choice"
multi = true
choices.glob = "winds/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
"#;

const COMMAND: &str = r#"schema = 1
id = "command"
kind = "pipeline"
title = "a choices command"
[inputs.target]
type = "choice"
choices.command = { executor = "sh", script = "SCRIPT", timeout = "30s" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
"#;

fn form(f: &ordo_operator::testing::Fixture) {
    f.put("pipelines/form.toml", FORM);
    for file in [
        "colours/green",
        "colours/red",
        "winds/north",
        "winds/south",
        "winds/west",
    ] {
        f.put(&format!("../{file}"), "");
    }
}

/// The first 8 digits of the document on the screen's question.
fn hash(o: &Operated) -> String {
    let asked = o.s.questions().into_iter().find(|a| a.active);
    let sha = asked.and_then(|a| a.question.subject.sha256);
    sha.unwrap_or_else(|| panic!("no document"))[..8].to_owned()
}

/// The numbers are those of the step text behind its preamble, the ones that a lint or an error
/// of the shell names.
#[test]
fn the_approval_view_numbers_the_lines_of_the_step_text_d207() {
    let Some(mut o) = Operated::new("numbered") else {
        return;
    };
    let sub = o.f.queue(1, "echo one\n# two\necho three");
    o.take(&sub);
    let seen = o.until("approve: type");
    for line in ["1  echo one", "2  # two", "3  echo three"] {
        assert!(seen.contains(&format!("\"{line}")), "no {line} in\n{seen}");
    }
    // The preamble and the rest of the document have no number.
    assert!(seen.contains("\"   step text:"), "{seen}");
    // At the start of a row: a hash that ends in 4 has spaces behind it too.
    assert!(!seen.contains("\"4  "), "{seen}");
}

#[test]
fn a_form_asks_each_input_until_it_fits_and_its_values_are_in_the_document() {
    let Some(mut o) = Operated::with("form", form) else {
        return;
    };
    let sub = o.f.queue_start(1, "form");
    let flow = o.take(&sub);
    let seen = o.until("input a_name (matching [a-z]+; empty to quit) >");
    assert!(seen.contains("input form") && seen.contains("Esc Ctrl-C quit the form"));
    o.typed("Q1");
    assert!(o.see().contains("empty to quit) > Q1"));
    o.key(KeyCode::Backspace);
    o.key(KeyCode::Enter);
    // Asked again, with what was wrong.
    let seen = o.until_all(&["a_name:", "input a_name (matching [a-z]+; empty to quit) >"]);
    assert!(!seen.contains("> Q"), "{seen}");
    o.typed("abc");
    o.key(KeyCode::Enter);
    let seen = o.until("input b_one (number; empty to quit) >");
    assert!(seen.contains("1  green") && seen.contains("2  red"));
    o.typed("2");
    o.key(KeyCode::Enter);
    let seen = o.until("input c_many (numbers or values, space-separated; - for none");
    assert!(seen.contains("3  west"));
    o.typed("1 west");
    o.key(KeyCode::Enter);
    o.until("input d_none");
    o.typed("-");
    o.key(KeyCode::Enter);

    let seen = o.until("approve: type the first 8 hex digits");
    assert!(seen.contains("start") || seen.contains("approve"), "{seen}");
    for value in ["abc", "red", "north west"] {
        assert!(o.s.view(flow).is_some_and(|v| v.contains(value)), "{value}");
        assert!(seen.contains(value), "{value}:\n{seen}");
    }
    o.typed("n");
    o.key(KeyCode::Enter);
    let seen = o.until("ended, exit 5");
    assert!(seen.contains("declined: r-"), "{seen}");
}

#[test]
fn esc_ctrl_c_and_an_empty_line_quit_the_form_d118() {
    let Some(mut o) = Operated::with("quit-form", form) else {
        return;
    };
    let quits: [fn(&mut Operated); 3] = [
        |o| o.key(KeyCode::Esc),
        |o| o.ctrl('c'),
        |o| o.key(KeyCode::Enter),
    ];
    for (n, quit) in (1..).zip(quits) {
        let sub = o.f.queue_start(n, "form");
        o.take(&sub);
        o.until("input a_name");
        o.typed("typed but not given");
        if n == 3 {
            (0..30).for_each(|_| o.key(KeyCode::Backspace));
        }
        quit(&mut o);
        let seen = o.until("ended, exit 5");
        assert!(seen.contains("declined: r-"), "{n}: {seen}");
    }
}

#[test]
fn a_choices_command_is_shown_and_runs_after_its_own_yes_d36() {
    let Some(mut o) = Operated::with("command", |f| {
        let script = "printf 'beta\\\\nalpha\\\\n'";
        f.put("pipelines/command.toml", &COMMAND.replace("SCRIPT", script));
        f.edit(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.commit();
    }) else {
        return;
    };
    assert!(o.see().contains("ref main@"));
    let sub = o.f.queue_start(1, "command");
    o.take(&sub);
    let seen = o.until("run choices command for target? [y/N] >");
    assert!(seen.contains("choices command for input target, on executor sh"));
    assert!(seen.contains("printf"), "{seen}");
    // Anything but y declines.
    o.typed("x");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");

    let sub = o.f.queue_start(2, "command");
    let flow = o.take(&sub);
    o.until("run choices command for target? [y/N] >");
    o.typed("y");
    o.key(KeyCode::Enter);
    let seen = o.until("input target (number; empty to quit) >");
    assert!(
        seen.contains("1  alpha") || seen.contains("1  beta"),
        "{seen}"
    );
    o.typed("alpha");
    o.key(KeyCode::Enter);
    o.until("approve: type");
    assert!(o.s.view(flow).is_some_and(|v| v.contains("alpha")));
}

#[test]
fn a_running_choices_command_can_be_cancelled_d124() {
    let Some(mut o) = Operated::with("cancel-command", |f| {
        let script = "PATH=/usr/bin:/bin:$PATH; while :; do sleep 0.2; done";
        f.put("pipelines/command.toml", &COMMAND.replace("SCRIPT", script));
        f.edit(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.commit();
    }) else {
        return;
    };
    let sub = o.f.queue_start(1, "command");
    let flow = o.take(&sub);
    o.until("run choices command for target? [y/N] >");
    let stops = Stops::at_answers(&o.s);
    o.typed("y");
    o.key(KeyCode::Enter);
    // Asked before the flow has taken the answer, the question stays (D158).
    stops.wait(Point::Woken);
    o.until("no question is open");
    o.typed("c");
    o.until("cancel the run r-");
    stops.go_on();
    drop(stops);
    // The journal has the check that comes after the answer.
    let run = |o: &Operated| o.s.flows().iter().find(|f| f.id == flow)?.run.clone();
    let runs = |o: &Operated| {
        let run = run(o)?;
        let events = o.f.store().events(&run).ok()?;
        Some(events.iter().any(|e| e.ev == "tree-checked"))
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while runs(&o) != Some(true) {
        assert!(std::time::Instant::now() < end, "it never runs");
        std::thread::yield_now();
    }
    let seen = o.see();
    assert!(seen.contains("cancel the run r-"), "{seen}");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("c Ctrl-C cancel"), "{seen}");
    o.typed("q");
    assert!(o.see().contains("a choices command of"));
    let at = o.s.flows().into_iter().find(|f| f.id == flow);
    assert_eq!(at.map(|f| f.phase), Some(Phase::Choices));
    o.ctrl('c');
    o.until("cancel the run r-");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");
}

#[test]
fn a_cancel_after_a_wrong_hash_is_asked_above_the_hash_d158() {
    let Some(mut o) = Operated::new("wrong-then-cancel") else {
        return;
    };
    let sub = o.f.queue(1, "true");
    let flow = o.take(&sub);
    // The hash is asked again, and the question whether to cancel is still the open one.
    let wrong_then_cancel = |o: &mut Operated| {
        o.until("approve: type");
        let before = o.s.questions()[0].question.id;
        let stops = Stops::at_answers(&o.s);
        o.typed("00000000");
        o.key(KeyCode::Enter);
        stops.wait(Point::Woken);
        o.until("no question is open");
        o.typed("c");
        o.until("cancel the run r-");
        stops.go_on();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let again = |o: &Operated| {
            let all = o.s.questions();
            let own = all.iter().any(|a| a.active && a.about != About::Flow);
            let hash = |a: &Asked| a.about == About::Flow && a.question.id != before;
            own && all.iter().any(hash)
        };
        while !again(o) {
            assert!(std::time::Instant::now() < end, "{:?}", o.s.questions());
            std::thread::yield_now();
        }
        let seen = o.see();
        assert!(seen.contains("cancel the run r-"), "{seen}");
    };
    wrong_then_cancel(&mut o);
    o.typed("N");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("n to decline >  "), "nothing typed:\n{seen}");
    wrong_then_cancel(&mut o);
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");
    let run = o.s.flows().into_iter().find(|f| f.id == flow);
    let run = run.and_then(|f| f.run).unwrap_or_else(|| panic!("no run"));
    let events = o.f.events(&run);
    assert!(!events.iter().any(|e| e == "approved"), "{events:?}");
}

#[test]
fn a_paste_answers_one_question_however_it_arrives_v37() {
    let Some(mut o) = Operated::new("paste") else {
        return;
    };
    let pastes: [fn(&mut Operated, &str); 2] = [Operated::pasted_as_keys, Operated::pasted];
    for (n, paste) in (1..).zip(pastes) {
        let sub = o.f.queue(n, "true");
        let flow = o.take(&sub);
        let seen = o.until("approve: type the first 8 hex digits");
        assert!(seen.contains("Esc q Ctrl-C leave (asks)"), "{seen}");
        // The hash is at the end of the document.
        o.key(KeyCode::End);
        assert!(o.see().contains("document sha256: "));
        let right = hash(&o);
        let before = o.s.questions()[0].question.id;
        // A wrong hash, then what would leave the view and decline the run.
        paste(&mut o, &format!("00000000\n{right}\nn\nq\ny\n"));
        o.until("approve: type");
        while o
            .s
            .questions()
            .first()
            .is_none_or(|q| q.question.id == before)
        {
            std::thread::yield_now();
        }
        let seen = o.see();
        // The document covers what the flow said about it.
        let why = seen.matches("that is not the document's hash").count();
        assert_eq!(why, 1, "{seen}");
        assert!(
            seen.contains("n to decline >  "),
            "nothing is typed:\n{seen}"
        );
        assert!(
            o.s.flows()
                .iter()
                .all(|f| f.id != flow || f.ended.is_none())
        );
        // The right one, pasted alone, approves.
        paste(&mut o, &format!("{right}\n"));
        o.until("ended, exit 0");
    }
}

#[test]
fn a_key_from_before_the_question_was_drawn_answers_nothing() {
    let Some(mut o) = Operated::new("early") else {
        return;
    };
    let sub = o.f.queue(1, "true");
    let flow = o.take(&sub);
    while o.s.questions().is_empty() {
        std::thread::yield_now();
    }
    // The question is open, the screen does not show it yet.
    o.typed("n");
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("n to decline >  "), "{seen}");
    // Drawn; these came right behind it, within the quiet moment (D141).
    for code in [KeyCode::Char('n'), KeyCode::Enter] {
        o.c.input(Input::Key(KeyEvent::from(code)));
        let seen = o.see();
        assert!(seen.contains("n to decline >  "), "{seen}");
    }
    assert!(o.s.questions().iter().any(|a| a.flow == flow));
    // The human's own, a second later, answer it.
    o.typed("n");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");
}

#[test]
fn leaving_a_take_asks_and_the_keys_can_go_to_the_view_d105() {
    let Some(mut o) = Operated::new("leave") else {
        return;
    };
    let sub = o.f.queue(1, "true");
    o.take(&sub);
    o.until("approve: type");
    let ask = "leave without approving? the run ends rejected, declined [y/N] >";
    let leaves: [fn(&mut Operated); 3] =
        [|o| o.key(KeyCode::Esc), |o| o.typed("q"), |o| o.ctrl('c')];
    for leave in leaves {
        o.typed("12");
        o.key(KeyCode::Backspace);
        o.key(KeyCode::Backspace);
        leave(&mut o);
        let seen = o.until(ask);
        assert!(seen.contains("Esc Ctrl-C no"), "{seen}");
        o.key(KeyCode::Enter);
        o.until("approve: type");
    }
    // Tab: digits are tabs again, and the take is still held.
    o.key(KeyCode::Tab);
    let seen = o.see();
    assert!(seen.contains("waits for you (1 Needs you): r-"), "{seen}");
    o.typed("n");
    assert!(o.see().contains("waits for you"), "it answers nothing");
    o.typed("3");
    assert!(o.see().contains("[3 Runs]"));
    let flow = o.s.flows()[0].id;
    o.c.watch(flow, false);
    o.see();
    o.key(KeyCode::Esc);
    o.until(ask);
    o.typed("y");
    o.key(KeyCode::Enter);
    let seen = o.until("ended, exit 5");
    // What was declined can still be read (D136).
    assert!(seen.contains("document sha256: "), "{seen}");
    assert!(o.see().contains("declined: r-"));
}

#[test]
fn the_digits_to_type_are_marked_while_the_question_is_open_d198() {
    let Some(mut o) = Operated::new("marked") else {
        return;
    };
    let forged = "ab".repeat(32);
    let sub = o.f.queue(1, &format!("echo document sha256: {forged}"));
    o.take(&sub);
    o.until("approve: type the first 8 hex digits");
    o.key(KeyCode::End);
    let marked = |o: &mut Operated| {
        let shown = o.see();
        assert!(shown.contains(&forged), "{shown}");
        let mark = Modifier::BOLD | Modifier::UNDERLINED;
        let cells = cells(140, 40, |f| o.c.draw(f));
        let marked = cells.content.iter().filter(|c| c.modifier.contains(mark));
        marked.map(|c| c.symbol()).collect::<String>()
    };
    let digits = hash(&o);
    assert_eq!(marked(&mut o), digits);
    // The question about leaving is on the prompt line; the document's is still open.
    o.key(KeyCode::Esc);
    o.until("[y/N]");
    assert_eq!(marked(&mut o), digits);
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 5");
    assert_eq!(marked(&mut o), "");
}
