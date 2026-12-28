//! The locks a flow holds (spec 11.2, 11.6). Released on purpose they are free again, as they
//! always were. Dropped by a failure they are released only when no process tree was left
//! behind: a frame that unwinds drops its tree first, and that drop confirms the tree is dead
//! or says it is not (D128). Locks kept this way stay held until the operator client ends.

use std::path::Path;

use ordo_store::locks::{HeldLocks, LockError, acquire_all};

/// Locks taken all or none.
#[derive(Debug)]
pub(crate) struct Locks(Option<HeldLocks>);

impl Locks {
    /// Takes every lock in `names` in the project dir `dir`, or none.
    pub(crate) fn acquire(dir: &Path, names: &[String]) -> Result<Locks, LockError> {
        acquire_all(dir, names).map(|held| Locks(Some(held)))
    }

    /// The step or run is over: the locks are free.
    pub(crate) fn release(mut self) {
        drop(self.0.take());
    }
}

impl Drop for Locks {
    fn drop(&mut self) {
        if tree_left_behind() {
            std::mem::forget(self.0.take());
        }
    }
}

/// Whether this thread left a process tree behind that was not confirmed dead.
pub(crate) fn tree_left_behind() -> bool {
    #[cfg(test)]
    if tests::LEFT.get() {
        return true;
    }
    ordo_exec::tree_left_behind()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// Makes [`tree_left_behind`] answer yes on this thread.
        pub(crate) static LEFT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    fn a_failure_that_left_a_tree_behind_keeps_its_locks_d128() {
        let dir = std::env::temp_dir().join(format!("ordo-kept-locks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let take = |name: &str| Locks::acquire(&dir, &[name.to_owned()]);
        let busy = |name: &str| matches!(take(name), Err(LockError::Busy(_)));
        drop(take("a").unwrap_or_else(|e| panic!("{e}")));
        assert!(!busy("a"));
        LEFT.set(true);
        take("a").unwrap_or_else(|e| panic!("{e}")).release();
        drop(take("a").unwrap_or_else(|e| panic!("{e}")));
        LEFT.set(false);
        assert!(busy("a"), "released only on purpose");
        // The lock lives as long as this process; its file can go.
        std::fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    }
}
