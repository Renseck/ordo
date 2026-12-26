//! Which run may take its pipeline locks (spec 11.2, D103), and who holds what (O13). One table
//! per operator client, shared by its run threads.
//!
//! A run holds its pipeline locks to the end and waits for its steps' locks meanwhile, so two
//! runs can wait for each other. A run therefore starts only when the graph of the runs that
//! hold pipeline locks, with it added, has no cycle: an edge R -> Q means a step of R needs a
//! lock that Q holds as a pipeline lock. The check and the acquisition happen under one mutex,
//! and the waiting runs are tried in the order they were approved, whichever thread asks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use ordo_store::locks::LockError;

use crate::locks::{Locks, tree_left_behind};

/// What a run needs, rendered when it was prepared (D69).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Claim {
    run: String,
    /// P(R): the pipeline locks.
    pipeline: Vec<String>,
    /// S(R): every step's and its executor's locks, finally steps included, minus P(R). A lock
    /// the run holds is never waited for, so it makes no edge.
    steps: BTreeSet<String>,
}

impl Claim {
    /// The claim of `run`.
    pub fn new(
        run: &str,
        pipeline: &[String],
        steps: impl IntoIterator<Item = Vec<String>>,
    ) -> Claim {
        let steps = steps.into_iter().flatten();
        Claim {
            run: run.to_owned(),
            pipeline: pipeline.to_vec(),
            steps: steps.filter(|l| !pipeline.contains(l)).collect(),
        }
    }

    /// Whether this run can come to wait for `other`.
    fn waits_for(&self, other: &Claim) -> bool {
        other.pipeline.iter().any(|l| self.steps.contains(l))
    }
}

/// The runs that make a cycle with `new`, in order; `None` when it may start. `active` has no
/// cycle of its own, so any cycle goes through `new`.
fn cycle(new: &Claim, active: &[Claim]) -> Option<Vec<String>> {
    let mut paths: VecDeque<Vec<usize>> = (0..active.len())
        .filter(|&i| new.waits_for(&active[i]))
        .map(|i| vec![i])
        .collect();
    let mut seen: BTreeSet<usize> = paths.iter().flatten().copied().collect();
    while let Some(path) = paths.pop_front() {
        let Some(last) = path.last().map(|&i| &active[i]) else {
            continue;
        };
        if last.waits_for(new) {
            return Some(path.iter().map(|&i| active[i].run.clone()).collect());
        }
        for (i, next) in active.iter().enumerate() {
            if last.waits_for(next) && seen.insert(i) {
                paths.push_back([path.as_slice(), &[i]].concat());
            }
        }
    }
    None
}

/// What a run that asked to start got.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start<T> {
    /// Its pipeline locks.
    Started(T),
    /// This lock is busy.
    Busy(String),
    /// Starting now could deadlock with these runs.
    LockOrder(Vec<String>),
}

/// A lock and who has it (O13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldLock {
    /// The lock.
    pub name: String,
    /// The run that holds it.
    pub run: String,
    /// The approved runs that need it before they start, oldest approval first.
    pub waiting: Vec<String>,
}

#[derive(Debug)]
struct State<T> {
    /// The runs that hold their pipeline locks.
    active: Vec<Claim>,
    /// The approved runs that do not yet, oldest approval first.
    waiting: Vec<Claim>,
    /// Pipeline locks taken for a run whose thread has not asked since.
    granted: BTreeMap<String, T>,
    /// Lock name to the run that holds it.
    held: BTreeMap<String, String>,
}

/// The operator client's table of runs and locks.
#[derive(Debug)]
pub(crate) struct Admission<T = Locks> {
    state: Mutex<State<T>>,
}

impl<T> Default for Admission<T> {
    fn default() -> Admission<T> {
        Admission {
            state: Mutex::new(State {
                active: Vec::new(),
                waiting: Vec::new(),
                granted: BTreeMap::new(),
                held: BTreeMap::new(),
            }),
        }
    }
}

