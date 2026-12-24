//! Obligations (spec 11.7; D50, D90): `obligations/<name>.json` while open, with `:` encoded as
//! `%3A`; dismissals appended to `obligations/dismissed.jsonl`. They never run anything.

use std::io::{self, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::files::write_atomic;
use crate::locks::file_name;
use crate::project::ProjectStore;

/// How opening went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// It was not open.
    New,
    /// It was open: the file now names the new opener and keeps the earlier ones in
    /// `previous` (D50, warning `obligation-reopened`).
    Reopened,
}

impl ProjectStore {
    fn obligations_dir(&self) -> PathBuf {
        self.dir().join("obligations")
    }

    fn obligation_path(&self, name: &str) -> PathBuf {
        self.obligations_dir()
            .join(format!("{}.json", file_name(name)))
    }

    /// The open obligation `name`, if open.
    pub fn obligation(&self, name: &str) -> io::Result<Option<Value>> {
        match std::fs::read(self.obligation_path(name)) {
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Opens `name` for `run`'s step `step` at `at`.
    pub fn open_obligation(
        &self,
        name: &str,
        run: &str,
        step: &str,
        at: &str,
    ) -> io::Result<Opened> {
        let earlier = self.obligation(name)?;
        let mut previous: Vec<Value> = earlier
            .as_ref()
            .and_then(|e| e["previous"].as_array().cloned())
            .unwrap_or_default();
        if let Some(e) = &earlier {
            previous
                .push(json!({ "run": e["run"], "step": e["step"], "opened_at": e["opened_at"] }));
        }
        let doc = json!({ "name": name, "run": run, "step": step, "opened_at": at,
                          "previous": previous });
        let mut bytes = serde_json::to_vec_pretty(&doc).map_err(io::Error::other)?;
        bytes.push(b'\n');
        write_atomic(&self.tmp(), &self.obligation_path(name), &bytes)?;
        Ok(if earlier.is_some() {
            Opened::Reopened
        } else {
            Opened::New
        })
    }

    /// Closes `name`; `false` when it was not open (D50, warning `obligation-not-open`).
    pub fn close_obligation(&self, name: &str) -> io::Result<bool> {
        match std::fs::remove_file(self.obligation_path(name)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Every open obligation, by name.
    pub fn open_obligations(&self) -> io::Result<Vec<Value>> {
        let entries = match std::fs::read_dir(self.obligations_dir()) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let bytes = std::fs::read(&path)?;
            out.push(serde_json::from_slice(&bytes).map_err(io::Error::other)?);
        }
        out.sort_by(|a: &Value, b: &Value| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(out)
    }

    /// Dismisses the open obligation `name` with the human's note: the dismissal (with the
    /// obligation as it was) is appended to `dismissed.jsonl`, then the file is removed.
    /// `false` when it is not open.
    pub fn dismiss_obligation(
        &self,
        name: &str,
        by: &str,
        at: &str,
        note: &str,
    ) -> io::Result<bool> {
        let Some(open) = self.obligation(name)? else {
            return Ok(false);
        };
        let line = json!({ "name": name, "by": by, "at": at, "note": note, "obligation": open });
        let mut bytes = serde_json::to_vec(&line).map_err(io::Error::other)?;
        bytes.push(b'\n');
        std::fs::create_dir_all(self.obligations_dir())?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.obligations_dir().join("dismissed.jsonl"))?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        self.close_obligation(name)?;
        Ok(true)
    }

    /// Every dismissal, oldest first, and a line for each that cannot be read.
    pub fn dismissals(&self) -> io::Result<(Vec<Value>, Vec<String>)> {
        let bytes = match std::fs::read(self.obligations_dir().join("dismissed.jsonl")) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => return Err(e),
        };
        let (mut out, mut bad) = (Vec::new(), Vec::new());
        let lines = bytes.split(|b| *b == b'\n').zip(1..);
        for (line, n) in lines.filter(|(l, _)| !l.is_empty()) {
            match serde_json::from_slice(line) {
                Ok(v) => out.push(v),
                Err(e) => bad.push(format!("line {n}: {e}")),
            }
        }
        Ok((out, bad))
    }

    /// The runs an open obligation names (opener and earlier openers): `ordo prune` keeps them
    /// (spec 12.5).
    pub fn obligation_runs(&self) -> io::Result<Vec<String>> {
        let mut runs = Vec::new();
        for o in self.open_obligations()? {
            runs.extend(o["run"].as_str().map(str::to_owned));
            for p in o["previous"].as_array().into_iter().flatten() {
                runs.extend(p["run"].as_str().map(str::to_owned));
            }
        }
        Ok(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_reopen_close_and_dismiss_d50() {
        let dir = std::env::temp_dir().join(format!("ordo-obl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let at = "2026-12-20T00:00:00Z";
        assert_eq!(
            store.open_obligation("arm:x", "r-1", "a", at).ok(),
            Some(Opened::New)
        );
        assert!(dir.join("obligations").join("arm%3Ax.json").exists());
        assert_eq!(
            store.open_obligation("arm:x", "r-2", "a", at).ok(),
            Some(Opened::Reopened)
        );
        let o = store.obligation("arm:x").ok().flatten().unwrap_or_default();
        assert_eq!(o["run"], "r-2");
        assert_eq!(o["previous"][0]["run"], "r-1");
        assert_eq!(store.obligation_runs().unwrap_or_default(), ["r-2", "r-1"]);
        assert_eq!(store.close_obligation("arm:x").ok(), Some(true));
        assert_eq!(store.close_obligation("arm:x").ok(), Some(false));
        let _ = store.open_obligation("b", "r-3", "s", at);
        assert_eq!(
            store.dismiss_obligation("b", "me", at, "done by hand").ok(),
            Some(true)
        );
        assert_eq!(
            store.dismiss_obligation("b", "me", at, "again").ok(),
            Some(false)
        );
        let (dismissed, bad) = store.dismissals().unwrap_or_default();
        assert_eq!((dismissed.len(), bad.len()), (1, 0));
        assert_eq!(dismissed[0]["note"], "done by hand");
        assert_eq!(dismissed[0]["obligation"]["run"], "r-3");
        assert_eq!(store.close_obligation("b").ok(), Some(false));
        let log = std::fs::read_to_string(dir.join("obligations").join("dismissed.jsonl"))
            .unwrap_or_default();
        assert!(
            log.contains("done by hand") && log.contains("\"r-3\""),
            "{log}"
        );
        assert!(store.open_obligations().unwrap_or_default().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
