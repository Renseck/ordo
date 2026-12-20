//! Journal events, crash recovery and the outcome-to-exit mapping shared by `approve`, `wait` and
//! `status` (spec 11.6, 12.1, 13.3).

use std::time::Instant;

use ordo_model::record::{
    Definition, DefinitionSource, ObligationsRecord, RunKind, RunRecord, RunState,
};
use ordo_store::{Event, ProjectStore};
use serde_json::Value;

use crate::exit::Exit;

/// The hash a release covers: sha256 over the record serialised as `release` writes it
/// (`serde_json::to_vec_pretty`) with `release` set to null (spec 12.3).
pub fn release_hash(record: &RunRecord) -> Result<String, serde_json::Error> {
    let mut bare = record.clone();
    bare.release = None;
    let bytes = serde_json::to_vec_pretty(&bare)?;
    Ok(ordo_exec::process::sha256_hex(&bytes))
}

/// D54: re-hashes every raw file the record has a sha256 for (`out.raw`, `err.raw` of main and
/// finally steps) and names each that no longer matches, as `step <n> <stream>`.
pub fn raw_mismatches(record: &RunRecord, run_dir: &std::path::Path) -> Vec<String> {
    let mut bad = Vec::new();
    for s in record.steps.iter().chain(&record.finally) {
        let dir = run_dir.join("steps").join(s.n.to_string());
        // D45, D54: a parser script's stored stderr is re-hashed like the step's streams.
        for (i, p) in s.parsers.iter().enumerate() {
            let Some(summary) = &p.stderr else { continue };
            let k = i + 1;
            let bytes = std::fs::read(dir.join(format!("parser-{k}.err.raw"))).unwrap_or_default();
            if ordo_exec::process::sha256_hex(&bytes) != summary.sha256 {
                bad.push(format!("step {} parser {k} stderr", s.n));
            }
        }
        let Some(output) = &s.output else {
            continue;
        };
        for (stream, summary) in [("out", &output.out), ("err", &output.err)] {
            if summary.sha256.is_empty() {
                continue;
            }
            let bytes = std::fs::read(dir.join(format!("{stream}.raw"))).unwrap_or_default();
            if ordo_exec::process::sha256_hex(&bytes) != summary.sha256 {
                bad.push(format!("step {} {stream}", s.n));
            }
        }
    }
    bad
}

/// What a record's release says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseCheck {
    /// Not released: no `release` in the record.
    Absent,
    /// Released, and the record still hashes to `release.sha256`.
    Verified,
    /// `release` is present but the record no longer hashes to its sha256: read as unreleased.
    Mismatch,
}

/// Checks a record's release. Only the record decides; a journal `released` event alone never
/// releases anything.
pub fn check_release(record: &RunRecord) -> ReleaseCheck {
    let Some(release) = &record.release else {
        return ReleaseCheck::Absent;
    };
    match release_hash(record) {
        Ok(hash) if hash == release.sha256 => ReleaseCheck::Verified,
        _ => ReleaseCheck::Mismatch,
    }
}

/// The record format this binary writes.
pub const RECORD_SCHEMA: u32 = 1;

/// Now, as journals and records write it.
pub fn now() -> String {
    ordo_store::files::rfc3339(jiff::Timestamp::now())
}

/// A journal event at `mono` since the run's start.
pub fn event(ev: &str, start: Instant, fields: Value) -> Event {
    Event {
        t: now(),
        mono_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        ev: ev.into(),
        fields: fields.as_object().cloned().unwrap_or_default(),
    }
}

