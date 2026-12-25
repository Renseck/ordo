//! The executor check (spec 6.3; D33, D34, D87): a fixed argv through `argv_prefix`, run at
//! operator-client start for every executor with `check`, and again at take for a snapshot
//! with no result. Its output is redacted before it reaches disk; a failed check refuses every
//! run on that executor (`policy-executor-check`, exit 11).

use crate::out::say;
use ordo_exec::visible::field;
use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ordo_exec::env::{child_env, resolve_program};
use ordo_exec::fixed::{self, Fixed, FixedEnd};
use ordo_exec::redact::Rules;
use ordo_model::ProjectConfig;
use ordo_model::project::Executor;
use ordo_model::record::{CheckState, ExecutorRecord};
use ordo_store::ProjectStore;
use ordo_store::locks::LockError;
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::human::Sink;
use crate::locks::Locks;

/// The refusal reason of a run on an executor whose check failed (D34).
pub const REFUSED: &str = "policy-executor-check";

/// One check result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckResult {
    /// Passed, failed or none.
    pub state: CheckState,
    /// The exit code, when it exited.
    pub rc: Option<i32>,
    /// Stdout then stderr, redacted.
    pub output: Option<String>,
    /// Why it failed or did not run.
    pub detail: Option<String>,
}

impl CheckResult {
    /// The approval document's and the record's fields of the result.
    pub fn json(&self) -> Value {
        json!({ "verified": self.state == CheckState::Passed, "check": self.state.as_str(),
                "check_rc": self.rc, "check_output": self.output, "check_detail": self.detail })
    }

    /// The record's executor snapshot.
    pub fn record(&self, snapshot_sha256: &str) -> ExecutorRecord {
        ExecutorRecord {
            snapshot_sha256: snapshot_sha256.to_owned(),
            verified: self.state == CheckState::Passed,
            check: self.state,
            check_rc: self.rc,
            check_output: self.output.clone(),
            check_detail: self.detail.clone(),
        }
    }

    /// The line the approval view shows.
    pub fn line(&self, name: &str) -> String {
        let state = match self.state {
            CheckState::Passed => "check passed (verified)",
            CheckState::Failed => "CHECK FAILED",
            CheckState::None => "unverified (no check ran)",
        };
        let detail = self
            .detail
            .as_deref()
            .map(|d| format!(": {}", field(d)))
            .unwrap_or_default();
        format!("executor {name}: {state}{detail}")
    }
}

/// What a check's result depends on (D133).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    snapshot_sha256: String,
    /// From the working tree no check runs (D33).
    from_ref: bool,
    /// The redaction rules, as JSON: the output was redacted with them.
    rules: String,
}

impl Key {
    fn new(project: &Project, snapshot_sha256: &str) -> Key {
        Key::of(&project.config, &project.source, snapshot_sha256)
    }

    fn of(config: &ProjectConfig, source: &Source, snapshot_sha256: &str) -> Key {
        Key {
            snapshot_sha256: snapshot_sha256.to_owned(),
            from_ref: matches!(source, Source::Ref { .. }),
            rules: json!(config.policy.redact).to_string(),
        }
    }
}

/// An executor's table and its sha256, as an approval document has them.
pub(crate) fn snapshot(e: &Executor) -> Option<(Value, String)> {
    let table = serde_json::to_value(e).ok()?;
    let sha = ordo_exec::process::sha256_hex(table.to_string().as_bytes());
    Some((table, sha))
}

/// What this session knows of an executor's check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// It has no result for this definition.
    Not,
    /// The check runs now.
    Running,
    /// The last result.
    Done(CheckResult),
}

#[derive(Debug)]
enum Entry {
    /// A thread runs this check now.
    Running,
    Done(CheckResult),
}

