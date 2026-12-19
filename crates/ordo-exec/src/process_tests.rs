//! Tests of [`crate::process::run_step`] against a real sh.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ordo_model::Handoff;
use ordo_model::project::FileHandoff;

use crate::env::child_env;
use crate::process::{Control, End, StepSpec, run_step, sha256_hex};
use crate::redact::Rules;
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

struct CancelAfter(u32);

impl Control for CancelAfter {
    fn cancel_requested(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 == 0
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
    s.timeout = Some(Duration::from_millis(500));
    let started = std::time::Instant::now();
    let (run, out, _) = run(&s, &dir, &mut Never);
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Timeout));
    assert_eq!(out, b"start\n");
    assert!(started.elapsed() < Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_kills_the_tree() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("cancel");
    let (run, _, _) = run(
        &spec(&sh, &["-s"], "PATH=/usr/bin:/bin:$PATH\nsleep 30\n"),
        &dir,
        &mut CancelAfter(4),
    );
    assert_eq!((run.rc, run.killed, run.end), (None, true, End::Cancelled));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_background_child_holding_the_pipes_does_not_hang_the_step() {
    let Some(sh) = shells::for_test(Shell::Sh) else {
        return;
    };
    let dir = temp("bg");
    let started = std::time::Instant::now();
    let (run, out, _) = run(
        &spec(
            &sh,
            &["-s"],
            "PATH=/usr/bin:/bin:$PATH\nsleep 30 &\necho done\n",
        ),
        &dir,
        &mut Never,
    );
    assert_eq!((run.rc, run.killed), (Some(0), false));
    assert_eq!(out, b"done\n");
    assert!(started.elapsed() < Duration::from_secs(10));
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
}

impl Control for CancelOnGrandchild {
    fn cancel_requested(&mut self) -> bool {
        crate::kill::grandchild_pid(&self.out).is_some()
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
    assert_eq!((run.killed, run.end), (true, End::Cancelled));
    let pid = crate::kill::grandchild_pid(&out)
        .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&out)));
    assert!(
        crate::kill::gone(pid),
        "grandchild {pid} survived the cancel"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
