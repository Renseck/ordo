//! What a wait that failed tells about the terminal: whether the console stands still, its console
//! host, or the thread of the test that reads the output (D145).
//!
//! Everything here has a time limit, for a failure must not hang the test program.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::time::{Duration, Instant};

use super::ordo_at;

/// How long the whole text may take. A part that is not ready then is named.
const ALL: Duration = Duration::from_secs(120);

/// How long one program that is asked may take.
const ONE: Duration = Duration::from_secs(20);

/// How long `ordo status` may take to count as an answer.
const STATUS: Duration = Duration::from_secs(5);

/// How much of the output is printed: since the first of the last keys, and before it.
const SINCE: usize = 2000;
const BEFORE: usize = 200;

/// What the thread that reads a terminal's output does.
#[derive(Clone, Debug, Default)]
pub struct Reader {
    /// What it is in, and since when.
    doing: Option<(&'static str, Instant)>,
    /// When it last got bytes, and how many it got in all.
    last: Option<Instant>,
    bytes: usize,
    interrupted: usize,
    /// Why it ended.
    end: Option<String>,
}

/// One terminal of this test program, for the others to look at.
pub struct Watch {
    test: String,
    pid: u32,
    started: Instant,
    typed: Mutex<Option<Instant>>,
    reader: Arc<Mutex<Reader>>,
}

/// Every terminal that this test program opened and still holds.
static ALL_OF_THEM: Mutex<Vec<Weak<Watch>>> = Mutex::new(Vec::new());

/// The lock, also after a panic of another holder.
fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The lock when it is free within `limit`.
pub fn held_within<T>(of: &Mutex<T>, limit: Duration) -> Option<MutexGuard<'_, T>> {
    let until = Instant::now() + limit;
    loop {
        match of.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() > until => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

impl Watch {
    /// Watches the terminal of process `pid`, for as long as the result lives.
    pub fn new(pid: u32, reader: Arc<Mutex<Reader>>) -> Arc<Watch> {
        let thread = std::thread::current();
        let watch = Arc::new(Watch {
            test: thread.name().unwrap_or("?").to_owned(),
            pid,
            started: Instant::now(),
            typed: Mutex::new(None),
            reader,
        });
        let mut all = held(&ALL_OF_THEM);
        all.retain(|w| w.strong_count() > 0);
        all.push(Arc::downgrade(&watch));
        watch
    }

    /// Something was typed.
    pub fn types(&self) {
        *held(&self.typed) = Some(Instant::now());
    }
}

/// What the thread is called that reads the terminal of process `pid`: `threads.ps1` finds it so.
pub fn reader_of(pid: u32) -> String {
    format!("reader of {pid}")
}

/// Reads all of `from` and gives it to `got`. An interrupted read is no end (`Interrupted`); 0
/// bytes and every other error are.
pub fn read_all(mut from: impl Read, state: &Mutex<Reader>, mut got: impl FnMut(&[u8])) {
    let mut buf = [0u8; 4096];
    let doing = |what| held(state).doing = Some((what, Instant::now()));
    loop {
        doing("in the read");
        let end = match from.read(&mut buf) {
            Ok(0) => "0 bytes".to_owned(),
            Ok(n) => {
                {
                    let mut state = held(state);
                    state.last = Some(Instant::now());
                    state.bytes += n;
                }
                doing("waiting for the buffer's lock, or in it");
                got(&buf[..n]);
                continue;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                held(state).interrupted += 1;
                continue;
            }
            Err(e) => format!("{:?}, OS code {:?}: {e}", e.kind(), e.raw_os_error()),
        };
        held(state).end = Some(end);
        return;
    }
}

fn ago(at: Option<Instant>) -> String {
    at.map_or("never".to_owned(), |at| {
        format!("{:.1} s ago", at.elapsed().as_secs_f64())
    })
}

/// The reader in one line; `lives` is whether its thread does.
fn reader(state: &Reader, lives: bool) -> String {
    let doing = match state.doing {
        Some((what, since)) => format!("{what} since {:.1} s", since.elapsed().as_secs_f64()),
        None => "not started".to_owned(),
    };
    format!(
        "thread {}; {}; last bytes {}, {} in all; {} interrupted reads",
        if lives { "lives" } else { "IS GONE" },
        match &state.end {
            Some(end) => format!("ENDED by {end}"),
            None => doing,
        },
        ago(state.last),
        state.bytes,
        state.interrupted,
    )
}

/// The other terminals of this test program that still run.
fn others(own: &Arc<Watch>) -> String {
    let Some(all) = held_within(&ALL_OF_THEM, Duration::from_secs(2)) else {
        return "the list of them is locked".to_owned();
    };
    let all: Vec<_> = all.iter().filter_map(Weak::upgrade).collect();
    let lines: Vec<String> = all
        .iter()
        .filter(|w| !Arc::ptr_eq(w, own))
        .map(|w| {
            let state = held(&w.reader).clone();
            let fresh = state.last.is_some_and(|l| l.elapsed().as_secs() < 5);
            format!(
                "{}: process {} of {}, open for {:.1} s: last bytes {}, {}; last typed {}",
                if fresh { "GOT BYTES" } else { "quiet" },
                w.pid,
                w.test,
                w.started.elapsed().as_secs_f64(),
                ago(state.last),
                state.end.map_or("reader lives".to_owned(), |e| format!(
                    "reader ended by {e}"
                )),
                ago(*held(&w.typed)),
            )
        })
        .collect();
    match lines.is_empty() {
        true => "there are none".to_owned(),
        false => lines.join("\n"),
    }
}

/// Runs `command` for `limit` at most, then kills it: how it ended and what it wrote.
pub fn asked(mut command: Command, limit: Duration) -> (String, String) {
    let start = Instant::now();
    let streams = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match streams {
        Ok(child) => child,
        Err(e) => return (format!("did not start: {e}"), String::new()),
    };
    let (tx, rx) = channel::<String>();
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|p| Box::new(p) as _),
        child.stderr.take().map(|p| Box::new(p) as _),
    ];
    for pipe in pipes.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = { pipe }.read_to_end(&mut text);
            let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
        });
    }
    drop(tx);
    let end = loop {
        match child.try_wait() {
            Ok(Some(status)) => break format!("ended with {status}"),
            Err(e) => break format!("cannot be looked at: {e}"),
            Ok(None) if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                break format!("NO ANSWER within {} s, killed", limit.as_secs());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let took = start.elapsed().as_secs_f64();
    // A child of it can hold its streams, so what is there after a second is all that is told.
    let text: Vec<String> = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(1)).ok())
        .take(2)
        .collect();
    (format!("{end} after {took:.1} s"), text.concat())
}

