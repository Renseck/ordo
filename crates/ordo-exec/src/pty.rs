//! Running a `tty = true` step in a pseudo-terminal (spec section 9.2): portable-pty, ConPTY on
//! Windows and a Unix PTY on Linux, 32767 columns (V2), one merged stream, and passthrough to
//! the operator's terminal when the step is in the foreground.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use ordo_model::Handoff;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::kill::{Adopted, Reserved};
use crate::process::{Control, End, StepRun, StepSpec, write_handoff};
use crate::stream::{StepStreams, Stream};

/// The PTY's width: wide enough that ConPTY does not wrap a gate line (V2).
pub const COLUMNS: u16 = 32767;

/// The PTY's height.
pub const ROWS: u16 = 50;

/// The cursor position query. ConPTY sends one at start-up and the child does not start until
/// it is answered (V28); ordo answers every one itself (D22).
const DSR: &[u8] = b"\x1b[6n";

/// ordo's answer to [`DSR`]: row 1, column 1.
const DSR_ANSWER: &[u8] = b"\x1b[1;1R";

/// Which PTY the stream came from, for the record.
pub fn kind() -> &'static str {
    if cfg!(windows) { "conpty" } else { "unix-pty" }
}

/// The operator's terminal while a tty step is in the foreground. The operator client owns raw
/// mode and the keystroke reader; keystrokes go to the PTY and are never written anywhere else
/// (hard rule 7).
pub trait Screen {
    /// Shows PTY output on the operator's terminal, unredacted (spec 9.4).
    fn show(&mut self, bytes: &[u8]);
    /// Keystrokes typed since the last call, if any.
    fn keys(&mut self) -> Option<Vec<u8>>;
    /// Whether the operator asked to cancel the run from passthrough (D24).
    fn cancel_requested(&mut self) -> bool {
        false
    }
}

/// Finds every cursor position query in the PTY output, also one split across chunks (D22).
/// ordo answers each with a fixed position and never forwards it to the operator's terminal:
/// a forwarded query would make the real terminal type a second answer into the PTY. The raw
/// record keeps the query; the normaliser strips it.
#[derive(Debug, Default)]
struct Queries {
    held: Vec<u8>,
}

impl Queries {
    /// The bytes for the screen, and how many queries `bytes` completed. A trailing prefix of a
    /// query is held back until the next chunk decides it.
    fn scan(&mut self, bytes: &[u8]) -> (Vec<u8>, usize) {
        let mut data = std::mem::take(&mut self.held);
        data.extend_from_slice(bytes);
        let mut out = Vec::with_capacity(data.len());
        let mut found = 0;
        let mut i = 0;
        while i < data.len() {
            if data[i..].starts_with(DSR) {
                found += 1;
                i += DSR.len();
                continue;
            }
            if DSR.starts_with(&data[i..]) {
                self.held = data[i..].to_vec();
                break;
            }
            out.push(data[i]);
            i += 1;
        }
        (out, found)
    }

    /// What is still held back, at end of stream.
    fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

enum Msg {
    Chunk(Vec<u8>),
    Eof,
}

fn reader(mut pipe: Box<dyn Read + Send>, tx: mpsc::Sender<Msg>) {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Read on when nobody listens (a panic): on Windows closing the
                    // pseudo-terminal waits until its output is read.
                    let _ = tx.send(Msg::Chunk(buf[..n].to_vec()));
                }
            }
        }
        let _ = tx.send(Msg::Eof);
    });
}

