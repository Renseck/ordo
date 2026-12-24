//! `ordo console` on a real terminal (spec 17): what refuses it, the start, a paste, a resize,
//! and the ways out.

mod common;

use common::console::{APPROVE, answer, approve, asks, console, enter, hash, pause};
use common::{Fixture, Pty, TTY, box_on_bash, code, err, record, submit};

const BLOCK: &str = r#"{"schema": 1, "kind": "block", "title": "TITLE", "executor": "sh", "script": "SCRIPT", "no_gates": "demo"}"#;

fn block(title: &str, script: &str) -> String {
    BLOCK.replace("TITLE", title).replace("SCRIPT", script)
}

#[test]
fn it_refuses_before_its_screen_opens_with_the_code_line_mode_has() {
    let f = Fixture::new("console-refused");
    // Not a terminal, or an agent's: before the project is read.
    f.edit_project("schema = 1", "schema = 9");
    let o = f.run(&["console"], "");
    assert_eq!(code(&o), 14);
    assert!(err(&o).contains("console is an operator command"));
    let mut pty = f.pty_of(&["console"], 140, 40, &[("CLAUDECODE", "1")]);
    assert_eq!(pty.wait(), 14, "{}", pty.text());
    let mut pty = f.pty_of(&["console"], 140, 40, &[]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    f.edit_project("schema = 9", "schema = 1");

    let mut first = console(&f);
    let mut second = f.pty_of(&["console"], 140, 40, &[]);
    assert_eq!(second.wait(), 13, "{}", second.text());
    assert!(second.text().contains("console.lock"));
    let bytes = String::from_utf8_lossy(&second.bytes()).into_owned();
    assert!(!bytes.contains("\x1b[?1049h"), "no screen opened");
    first.type_bytes(b"q");
    assert_eq!(first.wait(), 0, "{}", first.text());

    // A forbidden pattern in the project's own definitions.
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(
        ".ordo/pipelines/bad.toml",
        "schema = 1\nid = \"bad\"\nkind = \"pipeline\"\ntitle = \"bad\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"run\"\nexecutor = \"sh\"\nscript = \"sops -d x\"\nno_gates = \"demo\"\n",
    );
    let mut pty = f.pty_of(&["console"], 140, 40, &[]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
}

#[test]
fn a_block_is_taken_and_run_and_the_terminal_comes_back() {
    let f = Fixture::new("console-run");
    submit(&f, &block("say it", "echo from-the-step"));
    let mut pty = console(&f);
    assert!(pty.screen().alternate && !pty.screen().cursor);
    enter(&mut pty, "say it");
    approve(&mut pty);
    pty.shows(&["ended, exit 0"]);
    pause();
    pty.type_bytes(b"3");
    pty.shows(&["[3 Runs]", "succeeded", "from-the-step"]);
    // Smaller than it can be drawn: no key counts. Then back.
    pty.resize(90, 40);
    pty.shows(&["terminal too small"]);
    pty.type_bytes(b"q");
    // Nothing on the screen tells that q was read and dropped, and at the old size again it would
    // close the console. The loop looks for a key every 50 ms and draws every 500 ms at the latest.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    pty.resize(140, 40);
    pty.shows_that("3 Runs again", |text| {
        text.contains("[3 Runs]") && !text.contains("terminal too small")
    });
    pty.type_bytes(b"\x03");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let end = pty.screen();
    assert!(!end.alternate && end.cursor);
}

#[test]
fn a_paste_answers_one_question_only() {
    let f = Fixture::new("console-paste");
    submit(&f, &block("paste into it", "echo it-ran"));
    let mut pty = console(&f);
    enter(&mut pty, "paste into it");
    let digits = hash(&mut pty);
    // A wrong hash, a line break, y and a line break at once: the question that is asked again
    // gets none of it.
    let wrong = if digits.starts_with('0') {
        "11111111"
    } else {
        "00000000"
    };
    pty.type_bytes(format!("{wrong}\ry\r").as_bytes());
    pty.shows(&["that is not the document's hash"]);
    let seen = asks(&pty, APPROVE);
    assert_eq!(seen.matches("not the document's hash").count(), 1, "{seen}");
    // Nor does the question that leaves a take, when the paste goes on after Ctrl-C.
    pty.type_bytes(b"\x03y\r");
    asks(&pty, "leave without approving?");
    let seen = asks(&pty, "leave without approving?");
    assert!(!seen.contains("exit 5"), "{seen}");
    pty.type_bytes(b"\r");
    answer(&mut pty, APPROVE, &digits);
    pty.shows(&["ended, exit 0"]);
    pause();
    pty.type_bytes(b"q");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}

/// The console, with the approved step of [`TTY`] waiting for the terminal.
fn waiting(f: &Fixture) -> Pty {
    box_on_bash(f);
    submit(f, TTY);
    let mut pty = console(f);
    enter(&mut pty, "keys");
    approve(&mut pty);
    pty.shows(&["step block waits for the terminal"]);
    pause();
    pty.type_bytes(b"1");
    pty.shows(&["[1 Needs you]", "wants the terminal"]);
    assert!(!pty.text().contains("st1>"), "nothing of it started");
    pty
}

#[test]
fn a_tty_step_gets_the_terminal_and_the_console_gets_it_back() {
    let f = Fixture::new("console-tty");
    let mut pty = waiting(&f);
    pty.type_bytes(b"f");
    pty.expect("st1>");
    let seen = pty.screen();
    assert!(!seen.alternate && seen.cursor, "{}", seen.text());
    assert!(
        seen.text().contains("step 1 block (tty) has the terminal"),
        "{}",
        seen.text()
    );
    // Ctrl-C is the program's; Ctrl-] is not, and q closes nothing.
    pty.type_bytes(b"\x03");
    let text = pty.expect("st2>");
    assert!(text.contains("a=3") || text.contains("got-int"), "{text}");
    pty.type_bytes(b"\x1d");
    pty.expect("cancel the run? [y/N]");
    pty.type_bytes(b"n");
    pty.expect("ordo: resumed");
    // What a program can leave behind is undone (V38).
    pty.type_bytes(b"q");
    let text = pty.expect("st3>");
    assert!(text.contains("b=113"), "{text}");
    pty.type_bytes(b"\r");
    pty.expect("ended rc 0; Enter returns to the console");
    assert!(!pty.screen().alternate, "the end stays until it is read");
    pause();
    pty.type_bytes(b"q");
    pause();
    assert!(!pty.screen().alternate);
    pty.type_bytes(b"\r");
    pty.shows(&["[1 Needs you]"]);
    assert!(pty.screen().alternate);
    pause();
    pty.type_bytes(b"3");
    // The record says so first; the console closes only once the flow has ended.
    pty.shows(&["[3 Runs]", "succeeded", "): exit 0"]);
    pty.type_bytes(b"q");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(record(&f)["state"], "succeeded");
}

#[test]
fn ctrl_bracket_cancels_a_tty_step_of_the_console() {
    let f = Fixture::new("console-tty-cancel");
    let mut pty = waiting(&f);
    pty.type_bytes(b"f");
    pty.expect("st1>");
    pty.type_bytes(b"\x1d");
    pty.expect("cancel the run? [y/N]");
    pause();
    pty.type_bytes(b"y");
    pty.expect("Enter returns to the console");
    pause();
    pty.type_bytes(b"\r");
    pty.shows(&["[1 Needs you]"]);
    pause();
    pty.type_bytes(b"3");
    pty.shows(&["[3 Runs]", "cancelled", "): exit 3"]);
    pty.type_bytes(b"q");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(record(&f)["state"], "cancelled");
}

/// The settings of the terminal come back too, and the step's tree is dead (V39).
#[cfg(target_os = "linux")]
#[test]
fn a_signal_kills_the_trees_and_gives_the_terminal_back_d143() {
    let f = Fixture::new("console-signal");
    let mark = f.root.join("pid");
    let script = format!("echo $$ > '{}'; while :; do :; done", mark.display());
    submit(&f, &block("spins", &script));
    let mut pty = console(&f);
    enter(&mut pty, "spins");
    approve(&mut pty);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let step = loop {
        let text = std::fs::read_to_string(&mark).unwrap_or_default();
        if let Ok(pid) = text.trim().parse::<u32>() {
            break pid;
        }
        assert!(std::time::Instant::now() < end, "the step never ran");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    std::thread::sleep(std::time::Duration::from_millis(500));
    let stat = || std::fs::read_to_string(format!("/proc/{step}/stat")).unwrap_or_default();
    assert!(stat().contains(") R"), "not at work: {}", stat());
    let tty = std::fs::read_link(format!("/proc/{}/fd/0", pty.pid()));
    let tty = tty.unwrap_or_else(|e| panic!("{e}"));
    let settings = || {
        let mut stty = std::process::Command::new("stty");
        let o = stty.arg("-F").arg(&tty).arg("-a").output();
        let o = o.unwrap_or_else(|e| panic!("{e}"));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert!(settings().contains("-icanon"));
    let kill = std::process::Command::new("sh");
    let mut kill = kill;
    let sent = kill
        .args(["-c", &format!("kill -TERM {}", pty.pid())])
        .status();
    assert!(sent.is_ok_and(|s| s.success()));
    let after = loop {
        let now = settings();
        if !now.contains("-icanon") {
            break now;
        }
        assert!(std::time::Instant::now() < end, "still raw: {now}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(
        after.contains(" icanon") && after.contains(" echo "),
        "{after}"
    );
    assert_ne!(pty.wait(), 0);
    let end = pty.screen();
    assert!(!end.alternate && end.cursor);
    let stat = stat();
    assert!(stat.is_empty() || stat.contains(") Z"), "{stat}");
}
