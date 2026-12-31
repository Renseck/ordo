//! What the console reads from disk, away from the thread that draws: a slow disk holds up
//! neither the keys nor a question. Disk is history here (hard rule 6 of spec 17.1); nothing
//! read this way is ever acted on.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ordo_model::ProjectConfig;
use ordo_model::claude::Commands;
use ordo_model::facts::{
    Doctor, ExecutorReadiness, Executors, Obligations, Pipelines, Status, Unreadable,
};
use ordo_model::pipeline::Pipeline;
use ordo_model::record::RunState;
use ordo_operator::ctx::{Source, load_project};
use ordo_operator::facts::{
    self, Integrity, Kind, Places, QueueEntry, Reminders, RunList, WindowFacts,
};
use ordo_operator::human::Phase;
use ordo_operator::refresh::page::{self, Pages};
use ordo_operator::refresh::results;
use ordo_operator::supervisor::{self, About, Checked, FlowKind, HeldLock, Supervisor};
use ordo_operator::view::QueueSound;
use ordo_operator::watched::{RecordRead, Watch, Watched, record, watched};
use ordo_operator::{Exit, Fail};

use crate::sound::Listener;

/// How long a reading may be old before the next one starts.
const EVERY: Duration = Duration::from_millis(500);
/// How long the output of released runs is hashed in one reading, before the next run.
const HASHING: Duration = Duration::from_millis(200);
/// The same of the definitions and of what doctor says, which can take several calls of git.
const DEFINITIONS_EVERY: Duration = Duration::from_secs(5);

/// What the human looks at, and has to be read for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watching {
    /// A run, and the output of one of its steps.
    pub output: Option<Watch>,
    /// The run whose record is open.
    pub record: Option<String>,
    /// The definitions, for a tab that tells of them.
    pub definitions: bool,
    /// The results of the probes.
    pub probes: bool,
    /// The obligations, the dismissed ones too.
    pub obligations: bool,
    /// What the console itself knows of the project: its checks and locks.
    pub in_use: bool,
    /// What `ordo doctor` says with these commands, and the hashes of the released output.
    pub health: Option<Arc<Commands>>,
    /// What the human wants validated.
    pub validate: Option<Arc<Validate>>,
    /// Which reading of the state dir's projects is wanted; each is made once.
    pub places: Option<u64>,
}

/// Something to validate.
#[derive(Debug, PartialEq, Eq)]
pub struct Validate {
    /// Each time has another number.
    pub n: u64,
    /// The file, from the project root; `None` for a typed text.
    pub file: Option<String>,
    /// The typed text.
    pub text: String,
    /// What it is read as; `None`: found from the text (D53).
    pub kind: Option<Kind>,
}

/// What `ordo validate` says of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Validated {
    /// Of which.
    pub n: u64,
    /// The file, or that it was typed.
    pub name: String,
    /// What it was read as; `None` when it could not be read.
    pub kind: Option<Kind>,
    /// The exit code.
    pub exit: Exit,
    /// The lines.
    pub lines: Vec<String>,
}

impl Validate {
    pub(crate) fn name(&self) -> &str {
        self.file.as_deref().unwrap_or("typed text")
    }

    fn now(&self, supervisor: &Supervisor) -> Validated {
        let root = supervisor.session().project().root.clone();
        let read = || match &self.file {
            None => Ok(self.text.clone()),
            Some(file) => read_file(&root.join(file)),
        };
        let (kind, result) = match read() {
            Err(why) => {
                let why = format!("{}: {why}", self.name());
                (None, Err(Fail::new(Exit::NotFound, why)))
            }
            Ok(text) => {
                let kind = self.kind.unwrap_or_else(|| Kind::detect(&text));
                let project = &mut || load_project(Some(&root));
                let name = self.file.as_deref().unwrap_or("-");
                (Some(kind), facts::validate(project, name, &text, kind))
            }
        };
        let (exit, lines) = match result {
            Err(f) => (f.exit, vec![f.message]),
            Ok(lints) => {
                let valid = kind.map_or("valid", Kind::valid).to_owned();
                let lints = lints.iter().map(facts::lint_line);
                (Exit::Ok, lints.chain([valid]).collect())
            }
        };
        Validated {
            n: self.n,
            name: self.name().to_owned(),
            kind,
            exit,
            lines,
        }
    }
}

