//! The history of refreshes, `refreshes.jsonl` (spec 16.7, D146, D154): one line per refresh, in
//! the order that decides which result of a probe is the newest. It is appended to and never
//! repaired: the human moves a damaged file aside.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use ordo_model::refresh::{HistoryError, RefreshLine};
use serde_json::error::Category;

use crate::project::{ProjectStore, append_with, write_flushed};

impl ProjectStore {
    /// The file.
    pub fn refreshes_path(&self) -> PathBuf {
        self.dir().join("refreshes.jsonl")
    }

    /// Appends a line and flushes it to disk. A last line that a crash cut short belongs to a
    /// refresh that never started a run; it is cut off first, as in a run's journal (D138). When
    /// this fails the line does not count, and nothing of the refresh may start.
    pub fn append_refresh(&self, line: &RefreshLine) -> io::Result<()> {
        self.append_or_undo(line, write_flushed)
    }

    /// Appends with `write`. A whole line that could not be flushed would name runs that nobody made, so
    /// what a failed write left is cut off again. A file that this made goes too: an empty one would hide
    /// that the history is missing.
    fn append_or_undo(
        &self,
        line: &RefreshLine,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        std::fs::create_dir_all(self.dir())?;
        let path = self.refreshes_path();
        let lock = self.dir().join("refreshes.lock");
        let missing = !path.exists();
        append_with(&path, &lock, line, |f, line, before| {
            let written = write(f, line);
            if written.is_err() {
                let _ = shorten(&path, before);
                if missing && before == 0 {
                    let _ = std::fs::remove_file(&path);
                }
            }
            written
        })
    }

    /// Every line, oldest first; `None` without a file. An unfinished last line is skipped. The
    /// error names the first whole line that does not parse, and holds nothing of it.
    pub fn refreshes(&self) -> Result<Option<Vec<RefreshLine>>, HistoryError> {
        let path = self.refreshes_path();
        let error = |line: Option<usize>, problem: String| HistoryError {
            path: path.to_string_lossy().into_owned(),
            line: line.and_then(|n| u64::try_from(n).ok()),
            problem,
        };
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(error(None, e.to_string())),
        };
        let whole = bytes
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        let mut lines = Vec::new();
        for (i, line) in bytes[..whole].split_inclusive(|b| *b == b'\n').enumerate() {
            let line: RefreshLine = serde_json::from_slice(line)
                .map_err(|e| error(Some(i + 1), format!("the line {}", what(&e))))?;
            lines.push(line);
        }
        Ok(Some(lines))
    }
}

/// Cuts the file at `path` back to `len`; it never makes it longer.
fn shorten(path: &Path, len: u64) -> io::Result<()> {
    let f = File::options().write(true).open(path)?;
    if f.metadata()?.len() > len {
        f.set_len(len)?;
    }
    Ok(())
}

/// What is wrong with a line. serde's own message can quote it.
fn what(e: &serde_json::Error) -> &'static str {
    match e.classify() {
        Category::Data => "is not one of a refresh that this ordo knows",
        Category::Io | Category::Syntax | Category::Eof => "is damaged",
    }
}

#[cfg(test)]
mod tests {
    use ordo_model::refresh::{REFRESH_SCHEMA, RefreshOutcome};

    use super::*;

