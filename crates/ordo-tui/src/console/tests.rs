//! Tests of the console as a whole, on a real session.

use ordo_operator::Exit;
use ordo_operator::human::Line;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

#[test]
fn the_start_screen_tells_each_step_and_waits_for_enter() {
    let Some(mut o) = Operated::starting("start", |f| {
        let dir = f.store().dir().join("cancel");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let request = dir.join("r-20260101T000000Z-00aa.json");
        std::fs::write(request, "{}").unwrap_or_else(|e| panic!("{e}"));
    }) else {
        return;
    };
    let seen = o.until("start: done");
    let at = |text: &str| seen.find(text).unwrap_or_else(|| panic!("{text}:\n{seen}"));
    assert!(at("-- crash recovery --") < at("r-20260101T000000Z-00aa"));
    assert!(at("r-20260101T000000Z-00aa") < at("-- executor checks --"));
    assert!(at("-- executor checks --") < at("-- recovery offers --"));
    assert!(at("-- recovery offers --") < at("none is offered"));
    assert!(!seen.contains("1 Needs you") && seen.contains("Enter continue to the console"));
    o.typed("2q");
    assert!(o.see().contains("start: done"), "no other key leaves it");
    o.key(KeyCode::Enter);
    assert!(o.see().contains("[1 Needs you]"));
}

#[test]
fn a_start_that_fails_ends_the_console_with_its_error() {
    let Some(mut o) = Operated::new("failed-start") else {
        return;
    };
    // Crash recovery never runs once a flow did.
    let sub = o.f.queue(1, "true");
    assert!(o.s.take(&sub).is_ok());
    o.until("! 1 needs you");
    let mut c = crate::console::Console::new(o.s.clone(), crate::testing::setup());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while c.ended().is_none() && std::time::Instant::now() < end {
        c.update(Default::default(), std::time::Instant::now());
        std::thread::yield_now();
    }
    let Some(Err(fail)) = c.ended() else {
        panic!("it goes on");
    };
    assert_eq!(fail.exit, Exit::Internal);
    assert!(fail.message.contains("before the first run"));
}

#[test]
fn a_close_is_refused_by_name_and_then_done_d135() {
    let Some(mut o) = Operated::new("close") else {
        return;
    };
    let sub = o.f.queue(1, "true");
    let flow = o.s.take(&sub).unwrap_or_else(|f| panic!("{}", f.message));
    o.until("! 1 needs you");
    o.typed("q");
    assert!(o.c.ended().is_none());
    let seen = o.see();
    assert!(
        seen.contains(&format!("{sub} is taken and not answered")),
        "{seen}"
    );
    o.key(KeyCode::Esc);
    assert!(!o.see().contains("is taken and not answered"));
    o.ctrl('c');
    assert!(o.see().contains("the console stays open"));

    let mut asked = o.s.questions().into_iter();
    let asked = asked.find(|a| a.flow == flow);
    let asked = asked.unwrap_or_else(|| panic!("no question"));
    assert!(o.s.answer(&asked, Line::Text("n".into())).is_ok());
    // The end of a flow is told, with its exit code.
    let seen = o.until_all(&["exit 5", "nothing needs you"]);
    assert!(seen.contains(&format!("approve {sub} (r-")), "{seen}");
    o.typed("q");
    assert_eq!(o.c.ended(), Some(&Ok(Exit::Ok)));
}

#[test]
fn the_keys_of_the_frame_work_and_a_part_to_come_names_its_commands_d126() {
    let Some(mut o) = Operated::new("keys") else {
        return;
    };
    o.typed("5");
    let seen = o.see();
    assert!(seen.contains("[5 Obligations]") && seen.contains("ordo dismiss <name>"));
    assert!(
        !seen.contains("dismiss with a note"),
        "no key of its own yet"
    );
    o.typed("?");
    let seen = o.see();
    assert!(seen.contains("in every pane where nothing is typed"));
    o.key(KeyCode::End);
    assert!(!o.see().contains("in every pane where nothing is typed"));
    o.key(KeyCode::Esc);
    assert!(o.see().contains("ordo dismiss <name>"));
    o.typed(":pru");
    assert!(o.see().contains(":prune"));
    o.key(KeyCode::Enter);
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("7 Health is not built yet; use ordo prune"));
    o.typed(":q5");
    assert!(o.see().contains(":q5"), "keys are letters there");
    o.key(KeyCode::Esc);
    assert!(o.see().contains("[5 Obligations]"));
}

#[test]
fn a_screen_that_is_too_small_takes_no_key_d109() {
    let Some(mut o) = Operated::new("small") else {
        return;
    };
    assert!(o.see_in(99, 30).contains("terminal too small"));
    o.typed("5q");
    assert!(o.c.ended().is_none());
    assert!(o.see().contains("[1 Needs you]"));
}

#[test]
fn the_header_says_when_the_definitions_cannot_be_read_again_d129() {
    let Some(mut o) = Operated::new("stale") else {
        return;
    };
    assert!(o.see().contains("worktree"));
    o.f.edit("schema = 1", "schema = 9");
    let sub = o.f.queue(1, "true");
    assert!(o.s.take(&sub).is_ok());
    let seen = o.until("worktree (CANNOT BE READ AGAIN)");
    assert!(seen.contains("example"));
    // The error of the take names why.
    o.until(&format!("approve {sub}: exit 10: "));
    o.f.edit("schema = 9", "schema = 1");
    assert!(o.s.take(&sub).is_ok());
    o.until("! 1 needs you");
    assert!(!o.see().contains("CANNOT BE READ"));
}
