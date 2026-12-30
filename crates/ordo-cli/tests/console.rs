//! `ordo console` on a real terminal (spec 17): what refuses it, the start, a paste, a resize,
//! and the ways out.

mod common;

use common::console::{
    APPROVE, Growth, answer, approve, asks, blank, console, counts, enter, go, hash, pause, press,
    press_until, quit, quit_by, selected,
};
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
    quit(&mut first);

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

/// The first block that was submitted to ordo for ordo itself (2026-12-28): Git Bash gave the
/// folder with slashes, and the console found it through its current folder.
#[test]
fn a_console_in_the_folder_of_a_project_that_was_submitted_with_slashes_opens_d182() {
    let f = Fixture::new("console-slashes");
    let dir = f.repo().to_string_lossy().replace('\\', "/");
    let args = ["submit", "block", "-", "--project", &dir];
    let o = f.run(&args, &block("from slashes", "echo from-the-step"));
    assert_eq!(code(&o), 0, "{}", err(&o));
    let project = f.project_state().join("project.json");
    let text = std::fs::read_to_string(&project).unwrap_or_else(|e| panic!("{e}"));
    let mut file: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    // As the ordo of that day wrote it.
    file["roots"][0]["path"] = dir.into();
    let old = serde_json::to_vec_pretty(&file).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&project, &old).unwrap_or_else(|e| panic!("{e}"));
    let mut pty = console(&f);
    enter(&mut pty, "from slashes");
    approve(&mut pty);
    pty.shows(&["ended, exit 0"]);
    quit(&mut pty);
    assert_eq!(record(&f)["state"], "succeeded");
    assert_eq!(std::fs::read(&project).ok(), Some(old), "no second entry");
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
    go(&mut pty, "3 Runs");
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
    quit_by(&mut pty, b"\x03");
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
    counts(&mut pty, APPROVE);
    pty.type_bytes(format!("{wrong}\ry\r").as_bytes());
    pty.shows(&["that is not the document's hash"]);
    pause();
    let seen = asks(&pty, APPROVE);
    assert_eq!(seen.matches("not the document's hash").count(), 1, "{seen}");
    // Nor does the question that leaves a take, when the paste goes on after Ctrl-C.
    counts(&mut pty, APPROVE);
    pty.type_bytes(b"\x03y\r");
    asks(&pty, "leave without approving?");
    pause();
    let seen = asks(&pty, "leave without approving?");
    assert!(!seen.contains("exit 5"), "{seen}");
    press(&mut pty, b"\r", APPROVE, |text| {
        blank(text, "leave without approving?")
    });
    answer(&mut pty, APPROVE, &digits);
    pty.shows(&["ended, exit 0"]);
    quit(&mut pty);
}

/// The console, with the approved step of [`TTY`] waiting for the terminal.
fn waiting(f: &Fixture) -> Pty {
    box_on_bash(f);
    submit(f, TTY);
    let mut pty = console(f);
    enter(&mut pty, "keys");
    approve(&mut pty);
    pty.shows(&["step block waits for the terminal"]);
    go(&mut pty, "1 Needs you");
    pty.shows(&["[1 Needs you]", "wants the terminal"]);
    assert!(!pty.text().contains("st1>"), "nothing of it started");
    pty
}

/// Gives the step the terminal.
fn give(pty: &mut Pty) {
    press(pty, b"f", "st1>", |text| {
        text.contains("wants the terminal")
    });
}

#[test]
fn a_tty_step_gets_the_terminal_and_the_console_gets_it_back() {
    let f = Fixture::new("console-tty");
    let mut pty = waiting(&f);
    give(&mut pty);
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
    press(&mut pty, b"\r", "[1 Needs you]", |_| true);
    assert!(pty.screen().alternate);
    go(&mut pty, "3 Runs");
    // The record says so first; the console closes only once the flow has ended.
    pty.shows(&["[3 Runs]", "succeeded", "): exit 0"]);
    quit(&mut pty);
    assert_eq!(record(&f)["state"], "succeeded");
}

