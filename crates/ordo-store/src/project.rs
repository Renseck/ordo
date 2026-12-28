//! One project's state dir: the queue, run journals, records and the collision check (spec
//! section 4.3).
//!
//! Queue entries change state by atomic renames, so withdrawing and taking cannot both succeed:
//! `queue/<id>.json` (queued), `queue/<id>.withdrawn.json` (withdrawn by the agent),
//! `queue/<id>.taken.json` (taken by the operator client until its run's `created` event is
//! written).

use std::collections::BTreeSet;
use std::io::{self, BufRead, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ordo_model::RunRecord;
use serde::{Deserialize, Serialize};

use crate::files::{free_id, random_hex, write_atomic};
use crate::root::{named, same_folder};

/// A journal event: `t`, `mono_ms`, `ev` and event-specific fields (spec section 12.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// UTC, RFC 3339 with milliseconds.
    pub t: String,
    /// Milliseconds since the operator client's monotonic start of the run.
    pub mono_ms: u64,
    /// The event kind, e.g. `created`, `step-ended`, `ended`.
    pub ev: String,
    /// The event's fields.
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

impl Event {
    /// A string field, when present.
    pub fn str_field(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(serde_json::Value::as_str)
    }
}

/// A queue entry's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    /// Waiting for the human.
    Queued,
    /// Withdrawn by the agent.
    Withdrawn,
    /// Taken by an operator client.
    Taken,
    /// No queue file (never queued, or its run exists).
    Absent,
}

/// The repo roots seen for a project id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFile {
    /// The project id.
    pub id: String,
    /// Roots, in the order first seen.
    pub roots: Vec<Root>,
}

/// One repo root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    /// The root path.
    pub path: String,
    /// When it was first seen.
    pub first_seen: String,
}

/// A root that is neither the first, nor listed, nor a declared clone (exit 13).
#[derive(Debug, thiserror::Error)]
#[error("project id {id} is already used by {known}; {root} is not a declared clone{clones}")]
pub struct Collision {
    /// The project id.
    pub id: String,
    /// The roots already seen.
    pub known: String,
    /// The root refused.
    pub root: String,
    /// What is wrong with the declared clones; empty when nothing is.
    pub clones: String,
}

/// A project's state dir.
#[derive(Debug, Clone)]
pub struct ProjectStore {
    dir: PathBuf,
    /// The runs made through this value and its clones; `None` when nobody asked.
    made: Option<Arc<Mutex<Vec<String>>>>,
}

impl ProjectStore {
    /// The store at `dir` (`<root>/projects/<id>`). Nothing is created until a write.
    pub fn new(dir: PathBuf) -> ProjectStore {
        ProjectStore { dir, made: None }
    }

    /// The same store, noting the runs made through it.
    pub fn noting(&self) -> ProjectStore {
        ProjectStore {
            dir: self.dir.clone(),
            made: Some(Arc::default()),
        }
    }

