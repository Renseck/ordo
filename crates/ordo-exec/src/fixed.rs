//! Fixed argv commands (spec 6.3, 7.5, 11.8; D34, D36, D43, D59, D99): the executor check,
//! `choices.command`, `hash_command` and `rm` through `argv_prefix`. No shell, no preamble and
//! no `init`; bounded by a timeout that kills the whole tree; stdin is closed; stdout and
//! stderr are collected in memory for the caller (to redact, where it records them).

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::kill::Tree;
use crate::stream::Stream;
use crate::tail::{self, LIMIT, LOOK, Queue, STREAM_LEFT_OPEN};

/// A fixed argv to run.
#[derive(Debug, Clone)]
pub struct Fixed {
    /// The resolved program.
    pub program: PathBuf,
    /// Its arguments, passed as they are.
    pub args: Vec<String>,
    /// The child's whole environment.
    pub env: Vec<(String, String)>,
    /// The time limit.
    pub timeout: Duration,
}

/// How a fixed command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixedEnd {
    /// It exited by itself, with this code (`None`: ended by a signal).
    Exited(Option<i32>),
    /// The timeout expired and the tree was killed.
    Timeout,
    /// The spawn failed: the program and the error.
    Spawn(String),
    /// It exited 0, but a process outside its tree still held a stream, so what was read of it may
    /// not be all (D147): the code and which stream, never output.
    LeftOpen(String),
}

/// The result of [`run_fixed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedRun {
    /// How it ended.
    pub end: FixedEnd,
    /// Its stdout, unredacted.
    pub stdout: Vec<u8>,
    /// Its stderr, unredacted.
    pub stderr: Vec<u8>,
}

impl FixedRun {
    /// Whether it exited 0.
    pub fn passed(&self) -> bool {
        self.end == FixedEnd::Exited(Some(0))
    }
}

/// The argv of a fixed command in the executor's namespace (spec 6.3): `prefix` then
/// `command`, `{workdir}` replaced per element when the executor has one; never through a
/// shell.
pub fn argv(prefix: Option<&[String]>, workdir: Option<&str>, command: &[String]) -> Vec<String> {
    prefix
        .unwrap_or_default()
        .iter()
        .chain(command)
        .map(|a| match workdir {
            Some(w) => a.replace("{workdir}", w),
            None => a.clone(),
        })
        .collect()
}

/// Runs `cmd` to its end or its timeout; the tree is killed on timeout and once the process
/// itself has exited (descendants holding the pipes).
pub fn run_fixed(cmd: &Fixed) -> FixedRun {
    let mut command = Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .env_clear()
        .envs(cmd.env.iter().cloned());
    match Tree::spawn(&mut command, false) {
        Ok((tree, pipes)) => attend(tree, pipes.stdout, pipes.stderr, cmd.timeout, LIMIT),
        Err(e) => FixedRun {
            end: FixedEnd::Spawn(format!("{}: {e}", cmd.program.display())),
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
    }
}

/// Collects what the process writes until it has ended or its time is up, and then for `limit`
/// at most what is still to come (D147).
fn attend(
    mut tree: Tree,
    stdout: impl Read + Send + 'static,
    stderr: impl Read + Send + 'static,
    timeout: Duration,
    limit: Duration,
) -> FixedRun {
    let (mut queue, [out, err]) = Queue::new([Stream::Out, Stream::Err]);
    tail::read(stdout, out);
    tail::read(stderr, err);
    let deadline = Instant::now() + timeout;
    let mut run = FixedRun {
        end: FixedEnd::Timeout,
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let mut keep = |stream, bytes: &[u8]| match stream {
        Stream::Err => run.stderr.extend_from_slice(bytes),
        _ => run.stdout.extend_from_slice(bytes),
    };
    let timed_out = loop {
        if let Some((stream, bytes)) = queue.look(LOOK) {
            keep(stream, &bytes);
        }
        if tail::over(tree.exited(), queue.closed()) {
            break false;
        }
        if Instant::now() >= deadline {
            break true;
        }
    };
    let _ = tree.kill();
    let left_open = queue.ended(limit).drain(keep);
    // No limit, as for a step.
    let code = tree.wait().ok().and_then(|s| s.code());
    if timed_out {
        return run;
    }
    run.end = match left_open {
        Some(what) if code == Some(0) => FixedEnd::LeftOpen(format!("{STREAM_LEFT_OPEN}: {what}")),
        _ => FixedEnd::Exited(code),
    };
    run
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shells::{Shell, for_test};

    fn sh(script: &str, timeout: Duration) -> Option<FixedRun> {
        let program = for_test(Shell::Sh)?;
        // The OS minimum, never PATH alone: a Git for Windows process started without TEMP and
        // TMP sets the shared /tmp of every live MSYS process to a folder the user cannot write.
        let lookup = |k: &str| std::env::var(k).ok();
        let env = crate::env::child_env(None, &lookup);
        Some(run_fixed(&Fixed {
            program,
            args: vec!["-c".into(), script.into()],
            env,
            timeout,
        }))
    }

    #[test]
    fn a_fixed_command_reports_rc_and_both_streams() {
        let Some(run) = sh("echo out; echo err >&2; exit 3", Duration::from_secs(30)) else {
            return;
        };
        assert_eq!(run.end, FixedEnd::Exited(Some(3)));
        assert!(!run.passed());
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "out");
        assert_eq!(String::from_utf8_lossy(&run.stderr).trim(), "err");
    }

    #[test]
    fn a_fixed_command_is_killed_at_its_timeout() {
        let Some(run) = sh("while :; do :; done", Duration::from_secs(1)) else {
            return;
        };
        assert_eq!(run.end, FixedEnd::Timeout);
    }

    #[test]
    fn workdir_is_replaced_per_element_and_nothing_else() {
        let prefix = vec![
            "wsl.exe".to_owned(),
            "--cd".to_owned(),
            "{workdir}".to_owned(),
        ];
        let cmd = vec!["test".to_owned(), "{workdir} {script}".to_owned()];
        assert_eq!(
            argv(Some(&prefix), Some("/w x"), &cmd),
            ["wsl.exe", "--cd", "/w x", "test", "/w x {script}"]
        );
        assert_eq!(argv(None, None, &cmd), ["test", "{workdir} {script}"]);
    }

    #[test]
    fn a_fixed_command_whose_stream_stays_open_is_no_success_d147() {
        let Some(sh) = for_test(Shell::Sh) else {
            return;
        };
        let run = |script: &str| {
            let lookup = |k: &str| std::env::var(k).ok();
            let mut command = Command::new(&sh);
            command.args(["-c", script]).env_clear();
            command.envs(crate::env::child_env(None, &lookup));
            let (tree, pipes) = Tree::spawn(&mut command, false).unwrap_or_else(|e| panic!("{e}"));
            // Held by the test itself: a process outside the tree.
            let (held, end) = std::io::pipe().unwrap_or_else(|e| panic!("{e}"));
            let out = pipes.stdout.chain(held);
            let limit = Duration::from_secs(1);
            let run = attend(tree, out, pipes.stderr, Duration::from_secs(30), limit);
            drop(end);
            run
        };
        let left = run("echo read");
        let FixedEnd::LeftOpen(why) = &left.end else {
            panic!("{:?}", left.end);
        };
        assert!(
            why.starts_with("stream-left-open: stdout still open 1 s"),
            "{why}"
        );
        assert!(!left.passed());
        assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "read");
        // A failure of its own keeps its reason.
        assert_eq!(run("exit 3").end, FixedEnd::Exited(Some(3)));
    }
}
