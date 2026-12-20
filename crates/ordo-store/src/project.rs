//! One project's state dir: the queue, run journals, records and the collision check (spec
//! section 4.3).
//!
//! Queue entries change state by atomic renames, so withdrawing and taking cannot both succeed:
//! `queue/<id>.json` (queued), `queue/<id>.withdrawn.json` (withdrawn by the agent),
//! `queue/<id>.taken.json` (taken by the operator client until its run's `created` event is
//! written).

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use ordo_model::RunRecord;
use serde::{Deserialize, Serialize};

use crate::files::write_atomic;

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
#[error("project id {id} is already used by {known}; {root} is not a declared clone")]
pub struct Collision {
    /// The project id.
    pub id: String,
    /// The roots already seen.
    pub known: String,
    /// The root refused.
    pub root: String,
}

/// A project's state dir.
#[derive(Debug, Clone)]
pub struct ProjectStore {
    dir: PathBuf,
}

impl ProjectStore {
    /// The store at `dir` (`<root>/projects/<id>`). Nothing is created until a write.
    pub fn new(dir: PathBuf) -> ProjectStore {
        ProjectStore { dir }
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

    /// Writes a submission into the queue.
    pub fn enqueue(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        write_atomic(&self.tmp(), &self.queue_path(id, ""), bytes)
    }

    /// The queued submission ids, oldest first.
    pub fn queued(&self) -> io::Result<Vec<String>> {
        let dir = self.dir.join("queue");
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json") else {
                continue;
            };
            if id.contains('.') {
                continue;
            }
            ids.push(id.to_owned());
        }
        ids.sort();
        Ok(ids)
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
        let dir = self.dir.join("queue");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut ids = Vec::new();
        for entry in entries {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".taken.json") {
                ids.push(id.to_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// A run's directory.
    pub fn run_dir(&self, run: &str) -> PathBuf {
        self.dir.join("runs").join(run)
    }

    /// Creates a new run's directory; fails when it exists.
    pub fn create_run(&self, run: &str) -> io::Result<PathBuf> {
        let dir = self.run_dir(run);
        std::fs::create_dir_all(self.dir.join("runs"))?;
        std::fs::create_dir(&dir)?;
        Ok(dir)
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

    /// Appends one event to a run's journal and flushes it to disk.
    pub fn append_event(&self, run: &str, event: &Event) -> io::Result<()> {
        let mut line = serde_json::to_vec(event).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.run_dir(run).join("events.jsonl"))?;
        f.write_all(&line)?;
        f.sync_data()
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

    /// The collision check: accepts `root` when it is the first, already listed, or in
    /// `clones`; records it; otherwise refuses naming the known roots.
    pub fn check_root(
        &self,
        id: &str,
        root: &str,
        clones: &[String],
        now: &str,
    ) -> Result<(), CheckRootError> {
        let path = self.dir.join("project.json");
        let mut file = match std::fs::read_to_string(&path) {
            Ok(t) => serde_json::from_str::<ProjectFile>(&t).map_err(|e| {
                CheckRootError::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("project.json: {e}"),
                ))
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => ProjectFile {
                id: id.into(),
                roots: Vec::new(),
            },
            Err(e) => return Err(CheckRootError::Io(e)),
        };
        if file.roots.iter().any(|r| r.path == root) {
            return Ok(());
        }
        let allowed = file.roots.is_empty() || clones.iter().any(|c| c == root);
        if !allowed {
            let known = file
                .roots
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(CheckRootError::Collision(Collision {
                id: id.into(),
                known,
                root: root.into(),
            }));
        }
        file.roots.push(Root {
            path: root.into(),
            first_seen: now.into(),
        });
        let mut bytes = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        bytes.push(b'\n');
        write_atomic(&self.tmp(), &path, &bytes)?;
        Ok(())
    }
}

/// Why [`ProjectStore::check_root`] refused.
#[derive(Debug, thiserror::Error)]
pub enum CheckRootError {
    /// Another root uses this id.
    #[error(transparent)]
    Collision(#[from] Collision),
    /// `project.json` could not be read or written.
    #[error("project.json: {0}")]
    Io(#[from] io::Error),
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
    fn a_new_root_is_refused_unless_first_listed_or_a_declared_clone() {
        let s = store("roots");
        let now = "2026-12-19T00:00:00.000Z";
        assert!(s.check_root("p", "/a", &[], now).is_ok());
        assert!(s.check_root("p", "/a", &[], now).is_ok());
        let refused = s.check_root("p", "/b", &[], now);
        assert!(matches!(refused, Err(CheckRootError::Collision(_))));
        assert!(s.check_root("p", "/b", &["/b".into()], now).is_ok());
        assert!(s.check_root("p", "/b", &[], now).is_ok());
        let _ = std::fs::remove_dir_all(s.dir());
    }
}
