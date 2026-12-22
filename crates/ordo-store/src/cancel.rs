//! Cancel requests (spec 11.5, D107): `ordo cancel` writes `cancel/<id>.json`; the operator
//! client that runs `<id>` takes it. A request is claimed by a rename, so it is read once and a
//! second request is never lost between a read and a delete. A request only ever cancels: it is
//! never authority to execute.

use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::files::{is_id, random_hex, write_atomic};
use crate::project::ProjectStore;

/// The largest request that is read.
pub const MAX_BYTES: u64 = 4096;
/// The request format.
pub const SCHEMA: u32 = 1;

/// One request, as the requester wrote it. Everything but `id` is a label nobody verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The format version.
    pub schema: u32,
    /// The run, or the submission it was taken from.
    pub id: String,
    /// When (UTC, RFC 3339).
    pub at: String,
    /// The OS user, as the requester says.
    pub by: String,
    /// The requester's process id.
    pub pid: u32,
    /// The requester's terminal.
    pub tty: Option<String>,
    /// The finally step to cancel. Without it the request is for the run, and applies only
    /// outside the finally phase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<FinallyStep>,
}

/// A finally step, as the journal and a request name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinallyStep {
    /// Its number (finally steps count on after the main steps).
    pub n: u32,
    /// Its id.
    pub id: String,
}

/// What was in `cancel/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// A request that passed every check.
    Valid(Request),
    /// A file that did not; it is gone and never applied.
    Refused {
        /// Its name.
        name: String,
        /// Why.
        why: String,
    },
    /// A file that could not be claimed; it is still there.
    Unclaimed {
        /// Its name.
        name: String,
        /// Why.
        why: String,
    },
}

/// Whether `id` can name a run or a submission.
fn valid_id(id: &str) -> bool {
    is_id('r', id) || is_id('s', id)
}

impl ProjectStore {
    fn cancel_dir(&self) -> std::path::PathBuf {
        self.dir().join("cancel")
    }

    /// Writes a request, replacing one for the same id.
    pub fn request_cancel(&self, r: &Request) -> io::Result<()> {
        if !valid_id(&r.id) {
            return Err(io::Error::other("not a run or submission id"));
        }
        let bytes = serde_json::to_vec(r)?;
        let target = self.cancel_dir().join(format!("{}.json", r.id));
        write_atomic(&self.tmp(), &target, &bytes)
    }

    /// Takes the request for `id`, if there is one. An error means it could not be claimed; it
    /// is still there.
    pub fn take_cancel_request(&self, id: &str) -> io::Result<Option<Taken>> {
        if !valid_id(id) {
            return Ok(None);
        }
        self.take_cancel_file(&format!("{id}.json"))
    }

    /// Takes everything in `cancel/`, except what `keep` claims by the id it is for: that is
    /// asked after the directory was listed, so a run made meanwhile is not missed. One entry
    /// that cannot be claimed does not keep the others.
    pub fn take_cancel_requests(&self, keep: &dyn Fn(&str) -> bool) -> io::Result<Vec<Taken>> {
        let entries = match std::fs::read_dir(self.cancel_dir()) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        let names: Vec<_> = entries
            .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<_>>()?;
        for name in names {
            if name.strip_suffix(".json").is_some_and(keep) {
                continue;
            }
            out.extend(self.take_cancel_file(&name).unwrap_or_else(|e| {
                let why = e.to_string();
                Some(Taken::Unclaimed { name, why })
            }));
        }
        Ok(out)
    }

    /// Removes `r` if it is still waiting to be taken (its run ended first).
    pub fn withdraw_cancel(&self, r: &Request) {
        let path = self.cancel_dir().join(format!("{}.json", r.id));
        let mine = valid_id(&r.id) && read_request(&path).as_ref() == Ok(r);
        if mine {
            let _ = std::fs::remove_file(path);
        }
    }

    fn take_cancel_file(&self, name: &str) -> io::Result<Option<Taken>> {
        let path = self.cancel_dir().join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        std::fs::create_dir_all(self.tmp())?;
        let claim = self.tmp().join(format!("cancel.{}", random_hex(8)?));
        match std::fs::rename(&path, &claim) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        let checked = read_request(&claim).and_then(|r| {
            if name.strip_suffix(".json") != Some(r.id.as_str()) {
                return Err("its id is not its file name".to_owned());
            }
            Ok(r)
        });
        let _ = std::fs::remove_file(&claim);
        Ok(Some(match checked {
            Ok(r) => Taken::Valid(r),
            Err(why) => Taken::Refused {
                name: name.to_owned(),
                why,
            },
        }))
    }
}

