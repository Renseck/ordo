//! What the tests of whole flows share: a project in a temporary directory, and a scripted
//! client.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use ordo_exec::stream::Stream;
use ordo_store::ProjectStore;
use ordo_store::locks::acquire_all;
use ordo_store::statedir::Facts;

use crate::ctx::State;
use crate::failure::OnFailure;
use crate::human::{Answer, Human, Interrupt, Kind, Line, Question, Sink};
use crate::session::Session;
use crate::supervisor::Supervisor;

pub use crate::desk::Point;

const PROJECT: &str = r#"schema = 1
id = "example"
name = "Example"
pipelines = [".ordo/pipelines/*.toml"]
[executors.sh]
program = 'SH'
args = ["{script}"]
handoff = "file"
dialect = "sh"
os = "OS"
target = "local"
routed = false
[executors.sh.file]
dir = "ROOT/handoff"
console_dir = "ROOT/handoff"
ext = ".sh"
[executors.sh.artifacts]
root = "ROOT/art"
console_root = "ROOT/art"
[resources]
allowed = ["host:*"]
[policy.definitions]
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 40
[policy.release]
default = "required"
"#;

const CRASHED: &str = r#"schema = 1
id = "crashed"
kind = "pipeline"
title = "a run that was cut off"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "true"
  no_gates = "demo"
[[finally]]
id = "tidy"
type = "run"
when = "offer"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

/// A project with a repo and a state dir under a temporary directory, gone when dropped.
pub struct Fixture {
    /// The directory; `repo/` is the project, `state/` its state dir.
    pub root: PathBuf,
}

