//! Running one step's process (spec sections 8.4, 9.1, 9.2 and 9.5): the hand-off, the spawn in
//! a process tree with the environment allowlist, one reader thread per pipe, the timeout and
//! cancel, and the kill-tree.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ordo_model::Handoff;
use ordo_model::project::{FileEncoding, FileHandoff};
use sha2::{Digest, Sha256};

use crate::kill::Tree;
use crate::redact::Rules;
use crate::stream::{StepStreams, Stream};

/// The sha256 of `bytes` in lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What to run.
#[derive(Debug, Clone)]
pub struct StepSpec {
    /// The resolved program.
    pub program: PathBuf,
    /// The executor's arguments; `{script}` is replaced per element (file hand-off).
    pub args: Vec<String>,
    /// The hand-off.
    pub handoff: Handoff,
    /// The hand-off directories (file hand-off).
    pub file: Option<FileHandoff>,
    /// The run id (names the per-run hand-off directory).
    pub run_id: String,
    /// The step number (names the hand-off file).
    pub step_n: u32,
    /// The parser's 1-based position in the step, when this runs a parser script: its hand-off
    /// file is `<n>-parser-<k><ext>` (D45).
    pub parser: Option<u32>,
    /// The child's whole environment.
    pub env: Vec<(String, String)>,
    /// The child's working directory.
    pub cwd: Option<PathBuf>,
    /// The approved step text, from memory.
    pub text: String,
    /// The timeout.
    pub timeout: Option<Duration>,
}

/// How a step's process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// It exited by itself.
    Exited,
    /// The timeout expired and the tree was killed.
    Timeout,
    /// The human cancelled and the tree was killed.
    Cancelled,
    /// The hand-off failed; nothing was spawned.
    Handoff(String),
    /// The spawn failed.
    Spawn(String),
}

impl End {
    /// Runs why the step did not run through the redaction rules: a program, a path or the
    /// operating system's text may hold a value.
    pub(crate) fn redact(&mut self, rules: &mut Rules) {
        if let End::Handoff(why) | End::Spawn(why) = self {
            *why = rules.value(why);
        }
    }

    /// The record's step `reason` code when the end itself fails the step.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            End::Exited => None,
            End::Timeout => Some("timeout"),
            End::Cancelled => Some("cancelled"),
            End::Handoff(_) => Some("handoff"),
            End::Spawn(_) => Some("spawn"),
        }
    }
}

/// The result of [`run_step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRun {
    /// The exit code; `None` when killed or not run.
    pub rc: Option<i32>,
    /// Whether ordo killed the tree before the process exited.
    pub killed: bool,
    /// How it ended.
    pub end: End,
    /// The hand-off file's sha256 (file hand-off).
    pub handoff_sha256: Option<String>,
}

/// What the run loop asks its caller while the process runs.
pub trait Control {
    /// Whether the human asked to cancel (polled every 50 ms).
    fn cancel_requested(&mut self) -> bool;
    /// The current time for the stream index (UTC, RFC 3339).
    fn now(&self) -> String;
    /// Pipe output as it arrives, unredacted, for the operator's screen (spec 9.4: the screen
    /// is not redacted). The default shows nothing.
    fn output(&mut self, _stream: Stream, _bytes: &[u8]) {}
}

/// The per-run hand-off directory; removed with everything in it on drop. A panic that left a
/// tree behind leaves it too: the next start removes it (D128).
pub(crate) struct HandoffDir(PathBuf);

