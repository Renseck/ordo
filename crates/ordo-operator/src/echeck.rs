//! The executor check (spec 6.3; D33, D34, D87): a fixed argv through `argv_prefix`, run at
//! operator-client start for every executor with `check`, and again at take for a snapshot
//! with no result. Its output is redacted before it reaches disk; a failed check refuses every
//! run on that executor (`policy-executor-check`, exit 11).

use crate::out::say;
use ordo_exec::visible::field;
use std::collections::BTreeMap;

use ordo_exec::env::{child_env, resolve_program};
use ordo_exec::fixed::{self, Fixed, FixedEnd};
use ordo_exec::redact::Rules;
use ordo_model::project::Executor;
use ordo_model::record::{CheckState, ExecutorRecord};
use ordo_store::ProjectStore;
use ordo_store::locks::{LockError, acquire_all};
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::human::Sink;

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

/// The results of one operator-client session, keyed by executor snapshot sha256 (D87).
#[derive(Debug, Default)]
pub struct Checks {
    results: BTreeMap<String, CheckResult>,
}

impl Checks {
    /// Runs the check of every executor of the project with one (operator-client start), and
    /// prints each result.
    pub fn at_start(project: &Project, store: &ProjectStore, human: &mut dyn Sink) -> Checks {
        let mut checks = Checks::default();
        for (name, e) in &project.config.executors {
            if e.check.is_none() {
                continue;
            }
            let Ok(table) = serde_json::to_value(e) else {
                continue;
            };
            let sha = ordo_exec::process::sha256_hex(table.to_string().as_bytes());
            let r = checks.result(project, store, e, &sha);
            say!(human, "{}", r.line(name));
        }
        checks
    }

    /// The result for an executor snapshot: the one this session has, or the check runs now
    /// (the definitions moved since the client started, D87).
    pub fn result(
        &mut self,
        project: &Project,
        store: &ProjectStore,
        executor: &Executor,
        snapshot_sha256: &str,
    ) -> CheckResult {
        if let Some(r) = self.results.get(snapshot_sha256) {
            return r.clone();
        }
        let r = run(project, store, executor);
        self.results.insert(snapshot_sha256.to_owned(), r.clone());
        r
    }
}

/// Runs one executor's check: only from definitions that passed the policy (D33), trying the
/// executor's locks without waiting (D87).
fn run(project: &Project, store: &ProjectStore, e: &Executor) -> CheckResult {
    let (Some(check), Some(timeout)) = (&e.check, &e.check_timeout) else {
        return CheckResult::default();
    };
    if matches!(project.source, Source::Worktree) {
        return CheckResult {
            detail: Some("definitions from the working tree: no check runs (D33)".into()),
            ..CheckResult::default()
        };
    }
    let failed = |detail: String| CheckResult {
        state: CheckState::Failed,
        detail: Some(detail),
        ..CheckResult::default()
    };
    let timeout = match ordo_config::check::parse_duration(timeout) {
        Ok(t) => t,
        Err(why) => return failed(why),
    };
    let _held = match acquire_all(store.dir(), &e.locks) {
        Ok(h) => h,
        Err(LockError::Busy(name)) => return failed(format!("lock {name} is busy")),
        Err(other) => return failed(other.to_string()),
    };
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
    let mut rules = match crate::driver::redact_rules(&project.config) {
        Ok(r) => r,
        Err(f) => return failed(f.message),
    };
    let output = Some(redacted(&mut rules, &run.stdout, &run.stderr));
    let (state, rc, detail) = match run.end {
        FixedEnd::Exited(Some(0)) => (CheckState::Passed, Some(0), None),
        FixedEnd::Exited(rc) => (
            CheckState::Failed,
            rc,
            Some("the check exited non-zero".into()),
        ),
        FixedEnd::Timeout => (CheckState::Failed, None, Some("timeout".into())),
        FixedEnd::Spawn(why) => (CheckState::Failed, None, Some(why)),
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