impl Fixture {
    /// `None` when there is no sh to run steps with ([`ordo_exec::shells::for_test`]).
    pub fn new(tag: &str) -> Option<Fixture> {
        let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)?;
        let root = std::env::temp_dir().join(format!("ordo-flow-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let f = Fixture { root };
        std::fs::create_dir_all(f.root.join("art")).unwrap_or_else(|e| panic!("{e}"));
        let os = if cfg!(windows) { "windows" } else { "linux" };
        let text = PROJECT
            .replace("OS", os)
            .replace("ROOT", &f.slashes(&f.root))
            .replace("SH", &f.slashes(&sh));
        f.put("project.toml", &text);
        Some(f)
    }

    /// `path` as a config or a script can hold it.
    pub fn slashes(&self, path: &std::path::Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    /// Writes `text` at `rel` under `.ordo/`.
    pub fn put(&self, rel: &str, text: &str) {
        let path = self.root.join("repo").join(".ordo").join(rel);
        let dir = path.parent().unwrap_or(&path);
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Replaces `from`, which must occur, in the project config.
    pub fn edit(&self, from: &str, to: &str) {
        let path = self.root.join("repo").join(".ordo").join("project.toml");
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
        assert!(text.contains(from), "{from}");
        self.put("project.toml", &text.replacen(from, to, 1));
    }

    /// Another project of this fixture, `id`, whose config is this one's with `to` for each `from`.
    pub fn other(&self, id: &str, edits: &[(&str, &str)]) -> PathBuf {
        let of = |root: &std::path::Path| root.join(".ordo").join("project.toml");
        let text = std::fs::read_to_string(of(&self.root.join("repo")));
        let mut text = text.unwrap_or_else(|e| panic!("{e}"));
        for (from, to) in [("id = \"example\"", &*format!("id = \"{id}\""))]
            .iter()
            .chain(edits)
        {
            assert!(text.contains(from), "{from}");
            text = text.replacen(from, to, 1);
        }
        let root = self.root.join(format!("repo-{id}"));
        std::fs::create_dir_all(root.join(".ordo")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(of(&root), text).unwrap_or_else(|e| panic!("{e}"));
        root
    }

    /// The store of project `id` in the state dir of [`Fixture::session`].
    pub fn store_of(&self, id: &str) -> ProjectStore {
        ProjectStore::new(self.root.join("state").join("projects").join(id))
    }

    /// Makes the repo a git repository with everything in one commit on `main`.
    pub fn commit(&self) {
        for args in [
            &["init", "-q", "-b", "main"][..],
            // No commit leaves a git behind that still works in `.git`.
            &["config", "maintenance.auto", "false"],
            &["config", "gc.auto", "0"],
            &["add", "-A"],
            &["commit", "-qm", "one"],
        ] {
            let mut git = std::process::Command::new("git");
            git.args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
            git.args(args).current_dir(self.root.join("repo"));
            git.env("GIT_CONFIG_GLOBAL", self.root.join("none"));
            git.env("GIT_CONFIG_NOSYSTEM", "1");
            let out = git.output().unwrap_or_else(|e| panic!("{e}"));
            assert!(out.status.success(), "{args:?}: {out:?}");
        }
    }

    /// Queues a request to start `pipeline`; its id.
    pub fn queue_start(&self, n: u8, pipeline: &str) -> String {
        let id = format!("s-20260101T00000{n}Z-00bb");
        let request = serde_json::json!({ "schema": 1, "kind": "start", "pipeline": pipeline });
        let queued = self.store().enqueue(&id, request.to_string().as_bytes());
        queued.unwrap_or_else(|e| panic!("{e}"));
        id
    }

    /// Queues a block with this script; its id.
    pub fn queue(&self, n: u8, script: &str) -> String {
        let id = format!("s-20260101T00000{n}Z-00aa");
        let block = serde_json::json!({ "schema": 1, "kind": "block", "title": format!("block {n}"),
            "executor": "sh", "script": script, "no_gates": "demo" });
        let queued = self.store().enqueue(&id, block.to_string().as_bytes());
        queued.unwrap_or_else(|e| panic!("{e}"));
        id
    }

    /// The store of [`Fixture::session`].
    pub fn store(&self) -> ProjectStore {
        self.state("state").store
    }

    /// A session of a client that lives on after a failure.
    pub fn session(&self) -> Session {
        self.session_on("state")
    }

    /// Another one, with a state dir of its own.
    pub fn session_on(&self, state: &str) -> Session {
        let project = crate::ctx::load_project(Some(&self.root.join("repo")))
            .unwrap_or_else(|f| panic!("{}", f.message));
        let state = self.state(state);
        let facts = state.facts.clone();
        // As every command that writes does.
        crate::ctx::check_root(&project, &state.store).unwrap_or_else(|f| panic!("{}", f.message));
        let started = Session::start(project, state, OnFailure::Repair);
        let mut session = started.unwrap_or_else(|f| panic!("{}", f.message));
        session.told = Some(facts);
        session
    }

    /// The state dir `name` of this fixture. The environment and the user's own are not looked at.
    fn state(&self, name: &str) -> State {
        let facts = Facts {
            override_dir: Some(self.root.join(name)),
            claude_dir: Some(self.root.join("claude")),
            ..Facts::default()
        };
        let resolved = ordo_store::statedir::resolve(&facts).unwrap_or_else(|e| panic!("{e}"));
        State {
            store: ProjectStore::new(resolved.project_dir("example")),
            resolved,
            facts,
        }
    }

    /// A run whose client died in its only step, before crash recovery: its finally step did not
    /// run.
    pub fn crashed(&self) -> String {
        self.put("pipelines/crashed.toml", CRASHED);
        let s = Supervisor::new(std::sync::Arc::new(self.session()));
        s.find_offers();
        let flow = s.start("crashed", &[]);
        let flow = flow.unwrap_or_else(|f| panic!("{}", f.message));
        let end = Instant::now() + Duration::from_secs(20);
        let run = loop {
            let ended = s.flows().into_iter().find(|f| f.id == flow);
            if let Some(f) = ended.filter(|f| f.ended.is_some()) {
                break f.run.unwrap_or_else(|| panic!("no run"));
            }
            assert!(Instant::now() < end, "{:?}", s.flows());
            for asked in s.questions() {
                let sha = asked.question.subject.sha256.clone();
                let line = sha.map_or_else(|| "n".to_owned(), |sha| sha[..8].to_owned());
                let _ = s.answer(&asked, Line::Text(line));
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        self.cut_off(&run);
        run
    }

    /// Leaves `run` as a crash in its first step would.
    pub fn cut_off(&self, run: &str) {
        let dir = self.store().run_dir(run);
        let path = dir.join("events.jsonl");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        let kept = text.lines().take_while(|l| !l.contains("\"step-ended\""));
        let kept: String = kept.map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, kept).unwrap_or_else(|e| panic!("{e}"));
        std::fs::remove_file(dir.join("record.json")).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Changes a file of the definitions.
    pub fn edit_file(&self, rel: &str, from: &str, to: &str) {
        let path = self.root.join("repo/.ordo").join(rel);
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
        assert!(text.contains(from), "{from:?} is not in {rel}");
        self.put(rel, &text.replace(from, to));
    }

    /// Whether `lock` is free now.
    pub fn free(&self, lock: &str) -> bool {
        acquire_all(self.store().dir(), &[lock.to_owned()]).is_ok()
    }

    /// The names of the events in `run`'s journal.
    pub fn events(&self, run: &str) -> Vec<String> {
        let events = self.store().events(run).unwrap_or_else(|e| panic!("{e}"));
        events.into_iter().map(|e| e.ev).collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Holds the `console.lock` of a project's state dir, as another client would, until it is dropped.
pub fn hold_console_lock(dir: &std::path::Path) -> ordo_store::locks::ConsoleLock {
    let held = ordo_store::locks::ConsoleLock::acquire(dir).unwrap_or_else(|e| panic!("{e}"));
    held.unwrap_or_else(|| panic!("it is held already"))
}

/// Whether nobody holds it.
pub fn lock_is_free(dir: &std::path::Path) -> bool {
    ordo_store::locks::console_lock_free(dir).unwrap_or_else(|e| panic!("{e}"))
}

/// What a scripted client does with a running step's output.
pub type Live = Box<dyn FnMut(&str) + Send>;

/// Types the hash of every document, `y` to every yes/no question, and nothing else.
pub struct Agrees {
    /// The text it was shown.
    pub shown: String,
    /// Gets the output of its steps.
    pub live: Live,
}

impl Default for Agrees {
    fn default() -> Agrees {
        Agrees {
            shown: String::new(),
            live: Box::new(|_| {}),
        }
    }
}

impl Sink for Agrees {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        self.shown.push_str(text);
    }
    fn err(&mut self, text: &str) {
        self.shown.push_str(text);
    }
}

impl Human for Agrees {
    fn ask(&mut self, q: &Question, _: &mut dyn FnMut() -> bool) -> Answer {
        let sha = q.subject.sha256.as_deref().unwrap_or_default();
        q.answer(match q.kind {
            Kind::RunHash | Kind::StepHash => Line::Text(sha[..8].to_owned()),
            Kind::YesNo | Kind::Cancel | Kind::Finally => Line::Text("y".into()),
            _ => Line::Eof,
        })
    }
    fn interrupted(&mut self) -> Interrupt {
        Interrupt::No
    }
    fn live(&mut self, _: Stream, text: &str) {
        (self.live)(text);
    }
    fn enter_passthrough(&mut self, _: &str) {}
    fn leave_passthrough(&mut self, _: Option<i32>) {}
    fn write_passthrough(&mut self, _: &[u8]) {}
    fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
        None
    }
}

/// Answers with what a closure says.
pub struct Says {
    /// The text it was shown.
    pub shown: String,
    /// The answer to a question.
    pub answer: Box<dyn FnMut(&Question) -> Line + Send>,
    /// What it wants while nothing is asked.
    pub press: Box<dyn FnMut() -> Interrupt + Send>,
    /// Gets the output of its steps.
    pub live: Live,
}

impl Says {
    /// Answers with `answer`, and wants nothing else.
    pub fn new(answer: impl FnMut(&Question) -> Line + Send + 'static) -> Says {
        Says {
            shown: String::new(),
            answer: Box::new(answer),
            press: Box::new(|| Interrupt::No),
            live: Box::new(|_| {}),
        }
    }

    /// Agrees with everything.
    pub fn yes() -> Says {
        Says::new(agreed)
    }
}

/// The hash of the document, or `y`.
pub fn agreed(q: &Question) -> Line {
    match &q.subject.sha256 {
        Some(sha) => Line::Text(sha[..8].to_owned()),
        None => Line::Text("y".into()),
    }
}

impl Sink for Says {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        self.shown.push_str(text);
    }
    fn err(&mut self, text: &str) {
        self.shown.push_str(text);
    }
}

impl Human for Says {
    fn ask(&mut self, q: &Question, _: &mut dyn FnMut() -> bool) -> Answer {
        q.answer((self.answer)(q))
    }
    fn interrupted(&mut self) -> Interrupt {
        (self.press)()
    }
    fn live(&mut self, _: Stream, text: &str) {
        (self.live)(text);
    }
    fn enter_passthrough(&mut self, _: &str) {}
    fn leave_passthrough(&mut self, _: Option<i32>) {}
    fn write_passthrough(&mut self, _: &[u8]) {}
    fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
        None
    }
}

/// Lets a flow go on from a [`Point`] only when the test says so. Once it is dropped, no flow waits
/// any more.
pub struct Stops {
    at: Receiver<Point>,
    on: Sender<()>,
}

impl Stops {
    /// At every [`Point::Woken`].
    pub fn at_answers(s: &Supervisor) -> Stops {
        Stops::when(s, |point| point == Point::Woken)
    }

    /// At every other point.
    pub fn at_chores(s: &Supervisor) -> Stops {
        Stops::when(s, |point| point != Point::Woken)
    }

    fn when(s: &Supervisor, stops: fn(Point) -> bool) -> Stops {
        let (tell, at) = channel();
        let (on, go) = channel();
        let go = Mutex::new(go);
        s.when_reached(move |point| {
            if !stops(point) {
                return;
            }
            let _ = tell.send(point);
            let go = go.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = go.recv_timeout(Duration::from_secs(20));
        });
        Stops { at, on }
    }

    /// Waits until a flow is at `point`.
    pub fn wait(&self, point: Point) {
        let at = self.at.recv_timeout(Duration::from_secs(20));
        assert_eq!(at, Ok(point));
    }

    /// Lets the flow that waits go on.
    pub fn go_on(&self) {
        self.on.send(()).unwrap_or_else(|e| panic!("{e}"));
    }
}