/// `threads.ps1` for process `pid`.
pub fn threads(pid: u32, more: &[&str]) -> (String, String) {
    if !cfg!(windows) {
        return ("not looked at on this system".to_owned(), String::new());
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/threads.ps1");
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File", script, "-Id"])
        .arg(pid.to_string())
        .args(more);
    asked(command, ONE)
}

/// Temporary: what waits in the console's input buffer (`deaf.ps1`).
fn waiting(pid: u32, log: &std::path::Path) -> String {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/deaf.ps1");
    let mut command = Command::new("pwsh");
    command
        .args(["-NoProfile", "-NonInteractive", "-File", script, "-Id"])
        .arg(pid.to_string())
        .arg("-Log")
        .arg(log);
    let (end, text) = asked(command, Duration::from_secs(40));
    let all = std::fs::read_to_string(log).unwrap_or_default();
    let all: Vec<&str> = all.lines().collect();
    let last = all[all.len().saturating_sub(60)..].join("\n    ");
    format!(
        "{end}\n{text}\n-- ordo's own log, {} events:\n    {last}",
        all.len()
    )
}

/// The bytes since `from`, escaped, with some before them.
fn bytes(all: &[u8], from: usize) -> String {
    let (before, since) = all.split_at(from.min(all.len()));
    let before = &before[before.len().saturating_sub(BEFORE)..];
    // The end tells whether a drawing was cut off.
    let left_out = since.len().saturating_sub(SINCE);
    let omitted = match left_out {
        0 => String::new(),
        n => format!("({n} bytes left out here)\n"),
    };
    format!(
        "{}\n-- since the first of the last keys, {} bytes:\n{omitted}{}",
        before.escape_ascii(),
        since.len(),
        since[left_out..].escape_ascii(),
    )
}

/// What is told about one terminal.
pub struct Stall {
    pub watch: Arc<Watch>,
    /// Whether the thread of its reader lives.
    pub lives: bool,
    /// The output; `None` when the reader kept the lock.
    pub output: Option<Vec<u8>>,
    /// Where the output was at the first of the last keys.
    pub from: usize,
    /// The fixture's root, for `ordo status`.
    pub root: PathBuf,
}

impl Stall {
    /// The text, within [`ALL`] whatever stands still.
    pub fn told(self) -> String {
        type Part = Box<dyn FnOnce() -> String + Send>;
        let Stall {
            watch,
            lives,
            output,
            from,
            root,
        } = self;
        let (pid, own) = (watch.pid, watch.clone());
        let log = root.join(format!("events-{pid}.log"));
        let parts: [(&str, Part); 5] = [
            (
                "the bytes before the first of the last keys",
                Box::new(move || match output {
                    Some(all) => bytes(&all, from),
                    None => "THE BUFFER'S LOCK WAS NOT FREE".to_owned(),
                }),
            ),
            (
                "the reader",
                Box::new(move || reader(&held(&own.reader).clone(), lives)),
            ),
            (
                "the threads",
                Box::new(move || {
                    let test = std::process::id().to_string();
                    let reads = reader_of(pid);
                    let more = ["-Test", &test, "-Reader", &reads];
                    let (end, text) = threads(pid, &more);
                    // After them: it takes part in the console.
                    format!("{end}\n{text}\n-- its input buffer: {}", waiting(pid, &log))
                }),
            ),
            (
                "ordo status in another process",
                Box::new(move || {
                    let (end, text) = asked(ordo_at(&root, &["status"]), STATUS);
                    format!("{end}\n{text}")
                }),
            ),
            (
                "the other terminals of this test program",
                Box::new(move || others(&watch)),
            ),
        ];
        let until = Instant::now() + ALL;
        let waits = parts.map(|(name, part)| {
            let (tx, rx) = channel();
            std::thread::spawn(move || tx.send(part()));
            (name, rx)
        });
        let told = waits.map(|(name, rx)| {
            let left = until.saturating_duration_since(Instant::now());
            let text = rx
                .recv_timeout(left)
                .unwrap_or_else(|_| format!("NOT TOLD within {} s", ALL.as_secs()));
            format!("== {name}:\n{}\n", text.trim_end())
        });
        told.concat()
    }
}