/// ConPTY draws what comes after an empty line at an absolute row, so on a terminal that still
/// shows something the step's text lands on top of that.
#[test]
fn a_tty_step_starts_on_an_empty_terminal_d196() {
    let f = Fixture::new("console-tty-clear");
    let step = |title: &str, script: &str| {
        block(title, script).replace(r#""executor": "sh""#, r#""executor": "box", "tty": true"#)
    };
    let mut pty = console(&f);
    let run = |pty: &mut Pty, title: &str, script: &str, prompt: &str| {
        submit(&f, &step(title, script));
        enter(pty, title);
        approve(pty);
        pty.shows(&["step block waits for the terminal"]);
        go(pty, "1 Needs you");
        // The run before it is not released, and its row can be the selected one.
        let wants = |text: &str| selected(text, "wants the terminal");
        press_until(pty, b"\x1b[A", "its row selected", wants, |text| {
            !wants(text)
        });
        press(pty, b"f", prompt, wants);
        pty.screen().text()
    };
    let old = "for i in 1 2 3 4 5 6 7 8 9; do echo old-$i-old-$i; done; printf 'one> '; read -r z";
    let seen = run(&mut pty, "the first", old, "one>");
    assert!(seen.contains("old-9-old-9"), "it was there: {seen}");
    pty.type_bytes(b"\r");
    pty.shows(&["old-9-old-9", "Enter returns to the console"]);
    press(&mut pty, b"\r", "[1 Needs you]", |_| true);

    let new = "echo new; echo; printf 'two> '; read -r z";
    let seen = run(&mut pty, "the second", new, "two>");
    assert!(!seen.contains("old-"), "{seen}");
    let mut lines = seen.lines().filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    assert!(first.contains("(tty) has the terminal"), "{seen}");
    assert!(seen.starts_with(first), "at the top: {seen}");
    assert_eq!(lines.collect::<Vec<_>>(), ["new", "two>"], "{seen}");
    pty.type_bytes(b"\r");
    pty.shows(&["Enter returns to the console"]);
    press(&mut pty, b"\r", "[1 Needs you]", |_| true);
    go(&mut pty, "3 Runs");
    pty.shows(&["[3 Runs]", "succeeded"]);
    quit(&mut pty);
}

#[test]
fn ctrl_bracket_cancels_a_tty_step_of_the_console() {
    let f = Fixture::new("console-tty-cancel");
    let mut pty = waiting(&f);
    give(&mut pty);
    pty.type_bytes(b"\x1d");
    pty.expect("cancel the run? [y/N]");
    press(&mut pty, b"y", "Enter returns to the console", |_| true);
    press(&mut pty, b"\r", "[1 Needs you]", |_| true);
    go(&mut pty, "3 Runs");
    pty.shows(&["[3 Runs]", "cancelled", "): exit 3"]);
    quit(&mut pty);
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

/// What a failed wait tells must name the right console host, and must end.
#[cfg(windows)]
#[test]
fn a_failed_wait_finds_the_console_host_of_its_own_console() {
    use common::stall::{asked, host_of, reader_of, threads};
    let host = |pty: &Pty| host_of(pty.pid()).unwrap_or_else(|e| panic!("{e}"));
    // The name, the parent and whether it lives, from another source than threads.ps1.
    let seen = |id: u32| {
        let mut ask = std::process::Command::new("pwsh");
        let script = format!(
            "Get-CimInstance Win32_Process -Filter 'ProcessId = {id}' | ForEach-Object {{ \"$($_.Name) $($_.ParentProcessId)\" }}"
        );
        ask.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        let (end, text) = asked(ask, std::time::Duration::from_secs(20));
        assert!(end.starts_with("ended with exit code: 0"), "{end}: {text}");
        text.trim().to_owned()
    };
    let (f, g) = (Fixture::new("host-one"), Fixture::new("host-two"));
    let (mut one, mut two) = (console(&f), console(&g));
    let (first, second) = (host(&one), host(&two));
    assert_ne!(first, second);
    // portable-pty has the test program make the pseudo-console, so that is the parent.
    let ours = format!("conhost.exe {}", std::process::id());
    assert_eq!((seen(first), seen(second)), (ours.clone(), ours.clone()));

    // The host ends with its console, and the other one stays.
    quit(&mut one);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !seen(first).is_empty() {
        assert!(std::time::Instant::now() < until, "{first} still lives");
    }
    assert_eq!(seen(second), ours);

    let (test, reads) = (std::process::id().to_string(), reader_of(two.pid()));
    let (end, text) = threads(two.pid(), &["-Test", &test, "-Reader", &reads]);
    assert!(end.starts_with("ended with exit code: 0"), "{end}: {text}");
    for part in [
        format!("the console: process {}, ", two.pid()),
        format!("its console host: process {second}, "),
        "Wait ".to_owned(),
        "1 s later: ".to_owned(),
        // How far it came, for a wait in vain.
        "threads.ps1: begins".to_owned(),
        "threads.ps1: compiled".to_owned(),
        // The healthy reader waits for bytes.
        format!("({reads}): Wait Executive NtReadFile("),
    ] {
        assert!(text.contains(&part), "{part}: {text}");
    }
    quit(&mut two);
}

#[test]
fn a_program_that_a_failed_wait_asks_has_a_time_limit() {
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh);
    let mut hangs = std::process::Command::new(sh.unwrap_or_else(|| "sh".into()));
    hangs.args(["-c", "echo started; while :; do :; done"]);
    let start = std::time::Instant::now();
    let (end, text) = common::stall::asked(hangs, std::time::Duration::from_secs(3));
    assert!(end.starts_with("NO ANSWER within 3 s, killed"), "{end}");
    assert_eq!(text, "started\n", "it lived");
    assert!(start.elapsed().as_secs() < 15);
}

#[test]
fn an_interrupted_read_is_no_end_and_an_error_is_told_with_its_code() {
    use common::stall::{Reader, read_all};
    use std::io::{Error, ErrorKind, Read, Result};
    struct Steps(Vec<Result<&'static [u8]>>);
    impl Read for Steps {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
            let bytes = self.0.remove(0)?;
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
    }
    let read = |last| {
        let state = std::sync::Mutex::new(Reader::default());
        let mut got = Vec::new();
        let interrupted = Err(Error::from(ErrorKind::Interrupted));
        let steps = Steps(vec![Ok(b"a"), interrupted, Ok(b"b"), last]);
        read_all(steps, &state, |bytes| got.extend_from_slice(bytes));
        assert_eq!(got, b"ab");
        format!("{state:?}")
    };
    assert!(read(Ok(b"")).contains("end: Some(\"0 bytes\")"));
    let text = read(Err(Error::from_raw_os_error(5)));
    assert!(text.contains("OS code Some(5)"), "{text}");
    assert!(text.contains("interrupted: 1"), "{text}");
}

#[test]
fn typed_text_may_take_long_while_it_grows_d145() {
    let from = std::time::Instant::now();
    let at = |s: u64| from + std::time::Duration::from_secs(s);
    let text = |t: &str| Some(t.to_owned());
    let mut slow = Growth::new(from);
    for (s, seen) in [
        (1, "a"),
        (29, "ab"),
        (58, "abc"),
        (87, "abcd"),
        (116, "abcde"),
    ] {
        assert_eq!(slow.over(at(s), text(seen)), None, "{s} s");
    }
    let why = slow.over(at(121), text("abcdef"));
    assert!(
        why.is_some_and(|w| w.starts_with("120 s are over")),
        "{why:?}"
    );
    let mut stopped = Growth::new(from);
    assert_eq!(stopped.over(at(20), text("a")), None);
    assert_eq!(stopped.over(at(50), text("a")), None);
    let why = stopped.over(at(51), text("a"));
    assert_eq!(why, Some("it did not change for 30 s"));
    let mut never = Growth::new(from);
    assert!(never.over(at(31), None).is_some());
}
