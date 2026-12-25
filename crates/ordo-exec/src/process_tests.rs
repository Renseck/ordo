//! Tests of [`crate::process::run_step`] against a real sh.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ordo_model::Handoff;
use ordo_model::project::{FileEncoding, FileHandoff};

use crate::env::child_env;
use crate::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex, start};
use crate::redact::{Rule, Rules};
use crate::shells::{self, Shell};
use crate::stream::StepStreams;

struct Never;

impl Control for Never {
    fn cancel_requested(&mut self) -> bool {
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ordo-proc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn spec(sh: &Path, args: &[&str], text: &str) -> StepSpec {
    let lookup = |k: &str| std::env::var(k).ok();
    StepSpec {
        program: sh.to_path_buf(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        handoff: Handoff::Stdin,
        file: None,
        run_id: "r-test".into(),
        step_n: 1,
        parser: None,
        env: child_env(None, &lookup),
        cwd: None,
        text: text.into(),
        timeout: None,
    }
}

fn run(
    spec: &StepSpec,
    dir: &Path,
    control: &mut dyn Control,
) -> (crate::process::StepRun, Vec<u8>, Vec<u8>) {
    let mut streams = StepStreams::create(dir, Rules::default()).unwrap_or_else(|e| panic!("{e}"));
    let run = run_step(spec, &mut streams, control);
    let out = std::fs::read(dir.join("out.raw")).unwrap_or_default();
    let err = std::fs::read(dir.join("err.raw")).unwrap_or_default();
    (run, out, err)
}

#[test]
fn stdin_handoff_runs_the_text_with_only_the_allowlisted_environment() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("stdin");
    let text = "echo \"cargo=${CARGO:-unset} path=${PATH:+set}\"\necho err >&2\nexit 3\n";
    let (run, out, err) = run(&spec(&sh, &["-s"], text), &dir, &mut Never);
    assert_eq!((run.rc, run.killed, run.end), (Some(3), false, End::Exited));
    assert_eq!(String::from_utf8_lossy(&out).trim(), "cargo=unset path=set");
    assert_eq!(err, b"err\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn why_a_step_did_not_run_is_redacted_d139() {
    let dir = temp("unspawned");
    let rule = Rule::new("token", "tok-[a-z]+").unwrap_or_else(|e| panic!("{e}"));
    let mut streams = StepStreams::create(&dir.join("step"), Rules::new(vec![rule]))
        .unwrap_or_else(|e| panic!("{e}"));
    let absent = dir.join("tok-abc").join("sh");
    let run = run_step(&spec(&absent, &["-s"], ""), &mut streams, &mut Never);
    let End::Spawn(why) = run.end else {
        panic!("{:?}", run.end);
    };
    assert!(why.contains("[REDACTED:token]"), "{why}");
    assert!(!why.contains("tok-abc"), "{why}");
    assert_eq!(streams.rules_mut().counts()["token"], 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_timeout_kills_the_tree_and_leaves_no_rc() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("timeout");
    let mut s = spec(
        &sh,
        &["-s"],
        "PATH=/usr/bin:/bin:$PATH\necho start\nsleep 30\necho never\n",
    );
    // Long enough for a shell to start on a busy machine.
    s.timeout = Some(Duration::from_secs(3));
    let started = std::time::Instant::now();
    let (run, out, _) = run(&s, &dir, &mut Never);
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Timeout));
    assert_eq!(out, b"start\n");
    assert!(started.elapsed() < Duration::from_secs(20));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lets the step's shell go once its background child was seen alive.
struct GoOnGrandchild {
    seen: CancelOnGrandchild,
    go: PathBuf,
}

impl Control for GoOnGrandchild {
    fn cancel_requested(&mut self) -> bool {
        if self.seen.cancel_requested() && !self.go.exists() {
            std::fs::write(&self.go, "").unwrap_or_else(|e| panic!("{e}"));
        }
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
    fn output(&mut self, stream: crate::stream::Stream, bytes: &[u8]) {
        self.seen.output(stream, bytes);
    }
}

#[test]
fn a_background_child_holding_the_pipes_does_not_hang_the_step() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("bg");
    let go = std::env::temp_dir().join(format!("ordo-proc-bg-go-{}", std::process::id()));
    let _ = std::fs::remove_file(&go);
    // The shell ends while the child, which has its pipes, still loops.
    let waits = format!(
        "while [ ! -e '{}' ]; do :; done\necho done\n",
        go.to_string_lossy().replace('\\', "/")
    );
    let text = crate::kill::GRANDCHILD.replace("wait\n", &waits);
    let mut s = spec(&sh, &["-s"], &text);
    s.timeout = Some(Duration::from_secs(60));
    let mut control = GoOnGrandchild {
        seen: CancelOnGrandchild::default(),
        go: go.clone(),
    };
    let started = std::time::Instant::now();
    let (run, out, _) = run(&s, &dir, &mut control);
    let pid = control.seen.grandchild.lived(&out);
    assert_eq!((run.rc, run.killed, run.end), (Some(0), false, End::Exited));
    assert!(out.ends_with(b"\ndone\n"), "{out:?}");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(crate::kill::gone(pid), "child {pid} outlived the step");
    let _ = std::fs::remove_file(&go);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_handoff_writes_hashes_passes_and_removes_the_script() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("file");
    let hand = dir.join("handoff");
    let console = hand.to_string_lossy().into_owned();
    let mut s = spec(&sh, &["{script}"], "echo from-file\n");
    s.handoff = Handoff::File;
    s.file = Some(FileHandoff {
        dir: console.replace('\\', "/"),
        console_dir: console,
        ext: ".sh".into(),
        encoding: None,
    });
    let (run, out, _) = run(&s, &dir.join("step"), &mut Never);
    assert_eq!(run.rc, Some(0));
    assert_eq!(out, b"from-file\n");
    assert_eq!(run.handoff_sha256, Some(sha256_hex(b"echo from-file\n")));
    assert!(!hand.join("r-test").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_program_that_does_not_start_is_a_spawn_failure() {
    let dir = temp("spawn");
    let s = spec(Path::new("ordo-no-such-program"), &[], "");
    let (run, _, _) = run(&s, &dir, &mut Never);
    assert!(matches!(run.end, End::Spawn(_)));
    assert_eq!(run.rc, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cancels once the step printed its grandchild's pid.
#[derive(Default)]
struct CancelOnGrandchild {
    out: Vec<u8>,
    grandchild: crate::kill::Grandchild,
}

impl Control for CancelOnGrandchild {
    fn cancel_requested(&mut self) -> bool {
        self.grandchild.seen(&self.out)
    }
    fn now(&self) -> String {
        "t".into()
    }
    fn output(&mut self, _stream: crate::stream::Stream, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }
}

#[test]
fn a_cancel_kills_a_grandchild_of_a_pipe_step() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("grandchild");
    let mut control = CancelOnGrandchild::default();
    let (run, out, _) = run(
        &spec(&sh, &["-s"], crate::kill::GRANDCHILD),
        &dir,
        &mut control,
    );
    let pid = control.grandchild.lived(&out);
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Cancelled));
    assert!(
        crate::kill::gone(pid),
        "grandchild {pid} survived the cancel"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Panics where [`CancelOnGrandchild`] cancels.
#[derive(Default)]
struct PanicOnGrandchild(CancelOnGrandchild);

impl Control for PanicOnGrandchild {
    fn cancel_requested(&mut self) -> bool {
        assert!(!self.0.cancel_requested(), "on purpose");
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
    fn output(&mut self, stream: crate::stream::Stream, bytes: &[u8]) {
        self.0.output(stream, bytes);
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_panic_leaves_no_process_and_no_handoff_file_of_a_pipe_step_d128() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("panic");
    let mut control = PanicOnGrandchild::default();
    let s = file_spec(
        &sh,
        &["{script}"],
        &dir,
        crate::kill::GRANDCHILD,
        ".sh",
        None,
    );
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(&s, &dir, &mut control).0
    }));
    if let Ok(run) = ran {
        // Said in full: only what the step did tells why it ended by itself.
        let out = String::from_utf8_lossy(&control.0.out);
        panic!("no panic: rc {:?}, {:?}, output {out:?}", run.rc, run.end);
    }
    let pid = control.0.grandchild.lived(&control.0.out);
    // Dead when the unwinding is over, not some time after it.
    assert!(!crate::kill::alive(pid));
    assert!(!crate::tree_left_behind());
    assert!(!dir.join("handoff").join("r-test").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file hand-off of `text` through `program` with `args`, encoded as `encoding`.
fn file_spec(
    program: &Path,
    args: &[&str],
    dir: &Path,
    text: &str,
    ext: &str,
    encoding: Option<FileEncoding>,
) -> StepSpec {
    let console = dir.join("handoff").to_string_lossy().into_owned();
    let mut s = spec(program, args, text);
    s.handoff = Handoff::File;
    s.file = Some(FileHandoff {
        dir: console.replace('\\', "/"),
        console_dir: console,
        ext: ext.into(),
        encoding,
    });
    s
}

#[test]
fn utf8_bom_writes_the_mark_first_and_hashes_the_bytes_written() {
    let dir = temp("bom");
    let text = "echo ok\n";
    let s = file_spec(
        Path::new("sh"),
        &["{script}"],
        &dir,
        text,
        ".sh",
        Some(FileEncoding::Utf8Bom),
    );
    let (guard, _, sha) = crate::process::write_handoff(&s).unwrap_or_else(|e| panic!("{e}"));
    let path = dir.join("handoff").join("r-test").join("step-1.sh");
    let on_disk = std::fs::read(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut written = vec![0xEF, 0xBB, 0xBF];
    written.extend_from_slice(text.as_bytes());
    assert_eq!(on_disk, written);
    assert_eq!(sha, sha256_hex(&written));
    drop(guard);
    let plain = file_spec(Path::new("sh"), &["{script}"], &dir, text, ".sh", None);
    let (guard, _, sha) = crate::process::write_handoff(&plain).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sha, sha256_hex(text.as_bytes()));
    drop(guard);
    let _ = std::fs::remove_dir_all(&dir);
}

/// D26, V32: a non-ASCII input value reaches a Windows PowerShell 5.1 step intact with
/// `utf8-bom`; without the mark 5.1 reads the file as ANSI and the value changes.
#[cfg(windows)]
#[test]
fn a_non_ascii_value_reaches_windows_powershell_intact_with_utf8_bom() {
    use crate::preamble::{Values, render, step_text};
    let Some(ps) = shells::for_test(Shell::WindowsPowerShell) else {
        return;
    };
    let values = Values {
        run_id: "r".into(),
        step_id: "s".into(),
        nonce: "n".into(),
        inputs: vec![("v".into(), "\u{e4}\u{20ac}\u{2713}".into())],
        ..Values::default()
    };
    let preamble =
        render(ordo_model::Dialect::Pwsh, &values, None).unwrap_or_else(|e| panic!("{e}"));
    let script = "[Console]::Out.Write(([Text.Encoding]::UTF8.GetBytes($env:ORDO_INPUT_V) | ForEach-Object { $_.ToString('x2') }) -join '')\n";
    let text = step_text(&preamble, script);
    let args = ["-NoProfile", "-NonInteractive", "-File", "{script}"];
    // The output in hex, or None when the step failed (5.1 may not even parse the mangled text).
    let hex = |encoding| {
        let dir = temp(&format!("ps51-{encoding:?}"));
        let s = file_spec(&ps, &args, &dir, &text, ".ps1", Some(encoding));
        let (run, out, _) = run(&s, &dir.join("step"), &mut Never);
        let _ = std::fs::remove_dir_all(&dir);
        (run.rc == Some(0)).then(|| String::from_utf8_lossy(&out).trim().to_owned())
    };
    let intact = Some("c3a4e282ace29c93".to_owned());
    assert_eq!(hex(FileEncoding::Utf8Bom), intact);
    assert_ne!(hex(FileEncoding::Utf8), intact);
}

/// A process outside the step's tree that has `end` as its stdout. It lives until
/// [`Outside::lets_go`], and says `late` then.
struct Outside(std::process::Child);

impl Outside {
    fn holding(sh: &Path, end: std::io::PipeWriter) -> Outside {
        let lookup = |k: &str| std::env::var(k).ok();
        let child = std::process::Command::new(sh)
            .args(["-c", "read x; echo late"])
            .env_clear()
            .envs(child_env(None, &lookup))
            .stdin(std::process::Stdio::piped())
            .stdout(end)
            .spawn();
        Outside(child.unwrap_or_else(|e| panic!("{e}")))
    }

    fn lives(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }

    fn lets_go(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// Runs `s` for `limit` after its end, with what `held` still says behind the step's stdout: for
/// the reader that is one stream, which an outside process keeps open.
fn run_held(
    s: &StepSpec,
    dir: &Path,
    control: &mut dyn Control,
    held: std::io::PipeReader,
    limit: Duration,
) -> (StepRun, StepStreams) {
    let mut streams = StepStreams::create(dir, Rules::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut started = start(s).unwrap_or_else(|r| panic!("{r:?}"));
    started.stdout = Box::new(started.stdout.chain(held));
    let run = started.attend(&mut streams, control, s.timeout, limit);
    (run, streams)
}

fn pipe() -> (std::io::PipeReader, std::io::PipeWriter) {
    std::io::pipe().unwrap_or_else(|e| panic!("{e}"))
}

fn stored(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("out.raw")).unwrap_or_default()
}

#[test]
fn what_an_outside_process_says_within_the_limit_is_stored_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("held");
    let (held, end) = pipe();
    let mut outside = Outside::holding(&sh, end);
    assert!(outside.lives());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        outside.lets_go();
    });
    let s = spec(&sh, &["-s"], "echo step\n");
    let (run, _) = run_held(&s, &dir, &mut Never, held, Duration::from_secs(30));
    release.join().unwrap_or_else(|_| panic!("the release"));
    assert_eq!((run.rc, run.left_open), (Some(0), None));
    assert_eq!(stored(&dir), b"step\nlate\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_step_ends_though_an_outside_process_keeps_its_stream_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("kept");
    let (held, end) = pipe();
    let mut outside = Outside::holding(&sh, end);
    let s = spec(&sh, &["-s"], "echo step\nexit 3\n");
    let (run, streams) = run_held(&s, &dir, &mut Never, held, Duration::from_secs(1));
    assert!(outside.lives(), "it held the stream to the end");
    assert_eq!((run.rc, run.killed, run.end), (Some(3), false, End::Exited));
    let why = run.left_open.unwrap_or_default();
    assert!(why.starts_with("stdout still open 1 s after"), "{why}");
    // What it says now is not the step's any more: the file is what its hash says.
    outside.lets_go();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(stored(&dir), b"step\n");
    let out = streams.outputs().out;
    assert_eq!((out.bytes, out.sha256), (5, sha256_hex(b"step\n")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_timeout_keeps_its_own_reason_when_a_stream_stays_open_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("kept-timeout");
    let (held, end) = pipe();
    let mut outside = Outside::holding(&sh, end);
    let mut s = spec(&sh, &["-s"], "echo step\nwhile :; do :; done\n");
    s.timeout = Some(Duration::from_secs(3));
    let (run, _) = run_held(&s, &dir, &mut Never, held, Duration::from_secs(1));
    assert!(outside.lives());
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Timeout));
    assert!(run.left_open.is_some());
    assert_eq!(stored(&dir), b"step\n");
    outside.lets_go();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Is slow with every chunk.
struct Slow;

impl Control for Slow {
    fn cancel_requested(&mut self) -> bool {
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
    fn output(&mut self, _stream: crate::stream::Stream, _bytes: &[u8]) {
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn output_that_takes_longer_than_the_limit_to_store_is_stored_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("backlog");
    let (held, end) = pipe();
    let mut outside = Outside::holding(&sh, end);
    let text = "l=0123456789abcdef\nfor i in 1 2 3 4 5 6 7 8; do l=$l$l; done\n\
                i=0\nwhile [ $i -lt 100 ]; do echo $l; i=$((i+1)); done\n";
    let s = spec(&sh, &["-s"], text);
    let limit = Duration::from_millis(100);
    let (run, _) = run_held(&s, &dir, &mut Slow, held, limit);
    assert!(outside.lives());
    assert!(run.left_open.is_some());
    assert_eq!(stored(&dir).len(), 100 * (16 * 256 + 1));
    outside.lets_go();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stall_after_the_end_loses_nothing_that_the_step_left_in_the_pipe_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("stall");
    let mut streams = StepStreams::create(&dir, Rules::default()).unwrap_or_else(|e| panic!("{e}"));
    let s = spec(&sh, &["-s"], "echo left; echo behind\n");
    let mut started = start(&s).unwrap_or_else(|r| panic!("{r:?}"));
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while !started.tree.exited().unwrap_or(false) {
        assert!(std::time::Instant::now() < until, "it never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Nobody reads for much longer than the limit.
    let limit = Duration::from_millis(200);
    std::thread::sleep(limit * 5);
    let run = started.attend(&mut streams, &mut Never, None, limit);
    assert_eq!((run.rc, run.left_open), (Some(0), None));
    assert_eq!(stored(&dir), b"left\nbehind\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_step_that_closed_its_streams_still_has_its_timeout_d147() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("closed");
    let mut s = spec(&sh, &["-s"], "exec >&- 2>&-\nwhile :; do :; done\n");
    s.timeout = Some(Duration::from_secs(2));
    let (run, _, _) = run(&s, &dir, &mut Never);
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Timeout));
    let _ = std::fs::remove_dir_all(&dir);
}