/// A pipe or a device could keep the reading waiting for ever.
fn read_file(path: &std::path::Path) -> std::io::Result<String> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("it is not a file"));
    }
    std::fs::read_to_string(path)
}

/// What `ordo doctor` said at one moment.
#[derive(Debug)]
pub struct Diagnosis {
    at: Instant,
    /// It, or why there is none.
    pub read: Result<Doctor, Fail>,
}

impl Diagnosis {
    fn now(supervisor: &Supervisor, commands: &Commands) -> Diagnosis {
        let read = facts::diagnose(supervisor.session(), commands);
        let at = Instant::now();
        Diagnosis { at, read }
    }
}

/// What this console knows of the project it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InUse {
    /// Each executor's check.
    pub checks: Vec<(String, Checked)>,
    /// The locks its runs hold.
    pub locks: Vec<HeldLock>,
}

/// The definitions as their tree had them at one moment. They are only shown: what a take or a
/// start runs is read again by the session (D129).
#[derive(Debug)]
pub struct Defined {
    at: Instant,
    /// They, or why they cannot be read.
    pub read: Result<Definitions, Fail>,
}

/// What a definitions tree holds.
#[derive(Debug)]
pub struct Definitions {
    /// The project config.
    pub config: ProjectConfig,
    /// Where it all came from.
    pub source: Source,
    /// `ordo executors`.
    pub executors: Executors,
    /// Whether each executor can be verified (D121).
    pub readiness: Vec<ExecutorReadiness>,
    /// Each executor as an approval document has it.
    pub snapshots: Vec<supervisor::Snapshot>,
    /// The blackout windows.
    pub windows: Vec<WindowFacts>,
    /// The tz database they are computed with.
    pub tzdb: String,
    /// `ordo pipelines`.
    pub pipelines: Result<Pipelines, Fail>,
    /// The pipelines as written.
    pub whole: Vec<Pipeline>,
}

impl Defined {
    fn now(supervisor: &Supervisor) -> Defined {
        let known = supervisor.session().project();
        let read = load_project(Some(&known.root)).and_then(|p| {
            if p.config.id != known.config.id {
                let (now, before) = (&p.config.id, &known.config.id);
                let why = format!("the project id changed from {before} to {now}");
                return Err(Fail::new(Exit::State, why));
            }
            Ok(Definitions {
                executors: facts::executors(&p),
                readiness: facts::readiness(&p),
                snapshots: supervisor.snapshots(&p.config),
                windows: facts::windows(&p.config),
                tzdb: facts::tzdb(),
                pipelines: facts::pipelines(&p),
                whole: p.defs.pipelines.into_values().map(|l| l.pipeline).collect(),
                config: p.config,
                source: p.source,
            })
        });
        let at = Instant::now();
        Defined { at, read }
    }
}

/// The results of the probes at one moment (spec 16.8).
#[derive(Debug)]
pub struct Probes {
    /// When.
    pub at: Instant,
    /// The probes as they are defined, which can take several calls of git.
    defined: Arc<(Instant, Vec<results::Defined>)>,
    /// The page, for the agent and for the human; or why there is none.
    pub read: Result<Pages, Fail>,
}

