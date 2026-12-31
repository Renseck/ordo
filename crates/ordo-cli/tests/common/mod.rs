//! A temporary project and state dir, and the `ordo` binary run against them. The environment is
//! set on the child only; the user's config and state dir are never read or written.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub mod console;
pub mod screen;
pub mod stall;

/// A tty block that prints which keys it read.
pub const TTY: &str = r#"{"schema":1,"kind":"block","title":"keys","executor":"box","tty":true,"no_gates":"keystroke test",
  "script":"set -o posix\ntrap 'echo got-int' INT\nprintf '%s> ' st1\nIFS= read -rsn1 a\nprintf 'a=%d\\n' \"'$a\"\nprintf '%s> ' st2\nIFS= read -rsn1 b\nprintf 'b=%d\\n' \"'$b\"\nprintf '%s> ' st3\nread -r -t 60 z\n"}"#;

/// Points the `box` executor at bash: the keys script needs `read -s`, `-n` and `-t`, which
/// dash (`/bin/sh` on Debian and Ubuntu) refuses.
pub fn box_on_bash(f: &Fixture) {
    let path =
        |shell| ordo_exec::shells::for_test(shell).map(|p| p.to_string_lossy().replace('\\', "/"));
    let sh = path(ordo_exec::shells::Shell::Sh).unwrap_or_else(|| "sh".to_owned());
    let bash = path(ordo_exec::shells::Shell::Bash).unwrap_or_else(|| "bash".to_owned());
    let tail = "args = [\"{script}\"]\nhandoff = \"file\"\ndialect = ";
    f.edit_project(
        &format!("program = '{sh}'\n{tail}\"sh\""),
        &format!("program = '{bash}'\n{tail}\"bash\""),
    );
}

/// A project with one stdin executor (`sh`) and one file hand-off executor (`box`).
pub const PROJECT: &str = r#"schema = 1
id = "example"
name = "Example"

[executors.sh]
program = 'SH'
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false

[executors.box]
program = 'SH'
args = ["{script}"]
handoff = "file"
dialect = "sh"
os = "OS"
target = "local"
routed = false
[executors.box.file]
dir = "HANDOFF"
console_dir = "HANDOFF"
ext = ".sh"

[resources]
allowed = ["host:*"]

[policy.definitions]
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 40
[[policy.lint]]
pattern = '\|\|\s*true'
severity = "warn"
message = "'|| true' hides failures"
[[policy.forbid]]
pattern = 'sops\s+-d'
reason = "no decryption in ordo"
[policy.release]
default = "required"
"#;

/// A project config with no executors, for `validate`.
pub const PROJECT_MINIMAL: &str = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";