impl<T> Admission<T> {
    fn state(&self) -> MutexGuard<'_, State<T>> {
        // Every change below is complete before the guard is dropped.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts an approved run at the end of the waiting runs. It leaves when the returned guard
    /// is dropped, on every path but one: a failure that left a process tree behind keeps its
    /// locks, so the table keeps naming it (D128).
    pub fn enter(&self, claim: Claim) -> Entered<'_, T> {
        let run = claim.run.clone();
        self.state().waiting.push(claim);
        Entered { table: self, run }
    }

    /// Tries to start `run`: every waiting run is tried in approval order, `acquire` taking all
    /// of a run's pipeline locks or none.
    pub fn try_start(
        &self,
        run: &str,
        acquire: &dyn Fn(&[String]) -> Result<T, LockError>,
    ) -> Result<Start<T>, LockError> {
        let mut state = self.state();
        let mut own = None;
        for claim in std::mem::take(&mut state.waiting) {
            let result = match cycle(&claim, &state.active) {
                Some(runs) => Ok(Start::LockOrder(runs)),
                None => match acquire(&claim.pipeline) {
                    Ok(locks) => Ok(Start::Started(locks)),
                    Err(LockError::Busy(lock)) => Ok(Start::Busy(lock)),
                    Err(e) => Err(e),
                },
            };
            let mine = claim.run == run;
            let result = match result {
                Ok(Start::Started(locks)) => {
                    for lock in &claim.pipeline {
                        state.held.insert(lock.clone(), claim.run.clone());
                    }
                    state.granted.insert(claim.run.clone(), locks);
                    state.active.push(claim);
                    continue;
                }
                other => other,
            };
            state.waiting.push(claim);
            if mine {
                own = Some(result);
            }
        }
        if let Some(locks) = state.granted.remove(run) {
            return Ok(Start::Started(locks));
        }
        own.unwrap_or_else(|| {
            Err(LockError::Io {
                name: "pipeline locks".to_owned(),
                source: std::io::Error::other(format!("{run} does not wait for them")),
            })
        })
    }

    /// Notes that `run` took `locks` (a step's, or a block's).
    pub fn took(&self, run: &str, locks: &[String]) {
        let mut state = self.state();
        for lock in locks {
            state.held.insert(lock.clone(), run.to_owned());
        }
    }

    /// Notes that `run` released `locks`.
    pub fn released(&self, run: &str, locks: &[String]) {
        let mut state = self.state();
        for lock in locks {
            if state.held.get(lock).is_some_and(|r| r == run) {
                state.held.remove(lock);
            }
        }
    }

    /// Every lock that a run holds, by name, with the runs that wait for it to start.
    pub fn held(&self) -> Vec<HeldLock> {
        let state = self.state();
        let one = |(name, run): (&String, &String)| HeldLock {
            name: name.clone(),
            run: run.clone(),
            waiting: (state.waiting.iter())
                .filter(|c| c.pipeline.contains(name))
                .map(|c| c.run.clone())
                .collect(),
        };
        state.held.iter().map(one).collect()
    }

    /// The run that holds `lock`.
    pub fn holder(&self, lock: &str) -> Option<String> {
        self.state().held.get(lock).cloned()
    }

    /// `run` holds and wants nothing any more.
    pub fn leave(&self, run: &str) {
        let mut state = self.state();
        state.active.retain(|c| c.run != run);
        state.waiting.retain(|c| c.run != run);
        state.granted.remove(run);
        state.held.retain(|_, r| r != run);
    }
}

/// A run in the table.
pub(crate) struct Entered<'a, T = Locks> {
    table: &'a Admission<T>,
    run: String,
}

impl<T> Entered<'_, T> {
    /// The run is over.
    pub fn leave(self) {
        self.table.leave(&self.run);
    }
}