    fn note(&self, change: impl FnOnce(&mut Vec<String>)) {
        if let Some(made) = &self.made {
            change(&mut made.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// The runs made through a [`ProjectStore::noting`] store, in order.
    pub fn noted(&self) -> Vec<String> {
        let made = self.made.as_ref().map(|m| m.lock());
        made.map(|m| m.unwrap_or_else(PoisonError::into_inner).clone())
            .unwrap_or_default()
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `tmp/`, for atomic writes and probes.
    pub fn tmp(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    fn queue_path(&self, id: &str, state: &str) -> PathBuf {
        self.dir.join("queue").join(format!("{id}{state}.json"))
    }

    /// Queues a new submission under an id that no entry has; that id. Two agents can draw the same
    /// one at the same time: a file in `tmp/` says whose it is until the entry is written.
    pub fn enqueue_new(&self, bytes: &[u8]) -> io::Result<String> {
        std::fs::create_dir_all(self.tmp())?;
        let hold = |id: &str| self.tmp().join(format!("{id}.id"));
        let mut free = |id: &str| {
            let mut new = std::fs::OpenOptions::new();
            match new.write(true).create_new(true).open(hold(id)) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
                Err(e) => return Err(e),
            }
            let states = ["", ".withdrawn", ".taken"];
            let used = states.iter().any(|s| self.queue_path(id, s).exists());
            if used {
                std::fs::remove_file(hold(id))?;
            }
            Ok(!used)
        };
        let id = free_id('s', &mut || random_hex(2), &mut free)?;
        let queued = self.enqueue(&id, bytes);
        let _ = std::fs::remove_file(hold(&id));
        queued.map(|()| id)
    }

    /// An id for a new run: no run has it, and this process gave it to no other. The run is made
    /// only once the human approved the text that names it.
    pub fn new_run_id(&self) -> io::Result<String> {
        static GIVEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        let mut free = |id: &str| {
            let mut given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(!self.run_dir(id).exists() && given.insert(id.to_owned()))
        };
        free_id('r', &mut || random_hex(2), &mut free)
    }

    /// An id for a new refresh, which no line of the history has.
    pub fn new_refresh_id(&self) -> io::Result<String> {
        let known = std::fs::read(self.refreshes_path()).unwrap_or_default();
        let known = String::from_utf8_lossy(&known);
        let mut free = |id: &str| Ok(!known.contains(id));
        free_id('f', &mut || random_hex(2), &mut free)
    }

    /// Writes a submission into the queue.
    pub fn enqueue(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        write_atomic(&self.tmp(), &self.queue_path(id, ""), bytes)
    }

    /// Every queue entry with its state, oldest first.
    pub fn queue_entries(&self) -> io::Result<Vec<(String, QueueState)>> {
        let entries = match std::fs::read_dir(self.dir.join("queue")) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let Some(name) = name.strip_suffix(".json") else {
                continue;
            };
            let (id, state) = match name.split_once('.') {
                None => (name, QueueState::Queued),
                Some((id, "taken")) => (id, QueueState::Taken),
                Some((id, "withdrawn")) => (id, QueueState::Withdrawn),
                Some(_) => continue,
            };
            out.push((id.to_owned(), state));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn entries_in(&self, state: QueueState) -> io::Result<Vec<String>> {
        let all = self.queue_entries()?.into_iter();
        Ok(all.filter(|(_, s)| *s == state).map(|(id, _)| id).collect())
    }

    /// Reads the file of a queue entry in this state.
    pub fn read_entry(&self, id: &str, state: QueueState) -> io::Result<Vec<u8>> {
        let suffix = match state {
            QueueState::Queued => "",
            QueueState::Taken => ".taken",
            QueueState::Withdrawn => ".withdrawn",
            QueueState::Absent => return Err(io::ErrorKind::NotFound.into()),
        };
        std::fs::read(self.queue_path(id, suffix))
    }

    /// The queued submission ids, oldest first.
    pub fn queued(&self) -> io::Result<Vec<String>> {
        self.entries_in(QueueState::Queued)
    }

    /// The state of queue entry `id`.
    pub fn queue_state(&self, id: &str) -> QueueState {
        let states = [
            ("", QueueState::Queued),
            (".withdrawn", QueueState::Withdrawn),
            (".taken", QueueState::Taken),
        ];
        states
            .into_iter()
            .find(|(suffix, _)| self.queue_path(id, suffix).is_file())
            .map_or(QueueState::Absent, |(_, state)| state)
    }

    /// Reads a queued submission's bytes (without taking it).
    pub fn read_queued(&self, id: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.queue_path(id, ""))
    }

    /// Withdraws a queued submission; `NotFound` when it is not queued (taken, withdrawn, absent).
    pub fn withdraw(&self, id: &str) -> io::Result<()> {
        std::fs::rename(self.queue_path(id, ""), self.queue_path(id, ".withdrawn"))
    }

    /// Takes a queued submission and returns its bytes as they were when taken; `NotFound` when
    /// it was withdrawn or taken meanwhile.
    pub fn take(&self, id: &str) -> io::Result<Vec<u8>> {
        let taken = self.queue_path(id, ".taken");
        std::fs::rename(self.queue_path(id, ""), &taken)?;
        std::fs::read(taken)
    }

    /// Removes the taken entry once its run's `created` event is written.
    pub fn finish_take(&self, id: &str) -> io::Result<()> {
        std::fs::remove_file(self.queue_path(id, ".taken"))
    }

    /// Taken entries without a run (left by a crash between take and run creation).
    pub fn orphaned_takes(&self) -> io::Result<Vec<String>> {
        self.entries_in(QueueState::Taken)
    }

    /// A run's directory.
    pub fn run_dir(&self, run: &str) -> PathBuf {
        self.dir.join("runs").join(run)
    }

    /// Creates a new run's directory; fails when it exists.
    pub fn create_run(&self, run: &str) -> io::Result<PathBuf> {
        let dir = self.run_dir(run);
        std::fs::create_dir_all(self.dir.join("runs"))?;
        // Noted first: whoever sees the run finds it noted.
        self.note(|made| made.push(run.to_owned()));
        let created = std::fs::create_dir(&dir);
        if created.is_err() {
            self.note(|made| made.retain(|r| r != run));
        }
        created.map(|()| dir)
    }

    /// Every run id, oldest first.
    pub fn runs(&self) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(self.dir.join("runs")) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                ids.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Appends one event to a run's journal and flushes it to disk. A last line without its
    /// newline (an append that a crash or a full disk cut short) is cut off first: behind it the
    /// new line would make one that does not parse (D138).
    ///
    /// Two processes can append to one journal: the operator client, which holds
    /// `console.lock`, and `ordo release`, which does not. Each append holds the run's
    /// `events.lock` from its look at the last line to its own newline, so a line without a
    /// newline is never one that is still being written.
    pub fn append_event(&self, run: &str, event: &Event) -> io::Result<()> {
        let dir = self.run_dir(run);
        append_line(&dir.join("events.jsonl"), &dir.join("events.lock"), event)
    }

    /// A run's journal. A last line without its newline (torn by a crash) is skipped; a complete
    /// line that does not parse is an error.
    pub fn events(&self, run: &str) -> io::Result<Vec<Event>> {
        let f = std::fs::File::open(self.run_dir(run).join("events.jsonl"))?;
        let mut reader = io::BufReader::new(f);
        let mut events = Vec::new();
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                break;
            }
            if !line.ends_with('\n') {
                break;
            }
            let event: Event = serde_json::from_str(line.trim_end()).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("events.jsonl: {e}"))
            })?;
            events.push(event);
        }
        Ok(events)
    }

    /// The run created from submission `sub`, if any (its `created` event names it).
    pub fn run_for_submission(&self, sub: &str) -> io::Result<Option<String>> {
        for run in self.runs()? {
            let Ok(events) = self.events(&run) else {
                continue;
            };
            let created = events.first().filter(|e| e.ev == "created");
            if created.and_then(|e| e.str_field("submission")) == Some(sub) {
                return Ok(Some(run));
            }
        }
        Ok(None)
    }

    /// Writes `record.json` atomically.
    pub fn write_record(&self, record: &RunRecord) -> io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
        bytes.push(b'\n');
        let path = self.run_dir(&record.run).join("record.json");
        write_atomic(&self.tmp(), &path, &bytes)
    }

    /// Writes the run's approval document as history, `approval.json` (D47, D85): the exact
    /// bytes whose sha256 the human approved.
    pub fn write_approval(&self, run: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.run_dir(run).join("approval.json");
        write_atomic(&self.tmp(), &path, bytes)
    }

    /// Writes the refresh document that a run was approved with, `refresh.json` (D146): the exact
    /// bytes whose sha256 the human approved. It is history, never authority.
    pub fn write_refresh(&self, run: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.run_dir(run).join("refresh.json");
        write_atomic(&self.tmp(), &path, bytes)
    }

    /// Reads `approval.json`; `Ok(None)` when the run has none.
    pub fn read_approval(&self, run: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.run_dir(run).join("approval.json")) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Reads `record.json`; `Ok(None)` when the run has none yet.
    pub fn read_record(&self, run: &str) -> io::Result<Option<RunRecord>> {
        let path = self.run_dir(run).join("record.json");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("record.json: {e}")))
    }

    /// The roots `project.json` has (spec 4.3).
    pub fn roots(&self) -> io::Result<ProjectFile> {
        let text = std::fs::read_to_string(self.dir.join("project.json"))?;
        serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// The collision check: accepts `root`, an absolute path, when it is the first, already
    /// listed, or in `clones`, in whatever spelling (D182); records a new one; otherwise refuses
    /// naming the known roots.
    pub fn check_root(
        &self,
        id: &str,
        root: &Path,
        clones: &[String],
        now: &str,
    ) -> Result<(), CheckRootError> {
        let (mut file, listed) = self.look_at_root(id, root, clones)?;
        if listed {
            return Ok(());
        }
        let path = root.to_str().ok_or(CheckRootError::NotUnicode)?.to_owned();
        file.roots.push(Root {
            path,
            first_seen: now.into(),
        });
        let mut bytes = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        bytes.push(b'\n');
        write_atomic(&self.tmp(), &self.dir.join("project.json"), &bytes)?;
        Ok(())
    }

    /// What [`ProjectStore::check_root`] would say, without recording anything.
    pub fn would_accept(
        &self,
        id: &str,
        root: &Path,
        clones: &[String],
    ) -> Result<(), CheckRootError> {
        self.look_at_root(id, root, clones).map(drop)
    }

    /// The file, and whether it has `root` already; an error when `root` is refused.
    fn look_at_root(
        &self,
        id: &str,
        root: &Path,
        clones: &[String],
    ) -> Result<(ProjectFile, bool), CheckRootError> {
        // As text it would be the same as another one.
        let shown = root.to_str().ok_or(CheckRootError::NotUnicode)?;
        let file = match std::fs::read_to_string(self.dir.join("project.json")) {
            Ok(t) => serde_json::from_str::<ProjectFile>(&t)
                .map_err(|e| CheckRootError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => ProjectFile {
                id: id.into(),
                roots: Vec::new(),
            },
            Err(e) => return Err(CheckRootError::Io(e)),
        };
        let is_root = |path: &str| same_folder(Path::new(path), root);
        if file.roots.iter().any(|r| is_root(&r.path)) {
            return Ok((file, true));
        }
        if file.roots.is_empty() || clones.iter().any(|c| is_root(c)) {
            return Ok((file, false));
        }
        let known: Vec<_> = file.roots.iter().map(|r| named(&r.path)).collect();
        let relative = clones.iter().filter(|c| !Path::new(c).is_absolute());
        let relative: Vec<_> = relative.map(|c| named(c)).collect();
        let clones = match relative.is_empty() {
            true => String::new(),
            false => format!("; [[clones]] has {}", relative.join(", ")),
        };
        Err(CheckRootError::Collision(Collision {
            id: id.into(),
            known: known.join(", "),
            root: shown.into(),
            clones,
        }))
    }
}

/// Why [`ProjectStore::check_root`] refused.
#[derive(Debug, thiserror::Error)]
pub enum CheckRootError {
    /// Another root uses this id.
    #[error(transparent)]
    Collision(#[from] Collision),
    /// The root cannot be stored as text.
    #[error("the path of this folder is not valid Unicode, and ordo stores it as text")]
    NotUnicode,
    /// `project.json` could not be read or written.
    #[error("project.json: {0}")]
    Io(#[from] io::Error),
}

/// Appends `line` to the file at `path` and flushes it to disk, under the lock at `lock`; a last
/// line without its newline is cut off first (D138).
pub(crate) fn append_line(path: &Path, lock: &Path, line: &impl Serialize) -> io::Result<()> {
    append_with(path, lock, line, |f, line, _| write_flushed(f, line))
}

/// Writes `line` and flushes it to disk.
pub(crate) fn write_flushed(f: &mut std::fs::File, line: &[u8]) -> io::Result<()> {
    f.write_all(line)?;
    f.sync_data()
}

/// As [`append_line`], with `write` for the writing, under the lock. It gets the length of the file
/// too, as it is once a torn line was cut off.
pub(crate) fn append_with(
    path: &Path,
    lock: &Path,
    line: &impl Serialize,
    write: impl FnOnce(&mut std::fs::File, &[u8], u64) -> io::Result<()>,
) -> io::Result<()> {
    let mut line = serde_json::to_vec(line).map_err(io::Error::other)?;
    line.push(b'\n');
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(false);
    // Held until it is dropped.
    let lock = open.open(lock)?;
    cut_torn_line(path, lock.lock())?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let whole = f.metadata()?.len();
    write(&mut f, &line, whole)
}

/// Cuts a last line without its newline off the journal. Where the file system has no locks
/// (`held`) nothing is cut, and a torn line refuses the append.
fn cut_torn_line(journal: &Path, held: io::Result<()>) -> io::Result<()> {
    let mut f = match std::fs::File::open(journal) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let (len, whole) = whole_lines(&mut f)?;
    if whole == len {
        return Ok(());
    }
    held?;
    let f = std::fs::OpenOptions::new().write(true).open(journal)?;
    f.set_len(whole)
}

/// The length of a journal, and of its whole lines only.
fn whole_lines(f: &mut std::fs::File) -> io::Result<(u64, u64)> {
    const BLOCK: u64 = 4096;
    let len = f.metadata()?.len();
    let mut end = len;
    while end > 0 {
        let start = end.saturating_sub(BLOCK);
        let mut block = Vec::new();
        f.seek(io::SeekFrom::Start(start))?;
        Read::take(&mut *f, end - start).read_to_end(&mut block)?;
        if let Some(at) = block.iter().rposition(|b| *b == b'\n') {
            return Ok((len, start + at as u64 + 1));
        }
        end = start;
    }
    Ok((len, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> ProjectStore {
        let dir = std::env::temp_dir().join(format!("ordo-store-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ProjectStore::new(dir)
    }

    fn event(ev: &str, fields: serde_json::Value) -> Event {
        Event {
            t: "2026-12-19T00:00:00.000Z".into(),
            mono_ms: 0,
            ev: ev.into(),
            fields: fields.as_object().cloned().unwrap_or_default(),
        }
    }

    #[test]
    fn a_new_submission_has_an_id_of_its_own_and_leaves_no_file_behind() {
        let s = store("enqueue-new");
        let queue = |text: &str| s.enqueue_new(text.as_bytes());
        let ids = ["one", "two"].map(|t| queue(t).unwrap_or_else(|e| panic!("{e}")));
        assert_ne!(ids[0], ids[1]);
        assert_eq!(s.queued().map(|q| q.len()).ok(), Some(2));
        let left = std::fs::read_dir(s.tmp()).map(Iterator::count);
        assert_eq!(left.ok(), Some(0));
        let run = s.new_run_id().unwrap_or_else(|e| panic!("{e}"));
        assert!(crate::files::is_id('r', &run) && !s.run_dir(&run).exists());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn withdraw_and_take_exclude_each_other() {
        let s = store("queue");
        s.enqueue("s-1", b"one").unwrap_or_else(|e| panic!("{e}"));
        s.enqueue("s-2", b"two").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.queued().unwrap_or_default(), ["s-1", "s-2"]);
        s.withdraw("s-1").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.queue_state("s-1"), QueueState::Withdrawn);
        assert!(s.take("s-1").is_err());
        assert_eq!(s.take("s-2").ok(), Some(b"two".to_vec()));
        assert!(s.withdraw("s-2").is_err());
        assert_eq!(s.queue_state("s-2"), QueueState::Taken);
        assert_eq!(s.orphaned_takes().unwrap_or_default(), ["s-2"]);
        s.finish_take("s-2").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.queue_state("s-2"), QueueState::Absent);
        assert!(s.queued().unwrap_or_default().is_empty());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn the_journal_skips_a_torn_last_line_and_finds_the_submission() {
        let s = store("journal");
        s.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        let created = event("created", serde_json::json!({"submission": "s-9"}));
        s.append_event("r-1", &created)
            .unwrap_or_else(|e| panic!("{e}"));
        let path = s.run_dir("r-1").join("events.jsonl");
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap_or_else(|e| panic!("{e}"));
        f.write_all(b"{\"t\":\"torn")
            .unwrap_or_else(|e| panic!("{e}"));
        drop(f);
        let events = s.events("r-1").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(events, [created]);
        assert_eq!(
            s.run_for_submission("s-9").ok().flatten().as_deref(),
            Some("r-1")
        );
        assert!(s.create_run("r-1").is_err());
        assert_eq!(s.runs().unwrap_or_default(), ["r-1"]);
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn an_append_cuts_a_torn_last_line_off_first_d138() {
        let s = store("torn");
        s.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        let path = s.run_dir("r-1").join("events.jsonl");
        let append = |ev: &str| {
            let e = event(ev, serde_json::json!({}));
            s.append_event("r-1", &e).unwrap_or_else(|e| panic!("{e}"));
        };
        let tear = |torn: &[u8]| {
            let f = std::fs::OpenOptions::new().append(true).open(&path);
            let done = f.and_then(|mut f| f.write_all(torn));
            done.unwrap_or_else(|e| panic!("{e}"));
        };
        // Torn at the very first line, after a whole one, and longer than one read back.
        std::fs::write(&path, "{\"t\":").unwrap_or_else(|e| panic!("{e}"));
        append("one");
        tear(b"{\"t\":\"torn");
        append("two");
        tear(&vec![b'x'; 10_000]);
        append("three");
        let events = s.events("r-1").unwrap_or_else(|e| panic!("{e}"));
        let names: Vec<&str> = events.iter().map(|e| e.ev.as_str()).collect();
        assert_eq!(names, ["one", "two", "three"]);
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn appends_at_the_same_time_lose_no_line_and_cut_none_d138() {
        let s = store("together");
        s.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        std::thread::scope(|scope| {
            for n in 0..4 {
                let s = &s;
                scope.spawn(move || {
                    for i in 0..10 {
                        let e = event(&format!("e{n}-{i}"), serde_json::json!({}));
                        s.append_event("r-1", &e).unwrap_or_else(|e| panic!("{e}"));
                    }
                });
            }
        });
        let events = s.events("r-1").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(events.len(), 40);
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_queue_that_cannot_be_listed_is_an_error_and_an_absent_one_is_empty() {
        let s = store("queue-file");
        assert_eq!(s.orphaned_takes().ok(), Some(Vec::new()));
        std::fs::create_dir_all(s.dir()).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(s.dir().join("queue"), "").unwrap_or_else(|e| panic!("{e}"));
        assert!(s.orphaned_takes().is_err());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    const NOW: &str = "2026-12-19T00:00:00.000Z";

    /// A store, and folders `a` and `b` beside its files.
    fn with_folders(tag: &str) -> (ProjectStore, std::path::PathBuf, std::path::PathBuf) {
        let s = store(tag);
        let _ = std::fs::remove_dir_all(s.dir());
        let dir = crate::root::absolute(s.dir()).unwrap_or_else(|e| panic!("{e}"));
        let (a, b) = (dir.join("a"), dir.join("b"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap_or_else(|e| panic!("{e}"));
        }
        (s, a, b)
    }

    fn roots(s: &ProjectStore) -> Vec<String> {
        let file = s.roots().unwrap_or_else(|e| panic!("{e}"));
        file.roots.into_iter().map(|r| r.path).collect()
    }

    /// What a refusal says.
    fn refusal(r: Result<(), CheckRootError>) -> String {
        match r {
            Err(e @ CheckRootError::Collision(_)) => e.to_string(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_new_root_is_refused_unless_first_listed_or_a_declared_clone() {
        let (s, a, b) = with_folders("roots");
        let text = |p: &Path| p.display().to_string();
        assert!(s.would_accept("p", &a, &[]).is_ok());
        assert!(
            !s.dir().join("project.json").exists(),
            "a look records nothing"
        );
        assert!(s.check_root("p", &a, &[], NOW).is_ok());
        assert!(s.check_root("p", &a, &[], NOW).is_ok());
        for refused in [
            s.would_accept("p", &b, &[]),
            s.check_root("p", &b, &[], NOW),
        ] {
            let why = refusal(refused);
            assert!(why.contains(&text(&a)) && why.contains(&text(&b)), "{why}");
        }
        // Another folder that is declared does not let this one in.
        refusal(s.check_root("p", &b, &[text(&s.dir().join("c"))], NOW));
        assert_eq!(roots(&s), [text(&a)]);
        assert!(
            s.check_root("p", &b, &[format!("{}/", text(&b))], NOW)
                .is_ok()
        );
        assert!(s.check_root("p", &b, &[], NOW).is_ok());
        assert_eq!(roots(&s), [text(&a), text(&b)]);
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_root_in_another_spelling_is_accepted_and_gets_no_second_entry() {
        let (s, a, _) = with_folders("spelling");
        let stored = a.display().to_string().replace('\\', "/") + "/";
        assert!(s.check_root("p", Path::new(&stored), &[], NOW).is_ok());
        assert!(s.check_root("p", &a, &[], NOW).is_ok());
        assert_eq!(roots(&s), [stored]);
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_relative_root_or_clone_fits_no_folder_and_the_refusal_names_it() {
        let (s, a, _) = with_folders("relative");
        let file = r#"{"id":"p","roots":[{"path":".","first_seen":"2026-12-19T00:00:00.000Z"}]}"#;
        std::fs::write(s.dir().join("project.json"), file).unwrap_or_else(|e| panic!("{e}"));
        let here = std::env::current_dir().unwrap_or_else(|e| panic!("{e}"));
        for root in [&a, &here] {
            let why = refusal(s.check_root("p", root, &["a".to_owned(), "../x".to_owned()], NOW));
            assert!(
                why.contains(r#"already used by "." (not absolute"#),
                "{why}"
            );
            assert!(why.contains(r#"[[clones]] has "a" (not absolute"#), "{why}");
        }
        assert_eq!(roots(&s), ["."]);
        // The way out is to declare the folder.
        assert!(
            s.check_root("p", &a, &[a.display().to_string()], NOW)
                .is_ok()
        );
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_root_that_is_gone_still_keeps_another_folder_out() {
        let (s, a, b) = with_folders("gone-root");
        assert!(s.check_root("p", &a, &[], NOW).is_ok());
        std::fs::remove_dir(&a).unwrap_or_else(|e| panic!("{e}"));
        refusal(s.check_root("p", &b, &[], NOW));
        assert!(s.check_root("p", &a, &[], NOW).is_ok());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_root_that_is_no_text_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let (s, _, _) = with_folders("no-text");
        let root = Path::new(std::ffi::OsStr::from_bytes(b"/a\xff"));
        let refused = s.check_root("p", root, &[], NOW);
        assert!(matches!(refused, Err(CheckRootError::NotUnicode)));
        let _ = std::fs::remove_dir_all(s.dir());
    }
}