/// The live PTY: master, writer and the adopted tree.
struct Live {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    tree: Adopted,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

impl Live {
    /// Closes the pseudo-terminal so the reader sees end of file.
    fn close(&mut self) {
        self.writer = None;
        self.master = None;
    }
}

/// The step's end already released the tree and reaped the child; on a panic both happen here,
/// the tree first.
impl Drop for Live {
    fn drop(&mut self) {
        if self.tree.released() {
            return;
        }
        let _ = self.tree.kill();
        self.close();
        if self.tree.settle() {
            self.tree.release();
            let _ = self.child.wait();
        }
    }
}

/// Runs a tty step: file hand-off only (spec 6.3), the PTY sized [`COLUMNS`] x [`ROWS`], the
/// merged output streamed into `streams` as [`Stream::Pty`] and, with `screen`, shown on the
/// operator's terminal with keystrokes copied back. The hand-off file is removed on every exit
/// path. Why a step did not run is redacted, as in [`crate::process::run_step`].
pub fn run_pty_step(
    spec: &StepSpec,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    screen: Option<&mut dyn Screen>,
) -> StepRun {
    let mut run = run(spec, streams, control, screen);
    run.end.redact(streams.rules_mut());
    run
}

fn run(
    spec: &StepSpec,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    mut screen: Option<&mut dyn Screen>,
) -> StepRun {
    let not_run = |end, hash| StepRun {
        rc: None,
        killed: false,
        end,
        handoff_sha256: hash,
    };
    if spec.handoff != Handoff::File {
        return not_run(
            End::Handoff("tty steps need the file hand-off".into()),
            None,
        );
    }
    let (guard, script, hash) = match write_handoff(spec) {
        Ok(h) => h,
        Err(e) => return not_run(End::Handoff(e), None),
    };
    let (mut live, rx) = match spawn(spec, &script) {
        Ok(l) => l,
        Err(e) => return not_run(End::Spawn(e), Some(hash)),
    };
    let (killed, end) = pump(&mut live, &rx, streams, control, &mut screen, spec.timeout);
    let _ = streams.finish(&control.now());
    live.tree.release();
    let status = live.child.wait();
    drop(guard);
    let rc = match status {
        Ok(s) if !killed && s.signal().is_none() => i32::try_from(s.exit_code()).ok(),
        _ => None,
    };
    StepRun {
        rc,
        killed,
        end,
        handoff_sha256: Some(hash),
    }
}

fn spawn(spec: &StepSpec, script: &str) -> Result<(Live, Receiver<Msg>), String> {
    let size = PtySize {
        rows: ROWS,
        cols: COLUMNS,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system()
        .openpty(size)
        .map_err(|e| format!("pty: {e}"))?;
    let mut command = CommandBuilder::new(&spec.program);
    command.env_clear();
    for arg in &spec.args {
        command.arg(arg.replace("{script}", script));
    }
    for (k, v) in &spec.env {
        command.env(k, v);
    }
    if let Some(cwd) = &spec.cwd {
        command.cwd(cwd);
    }
    let read = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("pty: {e}"))?;
    let writer = pair.master.take_writer().map_err(|e| format!("pty: {e}"))?;
    // Taken before the spawn: without it nothing runs (D130).
    let reserved = Reserved::new().map_err(|e| format!("process tree: {e}"))?;
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("{}: {}", spec.program.display(), os_error(&e.to_string())))?;
    drop(pair.slave);
    let Some(pid) = child.process_id() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("pty: the child has no process id".into());
    };
    let tree = match reserved.adopt(pid) {
        Ok(t) => t,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("process tree: {e}"));
        }
    };
    // D125: what the child started before it was in its job joins it now.
    #[cfg(windows)]
    if let Err(e) = crate::descendants::join(&tree, pid) {
        let _ = tree.kill();
        let _ = child.wait();
        return Err(format!("process tree: the child's early descendants: {e}"));
    }
    let (tx, rx) = mpsc::channel();
    reader(read, tx);
    let live = Live {
        master: Some(pair.master),
        writer: Some(writer),
        tree,
        child,
    };
    Ok((live, rx))
}

/// The operating system's part of portable-pty's spawn error. On Windows it stands behind the
/// whole command line, whose arguments may hold a value (D139).
fn os_error(text: &str) -> &str {
    if !text.starts_with("CreateProcessW") {
        return text;
    }
    text.rsplit_once("` failed: ")
        .map_or("CreateProcessW failed", |(_, why)| why)
}

