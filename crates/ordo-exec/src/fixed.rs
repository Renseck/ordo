//! Fixed argv commands (spec 6.3, 7.5, 11.8; D34, D36, D43, D59, D99): the executor check,
//! `choices.command`, `hash_command` and `rm` through `argv_prefix`. No shell, no preamble and
//! no `init`; bounded by a timeout that kills the whole tree; stdin is closed; stdout and
//! stderr are collected in memory for the caller (to redact, where it records them).

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::kill::Tree;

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

fn collect(mut pipe: impl Read + Send + 'static, tx: mpsc::Sender<(bool, Vec<u8>)>, err: bool) {
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = pipe.read_to_end(&mut all);
        let _ = tx.send((err, all));
    });
}

/// Runs `cmd` to its end or its timeout; the tree is killed on timeout and once the process
/// itself has exited (descendants holding the pipes).
pub fn run_fixed(cmd: &Fixed) -> FixedRun {
    let mut command = Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .env_clear()
        .envs(cmd.env.iter().cloned());
    let (mut tree, pipes) = match Tree::spawn(&mut command, false) {
        Ok(t) => t,
        Err(e) => {
            return FixedRun {
                end: FixedEnd::Spawn(format!("{}: {e}", cmd.program.display())),
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
        }
    };
    let (tx, rx) = mpsc::channel();
    collect(pipes.stdout, tx.clone(), false);
    collect(pipes.stderr, tx, true);
    let deadline = Instant::now() + cmd.timeout;
    let mut out = FixedRun {
        end: FixedEnd::Exited(None),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let mut open = 2;
    let mut timed_out = false;
    let mut exited = false;
    while open > 0 {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok((true, bytes)) => {
                out.stderr = bytes;
                open -= 1;
            }
            Ok((false, bytes)) => {
                out.stdout = bytes;
                open -= 1;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !exited && tree.exited().unwrap_or(false) {
            exited = true;
            let _ = tree.kill();
        }
        if !exited && !timed_out && Instant::now() >= deadline {
            timed_out = true;
            let _ = tree.kill();
        }
    }
    let status = tree.wait();
    out.end = if timed_out {
        FixedEnd::Timeout
    } else {
        FixedEnd::Exited(status.ok().and_then(|s| s.code()))
    };
    out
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
}