/// A run state's wire name.
pub fn state_name(state: RunState) -> String {
    serde_json::to_value(state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The run reason of a block the policy refused when it was taken (dirty, forbid, filter):
/// `policy-<kind>`; such a run ends rejected and exits 11 (spec 13.3).
pub const POLICY_PREFIX: &str = "policy-";

/// The run reason of a tty block refused because the operator client is not in its own job
/// (D27): rejected, exit 13.
pub const NO_OUTER_JOB: &str = "no-outer-job";

/// The run reason of a block that was invalid when taken: rejected, exit 10.
pub const INVALID: &str = "invalid";

/// The exit code of a terminal run (spec 13.3), from its state, its step outcome and its reason.
pub fn exit_for(state: RunState, outcome: Option<&str>, reason: Option<&str>) -> Exit {
    let unknown = matches!(outcome, Some("unknown_on_target" | "interrupted"));
    let policy = reason.is_some_and(|r| r.starts_with(POLICY_PREFIX));
    match state {
        _ if unknown => Exit::Interrupted,
        RunState::Succeeded => Exit::Ok,
        RunState::Failed => Exit::Failed,
        RunState::Cancelled => Exit::Cancelled,
        RunState::Interrupted => Exit::Interrupted,
        RunState::Rejected if policy => Exit::Policy,
        RunState::Rejected if reason == Some(INVALID) => Exit::Invalid,
        RunState::Rejected if reason == Some(NO_OUTER_JOB) => Exit::State,
        RunState::Rejected | RunState::Withdrawn => Exit::Rejected,
        _ => Exit::Internal,
    }
}

/// The `ended` event of a journal, if the run ended.
pub fn ended(events: &[Event]) -> Option<&Event> {
    events.iter().rev().find(|e| e.ev == "ended")
}

/// A record for a run that never reached its own end (crash recovery, refusals before the
/// step): built from the `created` event.
pub fn bare_record(
    project: &str,
    run: &str,
    created: &Event,
    state: RunState,
    reason: &str,
) -> RunRecord {
    let field = |k: &str| created.str_field(k).map(str::to_owned);
    RunRecord {
        record_schema: RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: run.into(),
        project: project.into(),
        kind: if field("kind").as_deref() == Some("pipeline") {
            RunKind::Pipeline
        } else {
            RunKind::Block
        },
        title: field("title").unwrap_or_default(),
        state,
        reason: Some(reason.into()),
        release_required: created
            .fields
            .get("release_required")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        created: created.t.clone(),
        started: None,
        ended: Some(now()),
        duration_ms: None,
        definition: Definition {
            source: DefinitionSource::Submission,
            git_ref: None,
            commit: None,
            blobs: Default::default(),
            submission_sha256: field("submission_sha256"),
            submitted_by: field("submitted_by"),
            context: field("context"),
        },
        trees: Vec::new(),
        approvals: Vec::new(),
        inputs: Default::default(),
        executors: Default::default(),
        steps: Vec::new(),
        finally: Vec::new(),
        obligations: ObligationsRecord::default(),
        release: None,
    }
}

/// Crash recovery (spec 11.6) at operator-client start: every run without an `ended` event has
/// its hand-off directories removed first, then is marked `interrupted`. Nothing runs. Returns
/// one line per action for the operator.
pub fn recover(
    store: &ProjectStore,
    project: &ordo_model::ProjectConfig,
) -> std::io::Result<Vec<String>> {
    let mut report = Vec::new();
    for run in store.runs()? {
        let Ok(events) = store.events(&run) else {
            report.push(format!("{run}: journal unreadable; left as is"));
            continue;
        };
        if ended(&events).is_some() {
            continue;
        }
        let start = Instant::now();
        for (name, e) in &project.executors {
            let Some(file) = &e.file else { continue };
            let dir = std::path::Path::new(&file.console_dir).join(&run);
            if !dir.exists() {
                continue;
            }
            let removed = std::fs::remove_dir_all(&dir).is_ok();
            let ev = event(
                "handoff-deleted",
                start,
                serde_json::json!({ "executor": name, "removed": removed }),
            );
            store.append_event(&run, &ev)?;
            report.push(format!(
                "{run}: hand-off files of {name} removed: {removed}"
            ));
        }
        let in_flight = events.iter().any(|e| e.ev == "step-started")
            && !events.iter().any(|e| e.ev == "step-ended");
        let outcome = in_flight.then_some("interrupted");
        store.append_event(
            &run,
            &event(
                "interrupted",
                start,
                serde_json::json!({ "outcome": outcome }),
            ),
        )?;
        store.append_event(
            &run,
            &event(
                "ended",
                start,
                serde_json::json!({ "state": "interrupted", "reason": "operator-client-died", "outcome": outcome }),
            ),
        )?;
        if let Some(created) = events.first().filter(|e| e.ev == "created") {
            let record = bare_record(
                &project.id,
                &run,
                created,
                RunState::Interrupted,
                "operator-client-died",
            );
            store.write_record(&record)?;
        }
        report.push(format!("{run}: marked interrupted"));
    }
    for sub in store.orphaned_takes()? {
        report.push(format!(
            "{sub}: taken by an operator client that died before creating its run; resubmit it"
        ));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_removes_handoff_files_first_and_marks_the_run_interrupted() {
        let dir = std::env::temp_dir().join(format!("ordo-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.join("state"));
        let handoff = dir.join("handoff");
        let text = format!(
            "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.box]\nprogram = \"sh\"\nargs = [\"{{script}}\"]\nhandoff = \"file\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\nrouted = false\n[executors.box.file]\ndir = \"/h\"\nconsole_dir = '{}'\next = \".sh\"\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n",
            handoff.display()
        );
        let config = ordo_config::project_from_toml(&text).unwrap_or_else(|e| panic!("{e}"));
        let start = Instant::now();
        store.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        let created = event(
            "created",
            start,
            serde_json::json!({ "title": "t", "release_required": true }),
        );
        store
            .append_event("r-1", &created)
            .unwrap_or_else(|e| panic!("{e}"));
        store
            .append_event(
                "r-1",
                &event("step-started", start, serde_json::json!({ "n": 1 })),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(handoff.join("r-1")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(handoff.join("r-1").join("step-1.sh"), "x")
            .unwrap_or_else(|e| panic!("{e}"));
        let report = recover(&store, &config).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(report.len(), 2, "{report:?}");
        assert!(!handoff.join("r-1").exists());
        let events = store.events("r-1").unwrap_or_default();
        let kinds: Vec<&str> = events.iter().map(|e| e.ev.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "created",
                "step-started",
                "handoff-deleted",
                "interrupted",
                "ended"
            ]
        );
        let record = store
            .read_record("r-1")
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("no record"));
        assert_eq!(record.state, RunState::Interrupted);
        assert!(recover(&store, &config).unwrap_or_default().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_states_map_to_the_documented_codes() {
        let code = |state, outcome, reason| exit_for(state, outcome, reason);
        assert_eq!(code(RunState::Succeeded, Some("passed"), None), Exit::Ok);
        assert_eq!(
            code(RunState::Failed, Some("failed"), Some("rc")),
            Exit::Failed
        );
        assert_eq!(
            code(RunState::Failed, Some("unknown_on_target"), None),
            Exit::Interrupted
        );
        assert_eq!(code(RunState::Cancelled, None, None), Exit::Cancelled);
        assert_eq!(code(RunState::Interrupted, None, None), Exit::Interrupted);
        assert_eq!(
            code(RunState::Rejected, None, Some("declined")),
            Exit::Rejected
        );
        assert_eq!(
            code(RunState::Rejected, None, Some("policy-forbid")),
            Exit::Policy
        );
        assert_eq!(
            code(RunState::Rejected, None, Some("policy-dirty")),
            Exit::Policy
        );
        assert_eq!(code(RunState::Rejected, None, Some(INVALID)), Exit::Invalid);
        assert_eq!(
            code(RunState::Rejected, None, Some(NO_OUTER_JOB)),
            Exit::State
        );
        assert_eq!(code(RunState::Withdrawn, None, None), Exit::Rejected);
        assert_eq!(state_name(RunState::WaitingHuman), "waiting_human");
    }
}