impl Probes {
    fn now(supervisor: &Supervisor, before: Option<&Arc<Probes>>) -> Probes {
        let session = supervisor.session();
        let known = before.filter(|b| b.read.is_ok());
        let kept = known.map(|b| &b.defined);
        let kept = kept.filter(|d| d.0.elapsed() < DEFINITIONS_EVERY).cloned();
        let defined = kept.map_or_else(
            || {
                let project = load_project(Some(&session.project().root))?;
                let probes = results::defined(&project);
                Ok(Arc::new((Instant::now(), probes)))
            },
            Ok,
        );
        // Before the look, so that an age is never too low.
        let at = Instant::now();
        match defined {
            Ok(defined) => {
                let before = known.and_then(|b| b.read.as_ref().ok());
                let read = Ok(page::of_console(session, &defined.1, before));
                Probes { at, defined, read }
            }
            Err(why) => Probes {
                at,
                defined: Arc::new((at, Vec::new())),
                read: Err(why),
            },
        }
    }
}

/// One reading.
#[derive(Debug)]
pub struct Snapshot {
    /// What `ordo status` tells; `None` before the first reading.
    pub status: Option<Status>,
    /// The queue, or why it cannot be read.
    pub queue: Result<Vec<Arc<QueueEntry>>, String>,
    /// Every run.
    pub runs: RunList,
    /// The run the human watches.
    pub watched: Option<Arc<Watched>>,
    /// The record that is open.
    pub record: Option<Arc<RecordRead>>,
    /// The definitions, while a tab tells of them.
    pub defined: Option<Arc<Defined>>,
    /// The results of the probes, while a tab tells of them.
    pub probes: Option<Arc<Probes>>,
    /// The obligations, while their tab is open.
    pub reminders: Option<Reminders>,
    /// The console's checks and locks, while the tab that tells of them is open.
    pub in_use: Option<InUse>,
    /// What doctor says, while 7 Health is open.
    pub diagnosis: Option<Arc<Diagnosis>>,
    /// The hashes of the released output, while it is open.
    pub integrity: Option<Integrity>,
    /// What came of the last thing to validate.
    pub validated: Option<Arc<Validated>>,
    /// The state dir's projects, and which reading it is.
    pub places: Option<(u64, Arc<Places>)>,
}

impl Default for Snapshot {
    fn default() -> Snapshot {
        Snapshot {
            status: None,
            queue: Ok(Vec::new()),
            runs: RunList::default(),
            watched: None,
            record: None,
            defined: None,
            probes: None,
            reminders: None,
            in_use: None,
            diagnosis: None,
            integrity: None,
            validated: None,
            places: None,
        }
    }
}

impl Snapshot {
    /// Reads now, and what `watching` names; `before` is the last reading, whose files that never change are
    /// kept.
    pub fn read(supervisor: &Supervisor, watching: &Watching, before: &Snapshot) -> Snapshot {
        let store = supervisor.session().store();
        let known = before.queue.as_deref().unwrap_or_default();
        let fresh = |d: &&Arc<Defined>| d.at.elapsed() < DEFINITIONS_EVERY;
        let defined = || {
            let kept = before.defined.as_ref().filter(fresh).cloned();
            kept.unwrap_or_else(|| Arc::new(Defined::now(supervisor)))
        };
        let defined = watching.definitions.then(defined);
        let in_use = || {
            let read = defined.as_ref().and_then(|d| d.read.as_ref().ok());
            let checks = read.map(|d| supervisor.checked(&d.config, &d.source));
            InUse {
                checks: checks.unwrap_or_default(),
                locks: supervisor.locks(),
            }
        };
        let diagnosis = |commands: &Arc<Commands>| {
            let known = before.diagnosis.as_ref();
            let kept = known.filter(|d| d.at.elapsed() < DEFINITIONS_EVERY);
            let now = || Arc::new(Diagnosis::now(supervisor, commands));
            kept.cloned().unwrap_or_else(now)
        };
        let status = Some(facts::overview(supervisor.session()));
        let queue = facts::queue(store, known);
        // Last, right before what is watched of one of them: they are shown side by side.
        let runs = facts::run_list(store, &before.runs);
        let integrity = || {
            let known = before.integrity.clone().unwrap_or_default();
            facts::integrity(store, &runs, &known, HASHING)
        };
        let validated = |v: &Arc<Validate>| {
            let done = before.validated.as_ref().filter(|b| b.n == v.n);
            let now = || Arc::new(v.now(supervisor));
            done.cloned().unwrap_or_else(now)
        };
        let places = |n: u64| {
            let done = before.places.as_ref().filter(|(was, _)| *was == n);
            let now = || (n, Arc::new(facts::places(supervisor.session())));
            done.cloned().unwrap_or_else(now)
        };
        Snapshot {
            places: watching.places.map(places),
            validated: watching.validate.as_ref().map(validated),
            diagnosis: watching.health.as_ref().map(diagnosis),
            integrity: watching.health.is_some().then(integrity),
            in_use: watching.in_use.then(in_use),
            status,
            queue,
            runs,
            watched: (watching.output.as_ref()).map(|w| watched(store, w, before.watched.as_ref())),
            record: (watching.record.as_ref()).map(|r| record(store, r, before.record.as_ref())),
            defined,
            probes: watching
                .probes
                .then(|| Arc::new(Probes::now(supervisor, before.probes.as_ref()))),
            reminders: watching.obligations.then(|| facts::reminders(store)),
        }
    }

