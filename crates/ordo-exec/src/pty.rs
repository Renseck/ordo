//! Running a `tty = true` step in a pseudo-terminal (spec section 9.2): portable-pty, ConPTY on
//! Windows and a Unix PTY on Linux, 32767 columns (V2), one merged stream, and passthrough to
//! the operator's terminal when the step is in the foreground.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use ordo_model::Handoff;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::kill::{Adopted, Reserved};
use crate::process::{Control, End, StepRun, StepSpec, write_handoff};
use crate::stream::{StepStreams, Stream};
use crate::tail::{self, Feed, LIMIT, Queue};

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

/// The writing end of the pseudo-terminal.
type Writer = Box<dyn Write + Send>;

/// Reads the terminal to its end on a thread of its own, also when nobody listens any more: on
/// Windows closing the pseudo-terminal can wait until its output is read. `kept` is dropped after
/// that end, with the writer that [`Live::close`] put into it.
fn reader(mut pipe: Box<dyn Read + Send>, feed: Feed, kept: Receiver<Writer>) {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 8192];
        while let Ok(n @ 1..) = pipe.read(&mut buf) {
            let _ = feed.chunk(&buf[..n]);
        }
        feed.end();
        drop(kept);
    });
}

/// The live PTY: master, writer and the adopted tree.
struct Live {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Writer>,
    keep: Sender<Writer>,
    tree: Adopted,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

impl Live {
    /// Closes the pseudo-terminal so the reader sees end of file. On Unix the reader sees it once
    /// no process has the terminal open, and the writer goes to the reader's thread: dropped, it
    /// types a newline and an end of file, which a process outside the tree that still has the
    /// terminal would read and the terminal would echo into the record (D147).
    fn close(&mut self) {
        let writer = self.writer.take();
        if cfg!(unix)
            && let Some(writer) = writer
        {
            let _ = self.keep.send(writer);
        }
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
    let mut run = run(spec, streams, control, screen, LIMIT);
    run.end.redact(streams.rules_mut());
    run
}

fn run(
    spec: &StepSpec,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    mut screen: Option<&mut dyn Screen>,
    limit: Duration,
) -> StepRun {
    if spec.handoff != Handoff::File {
        let why = End::Handoff("tty steps need the file hand-off".into());
        return StepRun::not_run(why, None);
    }
    let (guard, script, hash) = match write_handoff(spec) {
        Ok(h) => h,
        Err(e) => return StepRun::not_run(End::Handoff(e), None),
    };
    let (mut live, mut queue) = match spawn(spec, &script) {
        Ok(l) => l,
        Err(e) => return StepRun::not_run(End::Spawn(e), Some(hash)),
    };
    let mut queries = Queries::default();
    let end = pump(
        &mut live,
        &mut queue,
        &mut queries,
        streams,
        control,
        &mut screen,
        spec.timeout,
    );
    // The tree goes, for descendants would keep the PTY open, and the PTY closes, so the reader
    // drains and ends.
    let _ = live.tree.kill();
    live.close();
    let left_open = queue.ended(limit).drain(|_, bytes| {
        take(
            bytes,
            &mut live,
            &mut queries,
            streams,
            control,
            &mut screen,
        );
    });
    if let Some(s) = screen.as_mut() {
        s.show(&queries.rest());
    }
    let _ = streams.finish(&control.now());
    live.tree.release();
    // No limit, as for a pipe step.
    let status = live.child.wait();
    drop(guard);
    let killed = end != End::Exited;
    let rc = match status {
        Ok(s) if !killed && s.signal().is_none() => i32::try_from(s.exit_code()).ok(),
        _ => None,
    };
    StepRun {
        rc,
        killed,
        end,
        handoff_sha256: Some(hash),
        left_open,
    }
}

fn spawn(spec: &StepSpec, script: &str) -> Result<(Live, Queue), String> {
    // Before portable-pty looks for a `conpty.dll` by its name (D190).
    #[cfg(windows)]
    crate::libraries::system_only()
        .map_err(|e| format!("pty: libraries cannot be limited to the system folder: {e}"))?;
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
    let (queue, [feed]) = Queue::new([Stream::Pty]);
    let (keep, kept) = mpsc::channel();
    reader(read, feed, kept);
    let live = Live {
        master: Some(pair.master),
        writer: Some(writer),
        keep,
        tree,
        child,
    };
    Ok((live, queue))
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

/// Stores a chunk, answers its cursor queries and shows the rest.
fn take(
    bytes: &[u8],
    live: &mut Live,
    queries: &mut Queries,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    screen: &mut Option<&mut dyn Screen>,
) {
    let _ = streams.chunk(Stream::Pty, bytes, &control.now());
    let (shown, count) = queries.scan(bytes);
    answer(live, count);
    if let Some(s) = screen.as_mut() {
        s.show(&shown);
    }
}

/// Streams until the step's own process has ended or ordo is to stop it.
fn pump(
    live: &mut Live,
    queue: &mut Queue,
    queries: &mut Queries,
    streams: &mut StepStreams,
    control: &mut dyn Control,
    screen: &mut Option<&mut dyn Screen>,
    timeout: Option<Duration>,
) -> End {
    let deadline = timeout.map(|t| Instant::now() + t);
    loop {
        if let Some((_, bytes)) = queue.look(Duration::from_millis(20)) {
            take(&bytes, live, queries, streams, control, screen);
        }
        if let (Some(s), Some(w)) = (screen.as_mut(), live.writer.as_mut())
            && let Some(keys) = s.keys()
        {
            let _ = w.write_all(&keys);
            let _ = w.flush();
        }
        if tail::over(live.tree.exited(), queue.closed()) {
            return End::Exited;
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return End::Timeout;
        }
        if control.cancel_requested() || screen.as_mut().is_some_and(|s| s.cancel_requested()) {
            return End::Cancelled;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use ordo_model::Handoff;
    use ordo_model::project::FileHandoff;

    use super::{DSR, Queries, Screen, run_pty_step};
    use crate::env::child_env;
    use crate::normalise::{Reading, read};
    #[cfg(target_os = "linux")]
    use crate::process::StepRun;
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
        read(&raw, Reading::Terminal).lines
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

    #[derive(Default)]
    struct CancelOnGrandchild {
        shown: std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
        grandchild: crate::kill::Grandchild,
    }

    impl Control for CancelOnGrandchild {
        fn cancel_requested(&mut self) -> bool {
            self.grandchild.seen(&self.shown.borrow())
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
        let mut control = CancelOnGrandchild::default();
        let mut screen = Watcher(control.shown.clone());
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let s = spec(&sh, &dir, crate::kill::GRANDCHILD);
        let run = run_pty_step(&s, &mut streams, &mut control, Some(&mut screen));
        let pid = control.grandchild.lived(&control.shown.borrow());
        assert_eq!((run.killed, run.end), (true, End::Cancelled));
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
        let mut control = PanicOnGrandchild(CancelOnGrandchild::default());
        let mut screen = Watcher(control.0.shown.clone());
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let s = spec(&sh, &dir, crate::kill::GRANDCHILD);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_pty_step(&s, &mut streams, &mut control, Some(&mut screen));
        }));
        let pid = control.0.grandchild.lived(&control.0.shown.borrow());
        assert!(ran.is_err());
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

    /// Starts a process that has a session of its own and the step's terminal, and tells its pid.
    /// It is outside the step's process group, so the kill at the step's end does not find it.
    #[cfg(target_os = "linux")]
    fn outside(dir: &Path, does: &str) -> String {
        let pid = dir.join("outside.pid");
        let pid = pid.display();
        format!(
            "setsid sh -c 'echo $$ > \"{pid}\"; {does}' &\n\
             while [ ! -s '{pid}' ]; do :; done\necho step\nexit 3\n"
        )
    }

    #[cfg(target_os = "linux")]
    fn run_linux(tag: &str, does: &str, limit: Duration) -> (StepRun, u32, Vec<u8>) {
        let sh = shells::for_test(Shell::Sh).unwrap_or_else(|| panic!("no sh"));
        let dir = temp(tag);
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let mut s = spec(&sh, &dir, &outside(&dir, does));
        s.env.push(("PATH".into(), "/usr/bin:/bin".into()));
        let run = super::run(&s, &mut streams, &mut Never, None, limit);
        let pid = std::fs::read_to_string(dir.join("outside.pid")).unwrap_or_default();
        let raw = std::fs::read(dir.join("step").join("out.raw")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (run, pid.trim().parse().unwrap_or_default(), raw)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tty_step_stores_what_an_outside_process_says_within_the_limit_d147() {
        let (run, _, raw) = run_linux("held", "sleep 1; echo late", Duration::from_secs(30));
        assert_eq!((run.rc, run.left_open), (Some(3), None));
        // The terminal of the step types no newline of its own into it.
        assert_eq!(String::from_utf8_lossy(&raw), "step\r\nlate\r\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tty_step_ends_though_an_outside_process_keeps_the_terminal_d147() {
        let does = "while :; do sleep 1; done";
        let (run, pid, raw) = run_linux("kept", does, Duration::from_secs(1));
        assert!(crate::kill::alive(pid), "it held the terminal to the end");
        let kill = format!("kill -9 {pid}");
        let _ = std::process::Command::new("sh")
            .args(["-c", &kill])
            .status();
        assert_eq!((run.rc, run.killed, run.end), (Some(3), false, End::Exited));
        let why = run.left_open.unwrap_or_default();
        assert!(
            why.starts_with("the terminal still open 1 s after"),
            "{why}"
        );
        assert_eq!(String::from_utf8_lossy(&raw), "step\r\n");
    }

    /// V48: a process outside the step's tree attaches itself to the step's pseudo-terminal, as
    /// any program can by the pid of one that has it, and does not go when the console closes.
    #[cfg(windows)]
    #[test]
    fn a_tty_step_ends_though_an_outside_process_has_its_console_d147() {
        let (Some(sh), Some(pwsh)) = (shells::for_test(Shell::Sh), shells::for_test(Shell::Pwsh))
        else {
            return;
        };
        let dir = temp("attached");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let at = |name: &str| dir.join(name).to_string_lossy().replace('\\', "/");
        let attach = r#"$d = $args[0]
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public static class K {
    public delegate bool Handler(uint kind);
    [DllImport("kernel32.dll")] public static extern bool FreeConsole();
    [DllImport("kernel32.dll")] public static extern bool AttachConsole(uint pid);
    [DllImport("kernel32.dll")] public static extern bool SetConsoleCtrlHandler(Handler h, bool add);
    static Handler stays = kind => { System.Threading.Thread.Sleep(60000); return true; };
    public static bool Take(uint pid) {
        FreeConsole();
        return AttachConsole(pid) && SetConsoleCtrlHandler(stays, true);
    }
}
'@
while (-not (Test-Path "$d/pid") -or -not (Get-Content "$d/pid")) { Start-Sleep -Milliseconds 50 }
Set-Content "$d/attached.new" ([K]::Take([uint32](Get-Content "$d/pid")))
Move-Item "$d/attached.new" "$d/attached"
Start-Sleep 60
"#;
        std::fs::write(dir.join("attach.ps1"), attach).unwrap_or_else(|e| panic!("{e}"));
        let mut outside = std::process::Command::new(pwsh)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-File",
                &at("attach.ps1"),
                &at(""),
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        let text = format!(
            "read w < /proc/$$/winpid\necho $w > '{}'\nwhile [ ! -e '{}' ]; do :; done\necho step\nexit 3\n",
            at("pid"),
            at("attached")
        );
        let mut streams = StepStreams::create(&dir.join("step"), Rules::default())
            .unwrap_or_else(|e| panic!("{e}"));
        let started = std::time::Instant::now();
        let limit = Duration::from_secs(1);
        let run = super::run(
            &spec(&sh, &dir, &text),
            &mut streams,
            &mut Never,
            None,
            limit,
        );
        let took = started.elapsed();
        let lives = matches!(outside.try_wait(), Ok(None));
        let _ = outside.kill();
        let _ = outside.wait();
        let said = std::fs::read_to_string(dir.join("attached")).unwrap_or_default();
        assert_eq!(said.trim(), "True", "it never had the console");
        assert!(took < Duration::from_secs(30), "{took:?}");
        assert_eq!((run.rc, run.killed, run.end), (Some(3), false, End::Exited));
        // Closing the console ends one that does not hold out; this one asks for time.
        assert!(run.left_open.is_some() || !lives);
        assert_eq!(lines(&dir), ["step"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
