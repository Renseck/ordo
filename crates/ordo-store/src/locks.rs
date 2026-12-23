//! `console.lock` and resource locks (spec sections 4.4, 11.2, 11.7; decisions D4, D15).
//!
//! Lock files hold no data and are never read for content. The OS releases a lock when its holder
//! dies. Locks do not cross 9P/drvfs (D15): callers check [`crate::statedir::locks_observable`]
//! before they draw a conclusion from a probe.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The longest lock or obligation name.
pub const MAX_NAME: usize = 128;

/// Whether `name` is a valid lock or obligation name: `[A-Za-z0-9._:-]+`, at most 128
/// characters (spec section 11.7).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// The file-name form of a valid name: `:` becomes `%3A` (`%` never occurs in a name).
pub fn file_name(name: &str) -> String {
    name.replace(':', "%3A")
}

/// Whether `name` matches `pattern`, where `*` matches `[A-Za-z0-9._-]+` and every other
/// character matches itself (ordo's own matcher; not a glob, D9).
pub fn pattern_matches(pattern: &str, name: &str) -> bool {
    let Some(star) = pattern.find('*') else {
        return pattern == name;
    };
    let (head, rest) = (&pattern[..star], &pattern[star + 1..]);
    let Some(tail) = name.strip_prefix(head) else {
        return false;
    };
    let segment_char = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
    (1..=tail.len())
        .filter(|&n| tail.is_char_boundary(n))
        .take_while(|&n| tail.as_bytes()[..n].iter().all(|b| segment_char(*b)))
        .any(|n| pattern_matches(rest, &tail[n..]))
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// How long an operator client tries again for a busy `console.lock` before it refuses (D122).
pub const CONSOLE_RETRY: Duration = Duration::from_millis(250);
/// The pause between two tries.
const CONSOLE_PAUSE: Duration = Duration::from_millis(10);

/// The path of `console.lock`.
pub fn console_lock_path(project_dir: &Path) -> PathBuf {
    project_dir.join("console.lock")
}

/// The exclusive lock an operator client holds for its whole life.
#[derive(Debug)]
pub struct ConsoleLock {
    _file: File,
}

impl ConsoleLock {
    /// Takes `console.lock` exclusively; `Ok(None)` when another process holds it (or a status
    /// probe holds it for an instant).
    pub fn try_acquire(project_dir: &Path) -> io::Result<Option<ConsoleLock>> {
        let file = open_lock_file(&console_lock_path(project_dir))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(ConsoleLock { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// Takes `console.lock`, trying again for at most [`CONSOLE_RETRY`] while it is busy (D122):
    /// a status probe holds it for an instant, an operator client for its whole life.
    pub fn acquire(project_dir: &Path) -> io::Result<Option<ConsoleLock>> {
        let start = Instant::now();
        loop {
            if let Some(lock) = ConsoleLock::try_acquire(project_dir)? {
                return Ok(Some(lock));
            }
            let left = CONSOLE_RETRY.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(left.min(CONSOLE_PAUSE));
        }
    }
}

/// Whether `console.lock` is free right now: a shared try-lock that is released at once. `false`
/// while an operator client holds it.
pub fn console_lock_free(project_dir: &Path) -> io::Result<bool> {
    let path = console_lock_path(project_dir);
    if !path.exists() {
        return Ok(true);
    }
    let file = OpenOptions::new().read(true).open(&path)?;
    match file.try_lock_shared() {
        Ok(()) => {
            file.unlock()?;
            Ok(true)
        }
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// Why resource locks were not acquired.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// A name is not valid (spec section 11.7).
    #[error("invalid lock name {0:?}: [A-Za-z0-9._:-]+, at most 128 characters")]
    InvalidName(String),
    /// Another holder has this lock.
    #[error("lock {0} is held by another run")]
    Busy(String),
    /// An I/O error.
    #[error("lock {name}: {source}")]
    Io {
        /// The lock.
        name: String,
        /// The error.
        source: io::Error,
    },
}

/// The locks a step acquires itself (D48): its own and its executor's, sorted, without
/// duplicates, minus the locks the run already holds (pipeline locks). Those are neither
/// acquired again nor released after the step.
pub fn own_locks(held: &[String], step: &[String], executor: &[String]) -> Vec<String> {
    let mut own: Vec<String> = step
        .iter()
        .chain(executor)
        .filter(|l| !held.contains(l))
        .cloned()
        .collect();
    own.sort();
    own.dedup();
    own
}

/// A set of held resource locks; dropping it releases them.
#[derive(Debug, Default)]
pub struct HeldLocks {
    held: Vec<(String, File)>,
}

impl Drop for HeldLocks {
    /// Unlocks, and does not leave that to the closing of the files: on Linux a child that
    /// another thread is just starting has them open until it runs its program, and a lock would
    /// look busy that long.
    fn drop(&mut self) {
        for (_, file) in &self.held {
            let _ = file.unlock();
        }
    }
}

impl HeldLocks {
    /// The names held, sorted.
    pub fn names(&self) -> Vec<String> {
        self.held.iter().map(|(n, _)| n.clone()).collect()
    }
}

/// Acquires every lock in `names` all-or-nothing, in sorted order; on the first busy or invalid
/// name, everything taken so far is released and the error names it.
pub fn acquire_all(project_dir: &Path, names: &[String]) -> Result<HeldLocks, LockError> {
    let mut sorted: Vec<String> = names.to_vec();
    sorted.sort();
    sorted.dedup();
    if let Some(bad) = sorted.iter().find(|n| !valid_name(n)) {
        return Err(LockError::InvalidName(bad.clone()));
    }
    let mut held = HeldLocks::default();
    for name in sorted {
        let path = project_dir
            .join("locks")
            .join(format!("{}.lock", file_name(&name)));
        let io_err = |source| LockError::Io {
            name: name.clone(),
            source,
        };
        let file = open_lock_file(&path).map_err(io_err)?;
        match file.try_lock() {
            Ok(()) => held.held.push((name, file)),
            Err(TryLockError::WouldBlock) => return Err(LockError::Busy(name)),
            Err(TryLockError::Error(e)) => return Err(io_err(e)),
        }
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ordo-locks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn names_follow_the_grammar_and_colons_are_encoded() {
        assert!(valid_name("host:main"));
        assert!(valid_name("tfstate:net-1.a_b"));
        for bad in ["", "a b", "a%3A", "a/b", "ä", &"x".repeat(129)] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        assert_eq!(file_name("host:main"), "host%3Amain");
    }

    #[test]
    fn star_matches_one_segment_of_name_characters() {
        assert!(pattern_matches("host:*", "host:main"));
        assert!(pattern_matches("host:*", "host:a.b-c_d"));
        assert!(!pattern_matches("host:*", "host:"));
        assert!(!pattern_matches("host:*", "host:a:b"));
        assert!(pattern_matches("a*:x", "abc:x"));
        assert!(pattern_matches("exact", "exact"));
        assert!(!pattern_matches("exact", "exactly"));
    }

    #[test]
    fn a_second_console_lock_is_refused_and_the_probe_sees_it_held() {
        let dir = temp("console");
        assert!(console_lock_free(&dir).unwrap_or(false));
        let first = ConsoleLock::try_acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(first.is_some());
        let second = ConsoleLock::try_acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(second.is_none());
        assert!(!console_lock_free(&dir).unwrap_or(true));
        drop(first);
        assert!(console_lock_free(&dir).unwrap_or(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_probe_does_not_refuse_an_operator_client_but_another_client_does_d122() {
        let dir = temp("retry");
        // The probe's shared lock, held until the first try has certainly failed.
        let probe = open_lock_file(&console_lock_path(&dir)).unwrap_or_else(|e| panic!("{e}"));
        probe.try_lock_shared().unwrap_or_else(|e| panic!("{e}"));
        let busy = ConsoleLock::try_acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(busy.is_none());
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(probe);
        });
        let got = ConsoleLock::acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(got.is_some());
        let _ = release.join();
        // Another client keeps it: refused, and not before the retry time is over.
        let start = Instant::now();
        let second = ConsoleLock::acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
        assert!(second.is_none());
        assert!(start.elapsed() >= CONSOLE_RETRY);
        drop(got);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_step_does_not_take_again_what_the_run_holds_d48() {
        let dir = temp("reentry");
        let run = vec!["host:main".to_owned()];
        let held = acquire_all(&dir, &run).unwrap_or_else(|e| panic!("{e}"));
        let step = vec!["host:main".to_owned(), "tfstate:net".to_owned()];
        let exec = vec!["host:main".to_owned(), "tfstate:net".to_owned()];
        let own = own_locks(&run, &step, &exec);
        assert_eq!(own, ["tfstate:net"]);
        let step_held = acquire_all(&dir, &own).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            matches!(acquire_all(&dir, &run), Err(LockError::Busy(_))),
            "taking a held lock again in the same process is busy: that is why D48 skips it"
        );
        drop(step_held);
        assert!(acquire_all(&dir, &own).is_ok());
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resource_locks_are_all_or_nothing() {
        let dir = temp("res");
        let a = acquire_all(&dir, &["host:main".into()]).unwrap_or_else(|e| panic!("{e}"));
        let both = acquire_all(&dir, &["a:x".into(), "host:main".into()]);
        assert!(matches!(both, Err(LockError::Busy(n)) if n == "host:main"));
        let x_again = acquire_all(&dir, &["a:x".into()]).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(x_again.names(), ["a:x"]);
        drop(a);
        drop(x_again);
        let bad = acquire_all(&dir, &["no spaces".into()]);
        assert!(matches!(bad, Err(LockError::InvalidName(_))));
        assert!(dir.join("locks").join("host%3Amain.lock").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_released_lock_is_free_while_another_handle_of_its_file_is_open_d128() {
        let dir = temp("dup");
        let take = || acquire_all(&dir, &["a".to_owned()]);
        let held = take().unwrap_or_else(|e| panic!("{e}"));
        // What a child has between fork and exec.
        let other = held.held[0].1.try_clone();
        let other = other.unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(take(), Err(LockError::Busy(_))));
        drop(held);
        assert!(take().is_ok());
        drop(other);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