impl Drop for HandoffDir {
    fn drop(&mut self) {
        if std::thread::panicking() && crate::kill::tree_left_behind() {
            return;
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn join_ns(dir: &str, parts: &[&str]) -> String {
    let sep = if dir.contains('\\') && !dir.contains('/') {
        "\\"
    } else {
        "/"
    };
    let mut out = dir.trim_end_matches(['/', '\\']).to_owned();
    for p in parts {
        out.push_str(sep);
        out.push_str(p);
    }
    out
}

/// The UTF-8 byte order mark (D26).
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Writes the step text to its hand-off file, after a byte order mark when the executor's
/// encoding is `utf8-bom` (D26), and reads it back: the bytes on disk must be the bytes written.
/// Returns the directory guard, the script path in the executor's namespace, and the sha256 of
/// the bytes written.
pub(crate) fn write_handoff(spec: &StepSpec) -> Result<(HandoffDir, String, String), String> {
    let file = spec
        .file
        .as_ref()
        .ok_or("file hand-off without [executors.<name>.file]")?;
    let dir = Path::new(&file.console_dir).join(&spec.run_id);
    let name = match spec.parser {
        None => format!("step-{}{}", spec.step_n, file.ext),
        Some(k) => format!("{}-parser-{k}{}", spec.step_n, file.ext),
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let guard = HandoffDir(dir.clone());
    let path = dir.join(&name);
    let mut bytes = Vec::with_capacity(spec.text.len() + 3);
    if file.encoding() == FileEncoding::Utf8Bom {
        bytes.extend_from_slice(&BOM);
    }
    bytes.extend_from_slice(spec.text.as_bytes());
    std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let written = sha256_hex(&bytes);
    let reread = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if sha256_hex(&reread) != written {
        return Err(format!(
            "{}: re-read differs from the approved text",
            path.display()
        ));
    }
    Ok((guard, join_ns(&file.dir, &[&spec.run_id, &name]), written))
}

enum Msg {
    Chunk(Stream, Vec<u8>),
    Eof,
}

fn reader(mut pipe: impl Read + Send + 'static, stream: Stream, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(Msg::Chunk(stream, buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = tx.send(Msg::Eof);
    });
}

/// Runs the step to its end: hand-off, spawn, stream into `streams`, timeout and cancel. The
/// hand-off file is removed on every exit path. Why a step did not run is redacted here, once,
/// for the record, the parser error and the screen alike (D139).
pub fn run_step(spec: &StepSpec, streams: &mut StepStreams, control: &mut dyn Control) -> StepRun {
    let mut run = run(spec, streams, control);
    run.end.redact(streams.rules_mut());
    run
}

fn run(spec: &StepSpec, streams: &mut StepStreams, control: &mut dyn Control) -> StepRun {
    let not_run = |end| StepRun {
        rc: None,
        killed: false,
        end,
        handoff_sha256: None,
    };
    let (guard, script, handoff_sha256) = match spec.handoff {
        Handoff::Stdin => (None, String::new(), None),
        Handoff::File => match write_handoff(spec) {
            Ok((g, s, h)) => (Some(g), s, Some(h)),
            Err(e) => return not_run(End::Handoff(e)),
        },
    };
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.replace("{script}", &script))
        .collect();
    let mut command = Command::new(&spec.program);
    command
        .args(&args)
        .env_clear()
        .envs(spec.env.iter().cloned());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    let stdin = spec.handoff == Handoff::Stdin;
    let (mut tree, pipes) = match Tree::spawn(&mut command, stdin) {
        Ok(t) => t,
        Err(e) => {
            let mut run = not_run(End::Spawn(format!("{}: {e}", spec.program.display())));
            run.handoff_sha256 = handoff_sha256;
            return run;
        }
    };
    let (tx, rx) = mpsc::channel();
    reader(pipes.stdout, Stream::Out, tx.clone());
    reader(pipes.stderr, Stream::Err, tx);
    if let Some(mut input) = pipes.stdin {
        let text = spec.text.clone().into_bytes();
        std::thread::spawn(move || {
            let _ = input.write_all(&text);
        });
    }
    let (killed, end) = pump(&mut tree, &rx, streams, control, spec.timeout);
    let _ = streams.finish(&control.now());
    let status = tree.wait();
    drop(guard);
    let rc = if killed {
        None
    } else {
        status.ok().and_then(|s| s.code())
    };
    StepRun {
        rc,
        killed,
        end,
        handoff_sha256,
    }
}

fn pump(
    tree: &mut Tree,
    rx: &Receiver<Msg>,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    timeout: Option<Duration>,
) -> (bool, End) {
    let deadline = timeout.map(|t| Instant::now() + t);
    let mut open = 2;
    let mut exited = false;
    let mut killed = false;
    let mut end = End::Exited;
    while open > 0 {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Msg::Chunk(stream, bytes)) => {
                control.output(stream, &bytes);
                let _ = streams.chunk(stream, &bytes, &control.now());
            }
            Ok(Msg::Eof) => open -= 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !exited && tree.exited().unwrap_or(false) {
            exited = true;
            // Descendants that keep the pipes open are killed with the tree once the step's
            // own process has exited.
            let _ = tree.kill();
        }
        if exited || killed {
            continue;
        }
        let expired = deadline.is_some_and(|d| Instant::now() >= d);
        let stop = if expired {
            Some(End::Timeout)
        } else if control.cancel_requested() {
            Some(End::Cancelled)
        } else {
            None
        };
        if let Some(why) = stop {
            let _ = tree.kill();
            killed = true;
            end = why;
        }
    }
    (killed, end)
}