    fn store(tag: &str) -> ProjectStore {
        let dir = std::env::temp_dir().join(format!("ordo-refreshes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ProjectStore::new(dir)
    }

    fn line(id: &str) -> RefreshLine {
        RefreshLine {
            schema: REFRESH_SCHEMA,
            id: id.into(),
            at: "2027-01-10T10:00:00.000Z".into(),
            by: "someone".into(),
            sha256: "00".into(),
            outcome: RefreshOutcome::Approved,
            runs: Vec::new(),
            not_prepared: Vec::new(),
        }
    }

    #[test]
    fn a_damaged_line_is_named_and_a_torn_last_one_is_skipped_and_then_cut_d154() {
        let s = store("lines");
        assert_eq!(s.refreshes(), Ok(None));
        let append = |id: &str| {
            let done = s.append_refresh(&line(id));
            done.unwrap_or_else(|e| panic!("{e}"));
        };
        let ids = || {
            let lines = s.refreshes().unwrap_or_else(|e| panic!("{e}"));
            let ids = lines.into_iter().flatten().map(|l| l.id);
            ids.collect::<Vec<_>>()
        };
        append("f-1");
        append("f-2");
        assert_eq!(ids(), ["f-1", "f-2"]);
        let text = std::fs::read_to_string(s.refreshes_path()).unwrap_or_default();
        let put = |text: &str| {
            std::fs::write(s.refreshes_path(), text).unwrap_or_else(|e| panic!("{e}"));
        };
        put(&format!("{text}{{\"schema\":1,\"id\":\"f-torn"));
        assert_eq!(ids(), ["f-1", "f-2"]);
        append("f-3");
        assert_eq!(ids(), ["f-1", "f-2", "f-3"]);

        let whole = std::fs::read_to_string(s.refreshes_path()).unwrap_or_default();
        for (bad, problem) in [
            ("{\"schema\":1,\"id\":\"se", "the line is damaged"),
            ("", "the line is damaged"),
            (
                "{\"secret\":1}",
                "the line is not one of a refresh that this ordo knows",
            ),
        ] {
            let mut lines: Vec<&str> = whole.lines().collect();
            lines[1] = bad;
            let damaged = format!("{}\n", lines.join("\n"));
            put(&damaged);
            let e = s.refreshes().err().unwrap_or_else(|| panic!("{bad}"));
            assert_eq!((e.line, e.problem.as_str()), (Some(2), problem));
            assert!(e.path.ends_with("refreshes.jsonl"), "{e}");
            // A later refresh is appended all the same; the damaged line stays as it is.
            append("f-4");
            let now = std::fs::read_to_string(s.refreshes_path()).unwrap_or_default();
            assert!(now.starts_with(&damaged), "{now}");
            assert_eq!(s.refreshes().err().and_then(|e| e.line), Some(2));
        }
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_line_that_could_not_be_flushed_is_taken_back_and_nothing_else_d146() {
        use std::io::Write;
        type Fails = fn(&mut File, &[u8]) -> io::Result<()>;
        let whole: Fails = |f, line| {
            f.write_all(line)?;
            Err(io::Error::other("the flush failed"))
        };
        let part: Fails = |f, line| {
            f.write_all(&line[..9])?;
            Err(io::Error::other("the disk is full"))
        };
        let nothing: Fails = |_, _| Err(io::Error::other("the write failed"));
        let s = store("flush");
        let put = s.append_refresh(&line("f-1"));
        put.unwrap_or_else(|e| panic!("{e}"));
        let good = std::fs::read(s.refreshes_path()).unwrap_or_default();
        // A torn line longer than a new one, a shorter one, and none.
        let long = format!("{{\"schema\":1,\"id\":\"{}", "f".repeat(500));
        for torn in [long.as_str(), "{\"sch", ""] {
            for write in [whole, part, nothing] {
                let before = [good.as_slice(), torn.as_bytes()].concat();
                std::fs::write(s.refreshes_path(), before).unwrap_or_else(|e| panic!("{e}"));
                assert!(s.append_or_undo(&line("f-2"), write).is_err());
                let now = std::fs::read(s.refreshes_path()).unwrap_or_default();
                assert_eq!(
                    String::from_utf8_lossy(&now),
                    String::from_utf8_lossy(&good)
                );
            }
        }
        // A file that was missing is still missing, and an empty one is not taken away.
        for write in [whole, part, nothing] {
            std::fs::remove_file(s.refreshes_path()).unwrap_or_else(|e| panic!("{e}"));
            assert!(s.append_or_undo(&line("f-2"), write).is_err());
            assert_eq!(s.refreshes(), Ok(None));
            std::fs::write(s.refreshes_path(), "").unwrap_or_else(|e| panic!("{e}"));
            assert!(s.append_or_undo(&line("f-2"), write).is_err());
            assert_eq!(s.refreshes(), Ok(Some(Vec::new())));
        }
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_history_that_cannot_be_written_or_read_is_an_error() {
        let s = store("folder");
        let made = std::fs::create_dir_all(s.refreshes_path());
        made.unwrap_or_else(|e| panic!("{e}"));
        assert!(s.append_refresh(&line("f-1")).is_err());
        let e = s.refreshes().err().unwrap_or_else(|| panic!("read"));
        assert_eq!(e.line, None);
        let _ = std::fs::remove_dir_all(s.dir());
    }
}