    fn in_state(&self, state: RunState) -> usize {
        let runs = self.status.iter().flat_map(|s| &s.active);
        runs.filter(|r| r.state == state).count()
    }

    pub(crate) fn running(&self) -> usize {
        self.in_state(RunState::Running)
    }

    pub(crate) fn blocked(&self) -> usize {
        self.in_state(RunState::Blocked)
    }

    pub(crate) fn obligations(&self) -> usize {
        match self.status.as_ref().map(|s| &s.obligations) {
            Some(Obligations::Open(list)) => list.len(),
            _ => 0,
        }
    }

    /// What is wrong with the state dir's contents, and needs a look: a line for each.
    pub(crate) fn wrong(&self) -> Vec<String> {
        let Some(s) = &self.status else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in &s.sensitive_leftovers {
            let why = l.detail.as_ref().map(|d| format!(" ({d})"));
            out.push(format!(
                "sensitive artifact not deleted: run {} step {} {}{}",
                l.run,
                l.n,
                l.name,
                why.unwrap_or_default()
            ));
        }
        out.extend(s.unreadable_runs.iter().map(Unreadable::line));
        let active = s.active_unreadable.iter().map(Unreadable::line);
        let active: Vec<_> = active.filter(|l| !out.contains(l)).collect();
        out.extend(active);
        for u in &s.unverified_recovery {
            let run = u.run.as_deref().unwrap_or("(runs directory)");
            out.push(format!(
                "run {run}: sensitive artifacts and hand-off files not deleted: {}",
                u.reason
            ));
        }
        let queue = s.queue_error.iter().map(|e| format!("the queue: {e}"));
        let lock = s.lock_error.iter().map(|e| format!("console.lock: {e}"));
        out.extend(queue.chain(lock));
        if let Obligations::Unreadable { error } = &s.obligations {
            out.push(format!("the obligations: {error}"));
        }
        out
    }

    /// How much waits for the human.
    pub(crate) fn waiting(&self, supervisor: &Supervisor) -> usize {
        let flows = supervisor.flows();
        let asked = supervisor.questions();
        let asked = asked.iter().filter(|a| a.about == About::Flow).count();
        let terminal = |p: &Phase| matches!(p, Phase::Terminal { .. });
        let live = flows.iter().filter(|f| f.ended.is_none());
        let terminals = live.clone().filter(|f| terminal(&f.phase)).count();
        let open = |run: &String| {
            let kind = FlowKind::Offer(run.clone());
            live.clone().any(|f| f.kind == kind)
        };
        let offers = supervisor.offers();
        asked + terminals + offers.iter().filter(|r| !open(r)).count()
    }
}

struct Shared {
    at: Mutex<At>,
    changed: Condvar,
}