/// Reads and checks a request: a regular file, at most [`MAX_BYTES`], no unknown field, this
/// schema, a run or submission id.
fn read_request(path: &Path) -> Result<Request, String> {
    let io = |e: io::Error| e.kind().to_string();
    if !std::fs::symlink_metadata(path).map_err(io)?.is_file() {
        return Err("not a regular file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(io)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("larger than {MAX_BYTES} bytes"));
    }
    let r: Request = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if r.schema != SCHEMA {
        return Err(format!("schema {} is not {SCHEMA}", r.schema));
    }
    if !valid_id(&r.id) {
        return Err("its id is not a run or submission id".into());
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = "r-20260101T000000Z-00aa";

    fn store(tag: &str) -> ProjectStore {
        let dir = std::env::temp_dir().join(format!("ordo-cancel-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        ProjectStore::new(dir)
    }

    fn request(pid: u32) -> Request {
        Request {
            schema: SCHEMA,
            id: RUN.into(),
            at: "2026-01-01T00:00:00.000Z".into(),
            by: "someone".into(),
            pid,
            tty: None,
            step: None,
        }
    }

    #[test]
    fn a_request_is_taken_once_and_leaves_nothing() {
        let s = store("once");
        assert_eq!(s.take_cancel_request(RUN).ok(), Some(None));
        s.request_cancel(&request(1))
            .unwrap_or_else(|e| panic!("{e}"));
        let taken = s.take_cancel_request(RUN).ok().flatten();
        assert_eq!(taken, Some(Taken::Valid(request(1))));
        assert_eq!(s.take_cancel_request(RUN).ok(), Some(None));
        assert_eq!(std::fs::read_dir(s.tmp()).map(|d| d.count()).ok(), Some(0));
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn only_its_own_request_is_withdrawn() {
        let s = store("withdraw");
        s.request_cancel(&request(1))
            .unwrap_or_else(|e| panic!("{e}"));
        s.withdraw_cancel(&request(2));
        assert!(matches!(s.take_cancel_request(RUN), Ok(Some(_))));
        s.request_cancel(&request(1))
            .unwrap_or_else(|e| panic!("{e}"));
        s.withdraw_cancel(&request(1));
        assert!(matches!(s.take_cancel_request(RUN), Ok(None)));
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn a_file_that_fails_a_check_is_removed_and_never_applied() {
        let s = store("bad");
        let dir = s.cancel_dir();
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let good = serde_json::to_string(&request(1)).unwrap_or_default();
        let cases = [
            (
                format!("{RUN}.json"),
                good.replace("\"pid\"", "\"extra\":1,\"pid\""),
            ),
            (
                format!("{RUN}.json"),
                good.replace("\"schema\":1", "\"schema\":2"),
            ),
            (
                format!("{RUN}.json"),
                good.replace("someone", &"x".repeat(5000)),
            ),
            (format!("{RUN}.json"), good.replace("00aa", "00bb")),
            (format!("{RUN}.json"), String::new()),
            ("other.json".to_owned(), good.clone()),
            (format!("{RUN}.txt"), good.clone()),
        ];
        for (name, text) in cases {
            std::fs::write(dir.join(&name), text).unwrap_or_else(|e| panic!("{e}"));
            let taken = s
                .take_cancel_requests(&|_| false)
                .unwrap_or_else(|e| panic!("{e}"));
            assert!(matches!(&taken[..], [Taken::Refused { .. }]), "{taken:?}");
            assert_eq!(std::fs::read_dir(&dir).map(|d| d.count()).ok(), Some(0));
        }
        assert!(
            s.request_cancel(&Request {
                id: "../x".into(),
                ..request(1)
            })
            .is_err()
        );
        let _ = std::fs::remove_dir_all(s.dir());
    }

    /// V44: a writer that replaces the request while the reader claims it. Every request read
    /// is whole, and the last one written is always seen.
    #[test]
    fn a_request_replaced_while_it_is_taken_is_never_torn_or_lost_v44() {
        const LAST: u32 = 400;
        let s = store("race");
        let writer = {
            let s = ProjectStore::new(s.dir().to_path_buf());
            std::thread::spawn(move || {
                let mut retried = 0u32;
                for pid in 1..=LAST {
                    // Windows may refuse the rename for an instant while the reader has it.
                    while s.request_cancel(&request(pid)).is_err() {
                        retried += 1;
                        assert!(retried < 100_000, "the write never succeeds");
                    }
                }
            })
        };
        let begin = std::time::Instant::now();
        let mut seen = 0;
        while seen != LAST {
            assert!(
                begin.elapsed().as_secs() < 60,
                "request {LAST} was lost after {seen}"
            );
            match s.take_cancel_request(RUN) {
                Ok(Some(Taken::Valid(r))) => {
                    assert!(r.pid > seen, "{} after {seen}", r.pid);
                    seen = r.pid;
                }
                Ok(Some(Taken::Refused { why, .. } | Taken::Unclaimed { why, .. })) => {
                    panic!("torn: {why}")
                }
                Ok(None) | Err(_) => {}
            }
        }
        assert!(writer.join().is_ok());
        let _ = std::fs::remove_dir_all(s.dir());
    }
}