/// The results of one operator-client session (D87, D133), shared by its runs. The table is
/// never locked while a check runs; a second run that needs the same check waits for the first
/// one's result instead of running it next to it, where the executor's own locks would fail it.
#[derive(Debug, Default)]
pub struct Checks {
    results: Mutex<BTreeMap<Key, Entry>>,
    changed: Condvar,
}

/// The right to run one check. Dropped without a result (a check that panicked, or a result that
/// is not kept), it lets the next one run it.
struct Claim<'a> {
    checks: &'a Checks,
    key: Key,
    result: Option<CheckResult>,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut results = self.checks.results();
        match self.result.take() {
            Some(r) => results.insert(self.key.clone(), Entry::Done(r)),
            None => results.remove(&self.key),
        };
        self.checks.changed.notify_all();
    }
}

/// What a run that needs a check's result gets.
enum Turn<'a> {
    /// The kept one.
    Kept(CheckResult),
    /// The right to run the check.
    Mine(Claim<'a>),
}

impl Checks {
    /// Whether a check runs now.
    pub(crate) fn running(&self) -> bool {
        let running = |e: &Entry| matches!(e, Entry::Running);
        self.results().values().any(running)
    }

    fn results(&self) -> MutexGuard<'_, BTreeMap<Key, Entry>> {
        // Every change is one insert or remove.
        self.results.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The kept result for `key`, or the right to run the check, waiting for a run under way.
    fn claim(&self, key: &Key) -> Turn<'_> {
        let mut results = self.results();
        loop {
            match results.get(key) {
                Some(Entry::Done(r)) => return Turn::Kept(r.clone()),
                Some(Entry::Running) => {
                    results = self
                        .changed
                        .wait(results)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                None => break,
            }
        }
        results.insert(key.clone(), Entry::Running);
        Turn::Mine(Claim {
            checks: self,
            key: key.clone(),
            result: None,
        })
    }

    /// The kept result for `key`, or what `run` gives; `run` also says whether to keep it.
    fn result_of(&self, key: &Key, run: impl FnOnce() -> (CheckResult, bool)) -> CheckResult {
        let mut claim = match self.claim(key) {
            Turn::Kept(r) => return r,
            Turn::Mine(claim) => claim,
        };
        let (result, keep) = run();
        claim.result = keep.then(|| result.clone());
        result
    }

    /// Runs the check of every executor of the project with one (operator-client start), and
    /// prints each result.
    pub fn at_start(&self, project: &Project, store: &ProjectStore, human: &mut dyn Sink) {
        for (name, e) in &project.config.executors {
            if e.check.is_none() {
                continue;
            }
            let Some((_, sha)) = snapshot(e) else {
                continue;
            };
            let r = self.result(project, store, e, &sha);
            say!(human, "{}", r.line(name));
        }
    }

    /// The same once more (D111): the results so far are forgotten. A record keeps the one its
    /// run was approved under.
    pub fn again(&self, project: &Project, store: &ProjectStore, human: &mut dyn Sink) {
        let snapshots = project.config.executors.values().filter_map(snapshot);
        let keys: Vec<Key> = snapshots.map(|(_, sha)| Key::new(project, &sha)).collect();
        self.results()
            .retain(|key, e| matches!(e, Entry::Running) || !keys.contains(key));
        self.at_start(project, store, human);
    }

    /// What is known of `e`'s check with these definitions.
    pub fn known(&self, config: &ProjectConfig, source: &Source, e: &Executor) -> Checked {
        let Some((_, sha)) = snapshot(e) else {
            return Checked::Not;
        };
        match self.results().get(&Key::of(config, source, &sha)) {
            None => Checked::Not,
            Some(Entry::Running) => Checked::Running,
            Some(Entry::Done(r)) => Checked::Done(r.clone()),
        }
    }

    /// The result for an executor snapshot: the one this session has, or the check runs now
    /// (the definitions moved since the client started, D87).
    pub fn result(
        &self,
        project: &Project,
        store: &ProjectStore,
        executor: &Executor,
        snapshot_sha256: &str,
    ) -> CheckResult {
        let key = Key::new(project, snapshot_sha256);
        self.result_of(&key, || run(project, store, executor))
    }
}