struct At {
    seen: Arc<Snapshot>,
    watching: Watching,
    /// The human watches something else: it is read at once.
    now: bool,
    stop: bool,
    /// When a new entry of the queue plays the sound.
    sound: QueueSound,
}

impl Shared {
    fn at(&self) -> MutexGuard<'_, At> {
        self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Reads again and again on a thread of its own until it is dropped. It also removes the cancel
/// requests nobody takes (D107).
pub struct Reader {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    /// Starts reading. `play` is called for a new entry of the queue, as `sound` says (spec 17.8).
    pub fn start(
        supervisor: Arc<Supervisor>,
        sound: QueueSound,
        play: impl Fn() + Send + 'static,
    ) -> std::io::Result<Reader> {
        let at = At {
            seen: Arc::default(),
            watching: Watching::default(),
            now: false,
            stop: false,
            sound,
        };
        let shared = Arc::new(Shared {
            at: Mutex::new(at),
            changed: Condvar::new(),
        });
        let theirs = Arc::clone(&shared);
        let run = move || {
            let mut listener = Listener::default();
            loop {
                let began = Instant::now();
                supervisor.sweep();
                let (watching, before) = {
                    let mut at = theirs.at();
                    at.now = false;
                    (at.watching.clone(), Arc::clone(&at.seen))
                };
                let seen = Snapshot::read(&supervisor, &watching, &before);
                let sound = theirs.at().sound;
                if listener.hears(&seen.queue, sound) {
                    play();
                }
                // A state dir that takes long to read is read less often.
                let pause = EVERY.max(began.elapsed() * 3);
                let mut at = theirs.at();
                at.seen = Arc::new(seen);
                let idle = |at: &mut At| !at.stop && !at.now;
                let wait = theirs.changed.wait_timeout_while(at, pause, idle);
                if wait.unwrap_or_else(PoisonError::into_inner).0.stop {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("read".into()).spawn(run)?;
        Ok(Reader {
            shared,
            thread: Some(thread),
        })
    }

    /// The last reading.
    pub fn seen(&self) -> Arc<Snapshot> {
        Arc::clone(&self.shared.at().seen)
    }

    /// When a new entry of the queue plays the sound from now on.
    pub fn sound(&self, sound: QueueSound) {
        self.shared.at().sound = sound;
    }

    /// What the human looks at from now on.
    pub fn watch(&self, watching: Watching) {
        let mut at = self.shared.at();
        if at.watching == watching {
            return;
        }
        at.watching = watching;
        at.now = true;
        self.shared.changed.notify_all();
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.at().stop = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::testing::Operated;

    /// Waits until a reading has `n` entries of the queue.
    fn until(reader: &Reader, n: usize) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let seen = reader.seen();
            // Before the first reading there is no status.
            if seen.status.is_some() && seen.queue.as_ref().is_ok_and(|q| q.len() == n) {
                return;
            }
            assert!(Instant::now() < end, "no {n} entries");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_new_entry_plays_the_sound_and_one_from_before_does_not_d197() {
        let Some(o) = Operated::new("sound") else {
            return;
        };
        o.f.queue(1, "true");
        let played = Arc::<AtomicUsize>::default();
        let theirs = Arc::clone(&played);
        let play = move || {
            theirs.fetch_add(1, Ordering::SeqCst);
        };
        let reader = Reader::start(Arc::clone(&o.s), QueueSound::Every, play);
        let reader = reader.unwrap_or_else(|e| panic!("{e}"));
        // A reading is there to see only after it was heard.
        until(&reader, 1);
        assert_eq!(played.load(Ordering::SeqCst), 0);
        o.f.queue(2, "true");
        until(&reader, 2);
        assert_eq!(played.load(Ordering::SeqCst), 1);
        reader.sound(QueueSound::First);
        o.f.queue(3, "true");
        until(&reader, 3);
        assert_eq!(played.load(Ordering::SeqCst), 1, "the queue was not empty");
    }
}