/// `ordo <args>` for the fixture at `root`, with the state dir and user config redirected.
pub fn ordo_at(root: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ordo"));
    c.args(args)
        .current_dir(root.join("repo"))
        .env("ORDO_STATE_DIR", root.join("state"))
        .env("APPDATA", root.join("config"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("CLAUDE_CONFIG_DIR", root.join("claude"))
        .env_remove("CLAUDECODE");
    c
}

/// The fixture.
pub struct Fixture {
    /// Everything lives under here.
    pub root: PathBuf,
}

impl Fixture {
    /// A fresh project at `<root>/repo` with `PROJECT`, a state dir at `<root>/state`.
    pub fn new(tag: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("ordo-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ordo = root.join("repo").join(".ordo");
        std::fs::create_dir_all(&ordo).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("config")).unwrap_or_else(|e| panic!("{e}"));
        let os = if cfg!(windows) { "windows" } else { "linux" };
        let handoff = root.join("handoff").to_string_lossy().replace('\\', "/");
        let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh).map_or_else(
            || "sh".to_owned(),
            |p| p.to_string_lossy().replace('\\', "/"),
        );
        let text = PROJECT
            .replace("OS", os)
            .replace("HANDOFF", &handoff)
            .replace("SH", &sh);
        std::fs::write(ordo.join("project.toml"), text).unwrap_or_else(|e| panic!("{e}"));
        Fixture { root }
    }

    /// The definitions tree.
    pub fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// The folder that is Claude Code's for this fixture; nothing makes it.
    pub fn claude_dir(&self) -> PathBuf {
        self.root.join("claude")
    }

    /// The project's state dir.
    pub fn project_state(&self) -> PathBuf {
        self.root.join("state").join("projects").join("example")
    }

    /// The command, with the state dir and user config redirected.
    pub fn ordo(&self, args: &[&str]) -> Command {
        ordo_at(&self.root, args)
    }

    /// Runs `ordo <args>` with `input` on stdin.
    pub fn run(&self, args: &[&str], input: &str) -> Output {
        let mut c = self.ordo(args);
        c.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap_or_else(|e| panic!("{e}"));
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(input.as_bytes());
        }
        child.wait_with_output().unwrap_or_else(|e| panic!("{e}"))
    }

    /// Writes a file under the root and returns its path.
    pub fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.root.join(name);
        std::fs::write(&p, text).unwrap_or_else(|e| panic!("{e}"));
        p
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    /// Runs hardened git in the repo for setup (global config excluded, identity given on the
    /// command line); the user's git config is never read or written.
    pub fn git(&self, args: &[&str]) -> Vec<u8> {
        self.git_at(&self.repo(), args)
    }

    /// Hardened git in `dir`, as `git` does in the repo.
    pub fn git_at(&self, dir: &Path, args: &[&str]) -> Vec<u8> {
        use ordo_exec::env::{child_env, resolve_program};
        use ordo_exec::git::{Git, Global, native};
        let lookup = |k: &str| std::env::var(k).ok();
        let path = std::env::var("PATH").ok();
        let ext = std::env::var("PATHEXT").ok();
        let program = resolve_program("git", path.as_deref(), ext.as_deref())
            .unwrap_or_else(|| panic!("git not on PATH"));
        let place = native(
            &program,
            child_env(None, &lookup),
            &self.root.join("git-own"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let git = Git {
            place,
            workdir: dir.to_string_lossy().into_owned(),
            global: Global::Excluded,
        };
        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        all.extend_from_slice(args);
        git.run(&all, None, None, &[])
            .unwrap_or_else(|e| panic!("{e}"))
            .stdout
    }

    /// Writes `text` at `rel` under the repo, creating directories.
    pub fn put(&self, rel: &str, text: &str) {
        let p = self.repo().join(rel);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
        }
        std::fs::write(&p, text).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Edits the project config: `from` must occur.
    pub fn edit_project(&self, from: &str, to: &str) {
        let path = self.repo().join(".ordo").join("project.toml");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(text.contains(from), "{from}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Replaces `from`, which must be there, in the file `rel` of the repo.
    pub fn edit(&self, rel: &str, from: &str, to: &str) {
        let path = self.repo().join(rel);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(text.contains(from), "{from}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Makes the repo a git repository with everything committed on `main`.
    pub fn commit_all(&self) {
        if !self.repo().join(".git").exists() {
            self.git(&["init", "-q", "-b", "main"]);
            // A commit starts `git maintenance run --auto --detach`, which goes on in `.git` while a
            // test copies or deletes it.
            self.git(&["config", "maintenance.auto", "false"]);
            self.git(&["config", "gc.auto", "0"]);
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "c"]);
    }
}

/// The exit code.
pub fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

/// stdout as text.
pub fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// stderr as text.
pub fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Whether `p` exists.
pub fn exists(p: &Path) -> bool {
    p.exists()
}

/// A session of `ordo <args>` in a pseudo-terminal, so it sees a terminal as the human's would.
pub struct Pty {
    child: std::cell::RefCell<Box<dyn portable_pty::Child + Send + Sync>>,
    /// Everything that was typed.
    sent: Vec<Sent>,
    writer: Box<dyn std::io::Write + Send>,
    output: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    /// Dropped once the process exited, so the reader sees the end of the output.
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    /// Signals that the reader thread has read everything.
    drained: std::sync::mpsc::Receiver<()>,
    size: (u16, u16),
    /// The thread that reads the output, and what it tells of itself.
    reader: std::thread::JoinHandle<()>,
    watch: std::sync::Arc<stall::Watch>,
    /// The fixture's root.
    root: PathBuf,
    /// Whether it is an operator client: only those take a `console.lock`.
    client: bool,
    /// The `console.lock` files that others held when it started.
    others: Vec<PathBuf>,
}

/// The commands that are an operator client for their whole life (`docs/cli.md`).
const CLIENTS: [&str; 4] = ["approve", "start", "refresh", "console"];

/// The `console.lock` files below the fixture's root that cannot be taken now. One that does not
/// exist is skipped; every other error fails the test.
fn busy_locks(root: &Path) -> Vec<PathBuf> {
    use std::io::ErrorKind::NotFound;
    let dir = root.join("state").join("projects");
    let projects = match std::fs::read_dir(&dir) {
        Ok(projects) => projects,
        Err(e) if e.kind() == NotFound => return Vec::new(),
        Err(e) => panic!("{}: {e}", dir.display()),
    };
    let lock = |project: std::io::Result<std::fs::DirEntry>| {
        let project = project.unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        ordo_store::locks::console_lock_path(&project.path())
    };
    let busy = |path: &PathBuf| {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == NotFound => return false,
            Err(e) => panic!("{}: {e}", path.display()),
        };
        match file.try_lock() {
            // Not left to the closing: a process that another thread starts may have the file too.
            Ok(()) => file.unlock().map(|()| false),
            Err(std::fs::TryLockError::WouldBlock) => Ok(true),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    projects.map(lock).filter(busy).collect()
}

/// Something that was typed.
struct Sent {
    keys: String,
    at: std::time::SystemTime,
    /// How much output there was before it.
    seen: usize,
    written: bool,
}

impl Fixture {
    /// Starts `ordo <args>` in a PTY with the fixture's environment.
    pub fn pty(&self, args: &[&str]) -> Pty {
        self.pty_of(args, 2000, 50, &[])
    }

    /// No test plays the sound of the queue (spec 18): a `console.toml` without it, unless there is one.
    fn silent(&self) {
        let dir = self.root.join("config").join("ordo");
        let file = dir.join("console.toml");
        if file.exists() {
            return;
        }
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let text = "schema = 1\nqueue_sound = \"off\"\n";
        std::fs::write(&file, text).unwrap_or_else(|e| panic!("{e}"));
    }

    /// The same of this size, with these environment variables set too.
    pub fn pty_of(&self, args: &[&str], cols: u16, rows: u16, env: &[(&str, &str)]) -> Pty {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap_or_else(|e| panic!("{e}"));
        if args.contains(&"console") {
            self.silent();
        }
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_ordo"));
        cmd.args(args);
        cmd.cwd(self.repo());
        cmd.env("ORDO_STATE_DIR", self.root.join("state"));
        cmd.env("APPDATA", self.root.join("config"));
        cmd.env("XDG_CONFIG_HOME", self.root.join("config"));
        cmd.env("CLAUDE_CONFIG_DIR", self.root.join("claude"));
        cmd.env_remove("CLAUDECODE");
        for (name, value) in env {
            cmd.env(name, value);
        }
        let others = busy_locks(&self.root);
        let from = pair
            .master
            .try_clone_reader()
            .unwrap_or_else(|e| panic!("{e}"));
        let mut writer = pair.master.take_writer().unwrap_or_else(|e| panic!("{e}"));
        let child = pair
            .slave
            .spawn_command(cmd)
            .unwrap_or_else(|e| panic!("{e}"));
        drop(pair.slave);
        let output = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = output.clone();
        let (dsr_tx, dsr_rx) = std::sync::mpsc::channel::<()>();
        let (drained_tx, drained) = std::sync::mpsc::channel::<()>();
        let state = std::sync::Arc::new(std::sync::Mutex::new(stall::Reader::default()));
        let pid = child.process_id().unwrap_or_default();
        let watch = stall::Watch::new(pid, state.clone());
        let thread = std::thread::Builder::new().name(stall::reader_of(pid));
        let reader = thread.spawn(move || {
            let mut asked = false;
            stall::read_all(from, &state, |bytes| {
                let mut all = sink.lock().unwrap_or_else(|e| e.into_inner());
                all.extend_from_slice(bytes);
                if !asked && all.windows(4).any(|w| w == b"\x1b[6n") {
                    asked = true;
                    let _ = dsr_tx.send(());
                }
            });
            let _ = drained_tx.send(());
        });
        let reader = reader.unwrap_or_else(|e| panic!("{e}"));
        // Only ConPTY asks for the cursor, and the child does not run until it has the answer (D22, D203).
        if cfg!(windows)
            && dsr_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .is_ok()
        {
            let _ = writer.write_all(b"\x1b[1;1R");
        }
        Pty {
            child: child.into(),
            sent: Vec::new(),
            writer,
            output,
            master: Some(pair.master),
            drained,
            size: (cols, rows),
            reader,
            watch,
            root: self.root.clone(),
            client: args.first().is_some_and(|a| CLIENTS.contains(a)),
            others,
        }
    }
}

impl Pty {
    /// The output so far, as the terminal got it.
    pub fn bytes(&self) -> Vec<u8> {
        self.output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The output so far, normalised.
    pub fn text(&self) -> String {
        ordo_exec::normalise::normalise(&self.bytes())
            .lines
            .join("\n")
    }

    /// Waits until the output contains `needle` (30 s at most).
    pub fn expect(&self, needle: &str) -> String {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let text = self.text();
            if text.contains(needle) {
                return text;
            }
            if std::time::Instant::now() > until {
                self.never(&format!("{needle:?}"), &text);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// What the terminal shows now.
    pub fn screen(&self) -> screen::Screen {
        let (width, height) = self.size;
        screen::Screen::after(&self.bytes(), width.into(), height.into())
    }

    /// Waits until all of `needles` are on the screen at once (30 s at most).
    pub fn shows(&self, needles: &[&str]) -> String {
        self.shows_that(&format!("{needles:?}"), |text| {
            needles.iter().all(|n| text.contains(n))
        })
    }

    /// Waits until the screen is as `is` wants it (30 s at most); `what` names that.
    pub fn shows_that(&self, what: &str, is: impl Fn(&str) -> bool) -> String {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let text = self.screen().text();
            if is(&text) {
                return text;
            }
            if std::time::Instant::now() > until {
                self.never(what, &text);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Fails for `what`, which never came on the screen `text`. Tells when the last keys were typed
    /// and what the terminal did since, for a failure that only CI shows.
    pub fn never(&self, what: &str, text: &str) -> ! {
        panic!("{}", self.failure(what, text));
    }

    /// The text of that failure. It takes 45 s at most, whatever stands still.
    fn failure(&self, what: &str, text: &str) -> String {
        let state = match self.child.borrow_mut().try_wait() {
            Ok(None) => "is alive".to_owned(),
            Ok(Some(status)) => format!("ended, exit {}", status.exit_code()),
            Err(e) => format!("cannot be looked at: {e}"),
        };
        let output = stall::held_within(&self.output, std::time::Duration::from_secs(2));
        let output = output.map(|all| all.clone());
        let bytes = output.clone().unwrap_or_default();
        let (width, height) = self.size;
        let now = std::time::SystemTime::now();
        let told = |sent: &Sent| {
            let ago = now.duration_since(sent.at).unwrap_or_default();
            let day = sent.at.duration_since(std::time::UNIX_EPOCH);
            let ms = day.unwrap_or_default().as_millis() % 86_400_000;
            let was = screen::Screen::after(
                &bytes[..sent.seen.min(bytes.len())],
                width.into(),
                height.into(),
            );
            format!(
                "  {:?} at {:02}:{:02}:{:02}.{:03} UTC, {:.1} s ago{}; since then {} bytes of output, the screen {}\n",
                sent.keys,
                ms / 3_600_000,
                ms / 60_000 % 60,
                ms / 1000 % 60,
                ms % 1000,
                ago.as_secs_f64(),
                if sent.written { "" } else { ", NOT WRITTEN" },
                bytes.len().saturating_sub(sent.seen),
                if was.text() == text {
                    "is the same"
                } else {
                    "changed"
                },
            )
        };
        let from = self.sent.len().saturating_sub(12);
        let sent: String = self.sent[from..].iter().map(told).collect();
        let stall = stall::Stall {
            watch: self.watch.clone(),
            lives: !self.reader.is_finished(),
            from: self.sent.get(from).map_or(bytes.len(), |s| s.seen),
            output,
            root: self.root.clone(),
        };
        format!(
            "never saw {what}; the process {state}; typed last:\n{sent}on the screen:\n{text}\n{}",
            stall.told()
        )
    }

    /// Gives the terminal another size.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.size = (cols, rows);
        let size = portable_pty::PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let master = self.master.as_ref();
        assert!(master.is_some_and(|m| m.resize(size).is_ok()));
    }

    /// The process.
    pub fn pid(&self) -> u32 {
        self.child.borrow().process_id().unwrap_or_default()
    }

    /// Types `line` and Enter.
    pub fn type_line(&mut self, line: &str) {
        self.type_bytes(format!("{line}\r").as_bytes());
    }

    /// Types raw bytes, without Enter.
    pub fn type_bytes(&mut self, bytes: &[u8]) {
        let seen = self.bytes().len();
        let at = std::time::SystemTime::now();
        let written = self.writer.write_all(bytes);
        self.watch.types();
        self.sent.push(Sent {
            keys: String::from_utf8_lossy(bytes).into_owned(),
            at,
            seen,
            written: written.and_then(|()| self.writer.flush()).is_ok(),
        });
    }

    /// Kills the process, as a crash would (no clean-up runs in it), and reaps it. Returns once its
    /// `console.lock` is free (10 s at most): the system may free a dead process's lock a moment
    /// late, and the next step reads it. What another client held already is not waited for.
    pub fn kill(&mut self) {
        let _ = self.child.get_mut().kill();
        let _ = self.child.get_mut().wait();
        if !self.client {
            return;
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let mut busy = busy_locks(&self.root);
            busy.retain(|lock| !self.others.contains(lock));
            if busy.is_empty() {
                return;
            }
            let late = std::time::Instant::now() > until;
            assert!(!late, "still held after the client was killed: {busy:?}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Closes the terminal's window. On Linux the terminal is still held by the reader, so the
    /// process gets the signal that its closing sends.
    pub fn close_window(&mut self) {
        #[cfg(windows)]
        drop(self.master.take());
        #[cfg(not(windows))]
        {
            let kill = format!("kill -HUP {}", self.pid());
            let sent = Command::new("sh").args(["-c", &kill]).status();
            assert!(sent.is_ok_and(|s| s.success()));
        }
    }

    /// Whether the process ended; [`Pty::wait`] has its exit code.
    pub fn ended(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(Some(_)))
    }

    /// Waits for the exit code (30 s at most).
    pub fn wait(&mut self) -> u32 {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Ok(Some(status)) = self.child.get_mut().try_wait() {
                // The process may exit before the PTY delivered all of its output: close the
                // PTY and wait for the reader to reach the end, so `text()` is complete.
                drop(self.master.take());
                let _ = self
                    .drained
                    .recv_timeout(std::time::Duration::from_secs(10));
                return status.exit_code();
            }
            if std::time::Instant::now() > until {
                let told = self.failure("the end of the process", &self.screen().text());
                let _ = self.child.get_mut().kill();
                panic!("{told}");
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// The document hash the approval view printed.
pub fn document_hash(text: &str) -> String {
    let at = text
        .find("document sha256: ")
        .unwrap_or_else(|| panic!("no hash in:\n{text}"));
    text[at + 17..].chars().take(64).collect()
}

/// Queues `block` and returns its id.
pub fn submit(f: &Fixture, block: &str) -> String {
    let o = f.run(&["submit", "block", "-"], block);
    assert_eq!(code(&o), 0, "{}", err(&o));
    out(&o).trim().to_owned()
}

/// The run's record.
pub fn record(f: &Fixture) -> serde_json::Value {
    let runs = f.project_state().join("runs");
    let run = std::fs::read_dir(&runs)
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .next()
        .unwrap_or_else(|| panic!("no run"));
    let text =
        std::fs::read_to_string(run.path().join("record.json")).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"))
}

/// Approves `id` through a PTY by typing the document hash; returns the exit code.
pub fn approve(f: &Fixture, id: &str) -> u32 {
    let mut pty = f.pty(&["approve", id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.wait()
}

/// Script lines that start a process with a session of its own and the script's streams, which
/// ordo's kill does not find (spec 9.5): it holds them for 20 s, longer than ordo waits (D147).
#[cfg(target_os = "linux")]
pub fn holds_the_streams(f: &Fixture, tag: &str) -> String {
    let mark = f.root.join(format!("holds-{tag}"));
    let mark = mark.display();
    format!(
        "PATH=/usr/bin:/bin:$PATH\nsetsid sh -c 'echo $$ > \"{mark}\"; exec sleep 20' &\n\
         while [ ! -s \"{mark}\" ]; do sleep 0.2; done"
    )
}