/// Runs one executor's check: only from definitions that passed the policy (D33), trying the
/// executor's locks without waiting (D87). The result, and whether it is kept: one that failed on
/// a busy lock says nothing about the executor (D133).
fn run(project: &Project, store: &ProjectStore, e: &Executor) -> (CheckResult, bool) {
    let (Some(check), Some(timeout)) = (&e.check, &e.check_timeout) else {
        return (CheckResult::default(), true);
    };
    if matches!(project.source, Source::Worktree) {
        let result = CheckResult {
            detail: Some("definitions from the working tree: no check runs (D33)".into()),
            ..CheckResult::default()
        };
        return (result, true);
    }
    // Without them nothing the check says could be kept, so it does not run.
    let mut rules = match crate::driver::redact_rules(&project.config) {
        Ok(r) => r,
        Err(f) => return (failed(f.message), true),
    };
    let (mut result, keep) = run_held(store, e, check, timeout, &mut rules);
    // Why it failed names programs and paths, which may hold a value (D139).
    result.detail = result.detail.map(|d| rules.value(&d));
    (result, keep)
}

/// Runs the check with the executor's locks held.
fn run_held(
    store: &ProjectStore,
    e: &Executor,
    check: &[String],
    timeout: &str,
    rules: &mut Rules,
) -> (CheckResult, bool) {
    let timeout = match ordo_config::check::parse_duration(timeout) {
        Ok(t) => t,
        Err(why) => return (failed(why), true),
    };
    let held = match Locks::acquire(store.dir(), &e.locks) {
        Ok(h) => h,
        Err(LockError::Busy(name)) => return (failed(format!("lock {name} is busy")), false),
        Err(other) => return (failed(other.to_string()), true),
    };
    let result = run_locked(e, check, timeout, rules);
    held.release();
    (result, true)
}

fn failed(detail: String) -> CheckResult {
    CheckResult {
        state: CheckState::Failed,
        detail: Some(detail),
        ..CheckResult::default()
    }
}

/// Runs the check's argv, with the executor's locks held.
fn run_locked(e: &Executor, check: &[String], timeout: Duration, rules: &mut Rules) -> CheckResult {
    let argv = fixed::argv(e.argv_prefix.as_deref(), e.workdir.as_deref(), check);
    let Some((first, rest)) = argv.split_first() else {
        return failed("check is empty".into());
    };
    let Some(program) = resolve_program(first, var("PATH").as_deref(), var("PATHEXT").as_deref())
    else {
        return failed(format!("{first:?} does not resolve"));
    };
    let lookup = |k: &str| var(k);
    let run = fixed::run_fixed(&Fixed {
        program,
        args: rest.to_vec(),
        env: child_env(e.env.as_ref(), &lookup),
        timeout,
    });
    let output = Some(redacted(rules, &run.stdout, &run.stderr));
    let (state, rc, detail) = match run.end {
        FixedEnd::Exited(Some(0)) => (CheckState::Passed, Some(0), None),
        FixedEnd::Exited(rc) => (
            CheckState::Failed,
            rc,
            Some("the check exited non-zero".into()),
        ),
        FixedEnd::Timeout => (CheckState::Failed, None, Some("timeout".into())),
        FixedEnd::Spawn(why) => (CheckState::Failed, None, Some(why)),
        FixedEnd::LeftOpen(why) => (CheckState::Failed, Some(0), Some(why)),
    };
    CheckResult {
        state,
        rc,
        output,
        detail,
    }
}