/// Answers `count` cursor position queries.
fn answer(live: &mut Live, count: usize) {
    let Some(w) = live.writer.as_mut() else {
        return;
    };
    for _ in 0..count {
        let _ = w.write_all(DSR_ANSWER);
    }
    let _ = w.flush();
}

fn pump(
    live: &mut Live,
    rx: &Receiver<Msg>,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    screen: &mut Option<&mut dyn Screen>,
    timeout: Option<Duration>,
) -> (bool, End) {
    let deadline = timeout.map(|t| Instant::now() + t);
    let mut queries = Queries::default();
    let mut ended = false;
    let mut killed = false;
    let mut end = End::Exited;
    loop {
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Msg::Chunk(bytes)) => {
                let _ = streams.chunk(Stream::Pty, &bytes, &control.now());
                let (shown, count) = queries.scan(&bytes);
                answer(live, count);
                if let Some(s) = screen.as_mut() {
                    s.show(&shown);
                }
            }
            Ok(Msg::Eof) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(s) = screen.as_mut() {
                    s.show(&queries.rest());
                }
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if ended {
            continue;
        }
        if let (Some(s), Some(w)) = (screen.as_mut(), live.writer.as_mut())
            && let Some(keys) = s.keys()
        {
            let _ = w.write_all(&keys);
            let _ = w.flush();
        }
        let stop = if live.tree.exited().unwrap_or(false) {
            Some(None)
        } else if deadline.is_some_and(|d| Instant::now() >= d) {
            Some(Some(End::Timeout))
        } else if control.cancel_requested()
            || screen.as_mut().is_some_and(|s| s.cancel_requested())
        {
            Some(Some(End::Cancelled))
        } else {
            None
        };
        let Some(why) = stop else { continue };
        // The step's own process exited, or ordo stops it: the tree goes (descendants would
        // keep the PTY open) and the PTY closes so the reader drains and ends.
        let _ = live.tree.kill();
        if let Some(why) = why {
            killed = true;
            end = why;
        }
        live.close();
        ended = true;
    }
    (killed, end)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use ordo_model::Handoff;
    use ordo_model::project::FileHandoff;

    use super::{DSR, Queries, Screen, run_pty_step};
    use crate::env::child_env;
    use crate::normalise::normalise;
    use crate::process::{Control, End, StepSpec};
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

    /// Types `keys` once the program has shown `prompt`; collects what the screen showed.
    struct Typist {
        prompt: &'static str,
        keys: Option<Vec<u8>>,
        shown: Vec<u8>,
    }

    impl Screen for Typist {
        fn show(&mut self, bytes: &[u8]) {
            self.shown.extend_from_slice(bytes);
        }
        fn keys(&mut self) -> Option<Vec<u8>> {
            let ready = String::from_utf8_lossy(&self.shown).contains(self.prompt);
            if ready { self.keys.take() } else { None }
        }
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ordo-pty-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn spec(sh: &Path, dir: &Path, text: &str) -> StepSpec {
        let lookup = |k: &str| std::env::var(k).ok();
        let console = dir.join("handoff").to_string_lossy().into_owned();
        StepSpec {
            program: sh.to_path_buf(),
            args: vec!["{script}".into()],
            handoff: Handoff::File,
            file: Some(FileHandoff {
                dir: console.replace('\\', "/"),
                console_dir: console,
                ext: ".sh".into(),
                encoding: None,
            }),
            run_id: "r-pty".into(),
            step_n: 1,
            parser: None,
            env: child_env(None, &lookup),
            cwd: None,
            text: text.into(),
            timeout: Some(Duration::from_secs(30)),
        }
    }

    fn lines(dir: &Path) -> Vec<String> {
        let raw = std::fs::read(dir.join("step").join("out.raw")).unwrap_or_default();
        normalise(&raw).lines
    }

    #[test]
    fn a_failed_spawn_names_the_program_and_the_os_error_but_no_argument_d139() {
        let dir = temp("spawn");
        let mut s = spec(&dir.join("absent").join("sh"), &dir, "");
        s.args.insert(0, "--key=val-abc".into());
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&s, &mut streams, &mut Never, None);
        let End::Spawn(why) = run.end else {
            panic!("{:?}", run.end);
        };
        assert!(!why.contains("val-abc"), "{why}");
        assert!(why.starts_with(&s.program.display().to_string()), "{why}");
        // Windows: file or path not found (os error 2 or 3).
        let os = if cfg!(windows) {
            "os error"
        } else {
            "No such file or directory"
        };
        assert!(why.contains(os), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tty_step_streams_one_merged_unwrapped_stream_and_its_rc() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let dir = temp("merged");
        let long = "7".repeat(40_000);
        let text = format!("echo '::gate n v={long}'\necho err >&2\nexit 3\n");
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&spec(&sh, &dir, &text), &mut streams, &mut Never, None);
        assert_eq!((run.rc, run.killed, run.end), (Some(3), false, End::Exited));
        let lines = lines(&dir);
        assert!(
            lines.contains(&format!("::gate n v={long}")),
            "{:?}",
            lines.iter().map(|l| l.len()).collect::<Vec<_>>()
        );
        assert!(lines.contains(&"err".to_owned()), "{lines:?}");
        assert!(!dir.join("handoff").join("r-pty").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn passthrough_sends_keystrokes_to_the_pty_and_never_to_the_record() {
        let Some(sh) = shells::for_test(Shell::Bash) else {
            return;
        };
        let dir = temp("typed");
        // Echo goes off before the prompt: the line discipline echoes keys typed before `read -s`
        // starts. What a program echoes is its own business (hard rule 7); this proves only that
        // ordo writes no keystroke itself. Git for Windows' `stty` needs `/usr/bin` on PATH.
        let text = concat!(
            "PATH=/usr/bin:/bin:$PATH\n",
            "stty -echo || exit 9\n",
            "printf 'password: '\n",
            "IFS= read -r pw\n",
            "stty echo\n",
            "echo\n",
            "echo \"len=${#pw}\"\n",
        );
        let mut s = spec(&sh, &dir, text);
        s.args = vec!["--noprofile".into(), "--norc".into(), "{script}".into()];
        let mut typist = Typist {
            prompt: "password:",
            keys: Some(b"hunter2-typed\r".to_vec()),
            shown: Vec::new(),
        };
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&s, &mut streams, &mut Never, Some(&mut typist));
        assert_eq!(
            run.rc,
            Some(0),
            "{:?}",
            String::from_utf8_lossy(&typist.shown)
        );
        let raw = std::fs::read(dir.join("step").join("out.raw")).unwrap_or_default();
        let raw = String::from_utf8_lossy(&raw);
        assert!(raw.contains("len=13"), "{raw:?}");
        assert!(!raw.contains("hunter2"), "{raw:?}");
        assert!(!String::from_utf8_lossy(&typist.shown).contains("\x1b[6n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_cursor_query_is_found_also_split_across_chunks() {
        let mut q = Queries::default();
        assert_eq!(q.scan(b"a\x1b[6nb\x1b["), (b"ab".to_vec(), 1));
        assert_eq!(q.scan(b"6nc\x1b[6n"), (b"c".to_vec(), 2));
        assert_eq!(q.scan(b"\x1b[31mred\x1b"), (b"\x1b[31mred".to_vec(), 0));
        assert_eq!(q.rest(), b"\x1b".to_vec());
        assert_eq!(q.scan(DSR), (Vec::new(), 1));
    }

    #[test]
    fn a_program_s_own_cursor_query_is_answered_and_kept_off_the_screen() {
        let Some(sh) = shells::for_test(Shell::Bash) else {
            return;
        };
        let dir = temp("dsr");
        let text = "printf 'ask\\033[6n'\nIFS= read -rs -d R pos\necho \"got=${#pos}\"\n";
        let mut s = spec(&sh, &dir, text);
        s.args = vec!["--noprofile".into(), "--norc".into(), "{script}".into()];
        let mut typist = Typist {
            prompt: "\u{0}",
            keys: None,
            shown: Vec::new(),
        };
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&s, &mut streams, &mut Never, Some(&mut typist));
        let shown = String::from_utf8_lossy(&typist.shown).into_owned();
        assert_eq!(run.rc, Some(0), "{shown:?}");
        assert!(shown.contains("got=5"), "{shown:?}");
        assert!(!shown.contains("\x1b[6n"), "{shown:?}");
        let raw = std::fs::read(dir.join("step").join("out.raw")).unwrap_or_default();
        assert!(raw.windows(DSR.len()).filter(|w| *w == DSR).count() >= 1);
        assert!(!lines(&dir).iter().any(|l| l.contains('\x1b')));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_timeout_kills_the_tty_step() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let dir = temp("timeout");
        let mut s = spec(
            &sh,
            &dir,
            "PATH=/usr/bin:/bin:$PATH\necho start\nsleep 30\n",
        );
        s.timeout = Some(Duration::from_millis(800));
        let started = std::time::Instant::now();
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&s, &mut streams, &mut Never, None);
        assert_eq!((run.rc, run.killed, run.end), (None, true, End::Timeout));
        assert!(started.elapsed() < Duration::from_secs(15));
        assert!(!dir.join("handoff").join("r-pty").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Collects the screen; shares what it saw with [`CancelOnGrandchild`].
    struct Watcher(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

    impl Screen for Watcher {
        fn show(&mut self, bytes: &[u8]) {
            self.0.borrow_mut().extend_from_slice(bytes);
        }
        fn keys(&mut self) -> Option<Vec<u8>> {
            None
        }
    }

    struct CancelOnGrandchild(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

    impl Control for CancelOnGrandchild {
        fn cancel_requested(&mut self) -> bool {
            crate::kill::grandchild_pid(&self.0.borrow()).is_some()
        }
        fn now(&self) -> String {
            "t".into()
        }
    }

    #[test]
    fn a_cancel_kills_a_grandchild_of_a_tty_step() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let dir = temp("grandchild");
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut screen = Watcher(seen.clone());
        let mut control = CancelOnGrandchild(seen.clone());
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let s = spec(&sh, &dir, crate::kill::GRANDCHILD);
        let run = run_pty_step(&s, &mut streams, &mut control, Some(&mut screen));
        let shown = String::from_utf8_lossy(&seen.borrow()).into_owned();
        assert_eq!((run.killed, run.end), (true, End::Cancelled), "{shown:?}");
        let pid =
            crate::kill::grandchild_pid(&seen.borrow()).unwrap_or_else(|| panic!("{shown:?}"));
        assert!(
            crate::kill::gone(pid),
            "grandchild {pid} survived the cancel"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Panics where [`CancelOnGrandchild`] cancels.
    struct PanicOnGrandchild(CancelOnGrandchild);

    impl Control for PanicOnGrandchild {
        fn cancel_requested(&mut self) -> bool {
            assert!(!self.0.cancel_requested(), "on purpose");
            false
        }
        fn now(&self) -> String {
            "t".into()
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_panic_leaves_no_process_and_no_handoff_file_of_a_tty_step_d128() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let dir = temp("panic");
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut screen = Watcher(seen.clone());
        let mut control = PanicOnGrandchild(CancelOnGrandchild(seen.clone()));
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let s = spec(&sh, &dir, crate::kill::GRANDCHILD);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_pty_step(&s, &mut streams, &mut control, Some(&mut screen));
        }));
        assert!(ran.is_err());
        let shown = String::from_utf8_lossy(&seen.borrow()).into_owned();
        let pid =
            crate::kill::grandchild_pid(&seen.borrow()).unwrap_or_else(|| panic!("{shown:?}"));
        assert!(!crate::kill::alive(pid));
        assert!(!crate::tree_left_behind());
        assert!(!dir.join("handoff").join("r-pty").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tty_step_with_the_stdin_handoff_is_refused() {
        let dir = temp("stdin");
        let mut s = spec(Path::new("sh"), &dir, "");
        s.handoff = Handoff::Stdin;
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let run = run_pty_step(&s, &mut streams, &mut Never, None);
        assert!(matches!(run.end, End::Handoff(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