impl<T> Drop for Entered<'_, T> {
    fn drop(&mut self) {
        if !tree_left_behind() {
            self.table.leave(&self.run);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn claim(run: &str, pipeline: &[&str], steps: &[&str]) -> Claim {
        Claim::new(run, &names(pipeline), [names(steps)])
    }

    /// Always free.
    fn free(_: &[String]) -> Result<(), LockError> {
        Ok(())
    }

    fn start(t: &Admission<()>, run: &str) -> Start<()> {
        t.try_start(run, &free).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn two_runs_that_can_wait_for_each_other_do_not_both_start_d103() {
        let t = Admission::default();
        let one = t.enter(claim("r-1", &["a"], &["b"]));
        let _two = t.enter(claim("r-2", &["b"], &["a"]));
        assert_eq!(start(&t, "r-1"), Start::Started(()));
        assert_eq!(start(&t, "r-2"), Start::LockOrder(names(&["r-1"])));
        let _three = t.enter(claim("r-3", &["a"], &[]));
        let held = HeldLock {
            name: "a".into(),
            run: "r-1".into(),
            waiting: names(&["r-3"]),
        };
        assert_eq!(t.held(), [held]);
        drop(one);
        assert_eq!(start(&t, "r-2"), Start::Started(()));
    }

    #[test]
    fn a_longer_cycle_names_its_runs_and_a_chain_is_no_cycle() {
        let t = Admission::default();
        let _one = t.enter(claim("r-1", &["a"], &["b"]));
        let _two = t.enter(claim("r-2", &["b"], &["c"]));
        let _side = t.enter(claim("r-3", &["d"], &["a", "b"]));
        for run in ["r-1", "r-2", "r-3"] {
            assert_eq!(start(&t, run), Start::Started(()), "{run}");
        }
        let _last = t.enter(claim("r-4", &["c"], &["a"]));
        assert_eq!(start(&t, "r-4"), Start::LockOrder(names(&["r-1", "r-2"])));
    }

    #[test]
    fn a_pipeline_lock_a_step_names_again_makes_no_edge_d48() {
        let t = Admission::default();
        // Both steps name a lock their own run already holds.
        let _one = t.enter(claim("r-1", &["a"], &["a", "b"]));
        let _two = t.enter(claim("r-2", &["b"], &["b"]));
        assert_eq!(start(&t, "r-1"), Start::Started(()));
        assert_eq!(start(&t, "r-2"), Start::Started(()));
    }

    #[test]
    fn the_run_approved_first_is_tried_first_whoever_asks() {
        let t = Admission::default();
        let taken = RefCell::new(names(&["a"]));
        // `a` is busy at first; a run that needs both gets none.
        let acquire = |want: &[String]| {
            let mut taken = taken.borrow_mut();
            if let Some(l) = want.iter().find(|l| taken.contains(l)) {
                return Err(LockError::Busy(l.clone()));
            }
            taken.extend(want.iter().cloned());
            Ok(())
        };
        let ask = |run: &str| t.try_start(run, &acquire).unwrap_or_else(|e| panic!("{e}"));
        let _old = t.enter(claim("r-old", &["a", "b"], &[]));
        let _new = t.enter(claim("r-new", &["a"], &[]));
        assert_eq!(ask("r-new"), Start::Busy("a".into()));
        taken.borrow_mut().clear();
        // The newer run asks first after the release; the older one gets the locks.
        assert_eq!(ask("r-new"), Start::Busy("a".into()));
        assert_eq!(t.holder("a").as_deref(), Some("r-old"));
        assert_eq!(ask("r-old"), Start::Started(()));
    }

    #[test]
    fn a_run_that_leaves_drops_the_locks_it_was_given_and_did_not_fetch() {
        struct Lock<'a>(&'a AtomicU32);
        impl Drop for Lock<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = AtomicU32::new(0);
        let t = Admission::default();
        let old = t.enter(claim("r-old", &["a"], &[]));
        let _new = t.enter(claim("r-new", &["b"], &[]));
        let got = t.try_start("r-new", &|_| Ok(Lock(&dropped)));
        assert!(matches!(got, Ok(Start::Started(_))));
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
        drop(old);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert_eq!(t.holder("a"), None);
        assert_eq!(t.holder("b").as_deref(), Some("r-new"));
    }

    #[test]
    fn threads_that_start_at_once_never_make_a_cycle() {
        for _ in 0..200 {
            let t = Admission::default();
            let ring = [("r-1", "a", "b"), ("r-2", "b", "c"), ("r-3", "c", "a")];
            let entered: Vec<_> = ring
                .iter()
                .map(|(run, p, s)| t.enter(claim(run, &[p], &[s])))
                .collect();
            let started = std::thread::scope(|scope| {
                let asks: Vec<_> = ring
                    .iter()
                    .map(|(run, ..)| scope.spawn(|| start(&t, run) == Start::Started(())))
                    .collect();
                asks.into_iter()
                    .filter_map(|a| a.join().ok())
                    .filter(|s| *s)
                    .count()
            });
            assert_eq!(started, 2, "all but the one that closes the ring");
            drop(entered);
        }
    }
}