/// Stdout then stderr, line by line through the redaction rules, before anything is kept.
fn redacted(rules: &mut Rules, stdout: &[u8], stderr: &[u8]) -> String {
    let mut out = Vec::new();
    for stream in [stdout, stderr] {
        for line in stream.split_inclusive(|b| *b == b'\n') {
            out.extend(rules.line(line));
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn key(snapshot: &str, from_ref: bool, rules: &str) -> Key {
        Key {
            snapshot_sha256: snapshot.into(),
            from_ref,
            rules: rules.into(),
        }
    }

    fn passed() -> CheckResult {
        CheckResult {
            state: CheckState::Passed,
            ..CheckResult::default()
        }
    }

    #[test]
    fn a_result_is_kept_per_snapshot_source_and_rules_d133() {
        let checks = Checks::default();
        let ran = AtomicUsize::new(0);
        let ask = |k: &Key| {
            checks.result_of(k, || {
                ran.fetch_add(1, Ordering::SeqCst);
                (passed(), true)
            })
        };
        let keys = [
            key("a", true, "[]"),
            key("b", true, "[]"),
            key("a", false, "[]"),
            key("a", true, "[1]"),
        ];
        for k in keys.iter().chain(&keys) {
            assert_eq!(ask(k), passed());
        }
        assert_eq!(ran.load(Ordering::SeqCst), keys.len());
    }

    #[test]
    fn a_result_that_is_not_kept_is_asked_for_again_d133() {
        let checks = Checks::default();
        let k = key("a", true, "[]");
        let busy = failed("lock x is busy".into());
        assert_eq!(checks.result_of(&k, || (busy.clone(), false)), busy);
        assert_eq!(checks.result_of(&k, || (passed(), true)), passed());
        assert_eq!(checks.result_of(&k, || panic!("kept")), passed());
    }

    #[test]
    fn a_check_blocks_only_who_needs_its_result() {
        let checks = Checks::default();
        let (slow, other) = (key("a", true, "[]"), key("b", true, "[]"));
        let (inside, ran) = (Barrier::new(2), AtomicUsize::new(0));
        std::thread::scope(|s| {
            let first = s.spawn(|| {
                checks.result_of(&slow, || {
                    ran.fetch_add(1, Ordering::SeqCst);
                    inside.wait();
                    // Another check runs to its end meanwhile: a lock held here would hang it.
                    inside.wait();
                    (passed(), true)
                })
            });
            inside.wait();
            assert_eq!(checks.result_of(&other, || (passed(), true)), passed());
            let second = s.spawn(|| checks.result_of(&slow, || panic!("a second run")));
            inside.wait();
            for t in [first, second] {
                assert_eq!(t.join().ok(), Some(passed()));
            }
        });
        assert_eq!(ran.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn why_a_check_failed_is_redacted_d139() {
        let Some(f) = crate::testing::Fixture::new("check") else {
            return;
        };
        let redact = "[[policy.redact]]\nname = \"token\"\npattern = \"tok-[a-z]+\"\n";
        f.edit("[policy.approval]", &format!("{redact}[policy.approval]"));
        let session = f.session();
        let mut project = crate::ctx::load_project(Some(&f.root.join("repo")))
            .unwrap_or_else(|f| panic!("{}", f.message));
        project.source = Source::Ref {
            name: "main".into(),
            commit: "0".into(),
            blobs: BTreeMap::new(),
        };
        let mut e = project.config.executors["sh"].clone();
        e.check = Some(vec!["tok-abc".into()]);
        e.check_timeout = Some("5s".into());
        let (r, _) = run(&project, session.store(), &e);
        assert_eq!(r.state, CheckState::Failed);
        assert_eq!(
            r.detail.as_deref(),
            Some("\"[REDACTED:token]\" does not resolve")
        );
    }

    #[test]
    fn a_check_that_panics_lets_the_next_one_run() {
        let checks = Checks::default();
        let k = key("a", true, "[]");
        std::thread::scope(|s| {
            let died = s.spawn(|| checks.result_of(&k, || panic!("on purpose")));
            assert!(died.join().is_err());
        });
        assert_eq!(checks.result_of(&k, || (passed(), true)), passed());
    }
}
