//! Journal events, crash recovery and the outcome-to-exit mapping shared by `approve`, `wait` and
//! `status` (spec 11.6, 12.1, 13.3).

use std::collections::BTreeMap;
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
    // D36, D54: a choices command's stored stderr too.
    for c in &record.choices {
        let Some(summary) = &c.stderr else { continue };
        let path = run_dir.join("choices").join(&c.input).join("err.raw");
        let bytes = std::fs::read(path).unwrap_or_default();
        if ordo_exec::process::sha256_hex(&bytes) != summary.sha256 {
            bad.push(format!("choices {} stderr", c.input));
        }
    }
    bad
}

/// A sensitive artifact that is not known to be deleted (spec 11.8, D85).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    /// The run.
    pub run: String,
    /// The producing step's number.
    pub n: u32,
    /// The artifact's name.
    pub name: String,
    /// Why it is left: the last attempt's detail.
    pub detail: Option<String>,
}

impl Leftover {
    /// As JSON for `status --json` and `doctor --json`.
    pub fn to_json(&self) -> Value {
        serde_json::json!({ "run": self.run, "n": self.n, "name": self.name, "detail": self.detail })
    }
}

/// The run's sensitive artifacts not known to be deleted: the record's `deleted: false`
/// entries, then the journal's `artifact-deleted` events, the last attempt per artifact winning
/// (D85: `record.json` is never rewritten).
pub fn leftovers(run: &str, record: Option<&RunRecord>, events: &[Event]) -> Vec<Leftover> {
    let mut state: BTreeMap<(u32, String), (bool, Option<String>)> = BTreeMap::new();
    for s in record
        .into_iter()
        .flat_map(|r| r.steps.iter().chain(&r.finally))
    {
        for a in s
            .artifacts
            .iter()
            .filter(|a| a.sensitive && a.role == "produced")
        {
            state.insert((s.n, a.name.clone()), (a.deleted, a.detail.clone()));
        }
    }
    for e in events.iter().filter(|e| e.ev == "artifact-deleted") {
        let n = e.fields.get("n").and_then(Value::as_u64);
        let (Some(n), Some(name)) = (n.and_then(|n| u32::try_from(n).ok()), e.str_field("name"))
        else {
            continue;
        };
        let deleted = e.fields.get("deleted").and_then(Value::as_bool) == Some(true);
        let detail = e.str_field("detail").map(str::to_owned);
        state.insert((n, name.to_owned()), (deleted, detail));
    }
    state
        .into_iter()
        .filter(|(_, (deleted, _))| !deleted)
        .map(|((n, name), (_, detail))| Leftover {
            run: run.to_owned(),
            n,
            name,
            detail,
        })
        .collect()
}

/// A run, or the runs directory, that could not be read: its sensitive artifacts are unknown,
/// so it is listed, never taken as clean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The run; `None` when the runs directory itself could not be listed.
    pub run: Option<String>,
    /// What could not be read, and why.
    pub detail: String,
}

impl Unreadable {
    /// As JSON for `status --json` and `doctor --json`.
    pub fn to_json(&self) -> Value {
        serde_json::json!({ "run": self.run, "detail": self.detail })
    }

    /// The line `status`, `doctor` and the start's recovery report print.
    pub fn line(&self) -> String {
        match &self.run {
            Some(run) => format!("run unreadable: {run}: {}", self.detail),
            None => format!("runs unreadable: {}", self.detail),
        }
    }
}

/// Every run's leftovers in the project's state dir, and the runs that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllLeftovers {
    /// Sensitive artifacts not known to be deleted.
    pub files: Vec<Leftover>,
    /// Runs whose journal or record could not be read.
    pub unreadable: Vec<Unreadable>,
}

/// Every run's leftovers in the project's state dir. A runs directory, journal or record that
/// cannot be read is reported as unreadable, never as "nothing left".
pub fn all_leftovers(store: &ProjectStore) -> AllLeftovers {
    let mut out = AllLeftovers::default();
    let runs = match store.runs() {
        Ok(r) => r,
        Err(e) => {
            out.unreadable.push(Unreadable {
                run: None,
                detail: format!("runs: {e}"),
            });
            return out;
        }
    };
    for run in runs {
        let read = store
            .events(&run)
            .map_err(|e| format!("journal: {e}"))
            .and_then(|events| {
                let record = store
                    .read_record(&run)
                    .map_err(|e| format!("record: {e}"))?;
                Ok((events, record))
            });
        match read {
            Ok((events, record)) => out.files.extend(leftovers(&run, record.as_ref(), &events)),
            Err(detail) => out.unreadable.push(Unreadable {
                run: Some(run),
                detail,
            }),
        }
    }
    out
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

/// The steps started without a `step-ended` event (D91), by number.
pub fn in_flight(events: &[Event]) -> Vec<u64> {
    let n_of = |e: &Event| e.fields.get("n").and_then(Value::as_u64);
    let ended: Vec<u64> = events
        .iter()
        .filter(|e| e.ev == "step-ended")
        .filter_map(n_of)
        .collect();
    events
        .iter()
        .filter(|e| e.ev == "step-started")
        .filter_map(n_of)
        .filter(|n| !ended.contains(n))
        .collect()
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
            recovers: field("recovers"),
        },
        trees: Vec::new(),
        approvals: Vec::new(),
        inputs: Default::default(),
        executors: Default::default(),
        steps: Vec::new(),
        finally: Vec::new(),
        tzdb: None,
        choices: Vec::new(),
        obligations: ObligationsRecord::default(),
        release: None,
    }
}

/// Crash recovery (spec 11.6, D85) at operator-client start: first every leftover sensitive
/// file is retried; then every run without an `ended` event has its sensitive artifacts and
/// hand-off directories deleted, with targets from its `approval.json`, and is marked
/// `interrupted`. Nothing runs. Returns one line per action for the operator.
pub fn recover(
    store: &ProjectStore,
    project: &ordo_model::ProjectConfig,
) -> std::io::Result<Vec<String>> {
    let mut report = crate::recovery::retry_leftovers(store)?;
    for run in store.runs()? {
        let Ok(events) = store.events(&run) else {
            report.push(format!("{run}: journal unreadable; left as is"));
            continue;
        };
        if ended(&events).is_some() {
            continue;
        }
        let start = Instant::now();
        report.extend(crate::recovery::clean(store, &run, &events, start)?);
        let in_flight = !in_flight(&events).is_empty();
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
            let mut record = bare_record(
                &project.id,
                &run,
                created,
                RunState::Interrupted,
                "operator-client-died",
            );
            // D36: what the run's choices commands recorded before the crash.
            (record.approvals, record.choices) = crate::choices::from_events(&events);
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
    fn leftovers_combine_the_record_with_later_deletion_events_d85() {
        let start = Instant::now();
        let created = event("created", start, serde_json::json!({ "title": "t" }));
        let mut record = bare_record("p", "r-1", &created, RunState::Failed, "x");
        let mut step: ordo_model::record::StepRecord = serde_json::from_value(serde_json::json!({
            "n": 1, "stage": null, "id": "a", "type": "run", "executor": "sh",
            "handoff": null, "handoff_sha256": null, "handoff_encoding": null, "io": null,
            "text": "", "started": null, "ended": null, "rc_expected": 0, "rc": null,
            "killed": null, "outcome": null, "reason": null, "locks": [], "no_gates": null,
            "gates": [], "parsed": {}, "infos": [], "vars": [], "warnings": [],
            "redactions": {}, "artifacts": []
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        for (name, sensitive, deleted) in [
            ("a", true, false),
            ("b", true, false),
            ("c", false, false),
            ("d", true, true),
        ] {
            step.artifacts.push(ordo_model::record::ArtifactRecord {
                name: name.into(),
                sha256: String::new(),
                role: "produced".into(),
                deleted,
                sensitive,
                detail: (!deleted).then(|| "NotFound".into()),
            });
        }
        record.steps.push(step);
        let retried = event(
            "artifact-deleted",
            start,
            serde_json::json!({ "n": 1, "name": "b", "deleted": true, "detail": "already-absent" }),
        );
        let left = leftovers("r-1", Some(&record), &[created, retried]);
        assert_eq!(
            left.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        assert_eq!(left[0].detail.as_deref(), Some("NotFound"));
    }

    /// A crashed run `run` with a step in flight, approved with `doc` (stored when `store_doc`).
    fn crashed(store: &ProjectStore, run: &str, doc: &Value, store_doc: bool) {
        let start = Instant::now();
        let bytes = doc.to_string();
        store.create_run(run).unwrap_or_else(|e| panic!("{e}"));
        let sha = ordo_exec::process::sha256_hex(bytes.as_bytes());
        for e in [
            event(
                "created",
                start,
                serde_json::json!({ "title": "t", "release_required": true }),
            ),
            event(
                "approved",
                start,
                serde_json::json!({ "sha256": sha, "by": "me" }),
            ),
            event("step-started", start, serde_json::json!({ "n": 1 })),
        ] {
            store
                .append_event(run, &e)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        if store_doc {
            store
                .write_approval(run, bytes.as_bytes())
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn a_crash_during_a_choices_command_deletes_its_handoff_from_its_approval_json_d36_d85() {
        let dir = std::env::temp_dir().join(format!("ordo-recover-choices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.join("state"));
        let handoff = dir.join("handoff");
        let text = format!(
            "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.box]\nprogram = \"sh\"\nargs = [\"{{script}}\"]\nhandoff = \"file\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\nrouted = false\n[executors.box.file]\ndir = \"/h\"\nconsole_dir = '{}'\next = \".sh\"\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n",
            handoff.display()
        );
        let config = ordo_config::project_from_toml(&text).unwrap_or_else(|e| panic!("{e}"));
        let table = serde_json::to_value(&config.executors["box"]).unwrap_or_default();
        let doc = serde_json::json!({ "kind": "choices", "input": "t", "executor": { "name": "box", "table": table } });
        let bytes = doc.to_string();
        store.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        let start = Instant::now();
        let sha = ordo_exec::process::sha256_hex(bytes.as_bytes());
        for e in [
            event(
                "created",
                start,
                serde_json::json!({ "kind": "pipeline", "title": "t" }),
            ),
            event(
                crate::choices::APPROVED,
                start,
                serde_json::json!({ "input": "t", "sha256": sha }),
            ),
        ] {
            store
                .append_event("r-1", &e)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        store
            .write_approval("r-1", bytes.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(handoff.join("r-1")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(handoff.join("r-1").join("step-0.sh"), "x")
            .unwrap_or_else(|e| panic!("{e}"));
        recover(&store, &config).unwrap_or_else(|e| panic!("{e}"));
        assert!(!handoff.join("r-1").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovery_takes_its_targets_from_approval_json_and_marks_the_run_interrupted_d85() {
        let dir = std::env::temp_dir().join(format!("ordo-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.join("state"));
        let handoff = dir.join("handoff");
        let text = format!(
            "schema = 1\nid = \"p\"\nname = \"p\"\n[executors.box]\nprogram = \"sh\"\nargs = [\"{{script}}\"]\nhandoff = \"file\"\ndialect = \"sh\"\nos = \"linux\"\ntarget = \"local\"\nrouted = false\n[executors.box.file]\ndir = \"/h\"\nconsole_dir = '{}'\next = \".sh\"\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n",
            handoff.display()
        );
        let config = ordo_config::project_from_toml(&text).unwrap_or_else(|e| panic!("{e}"));
        let table = serde_json::to_value(&config.executors["box"]).unwrap_or_default();
        let doc =
            serde_json::json!({ "kind": "block", "executor": { "name": "box", "table": table } });
        crashed(&store, "r-1", &doc, true);
        crashed(&store, "r-2", &doc, false);
        for run in ["r-1", "r-2"] {
            std::fs::create_dir_all(handoff.join(run)).unwrap_or_else(|e| panic!("{e}"));
            std::fs::write(handoff.join(run).join("step-1.sh"), "x")
                .unwrap_or_else(|e| panic!("{e}"));
        }
        // The current config pointing elsewhere changes nothing: targets come from history.
        let mut moved = config.clone();
        if let Some(f) = moved.executors.get_mut("box").and_then(|e| e.file.as_mut()) {
            f.console_dir = dir.join("elsewhere").to_string_lossy().into_owned();
        }
        let report = recover(&store, &moved).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(report.len(), 4, "{report:?}");
        assert!(!handoff.join("r-1").exists());
        assert!(
            handoff.join("r-2").exists(),
            "no approval.json: nothing deleted"
        );
        let kinds = |run: &str| -> Vec<String> {
            store
                .events(run)
                .unwrap_or_default()
                .into_iter()
                .map(|e| e.ev)
                .collect()
        };
        assert_eq!(
            kinds("r-1"),
            [
                "created",
                "approved",
                "step-started",
                "handoff-deleted",
                "interrupted",
                "ended"
            ]
        );
        assert!(kinds("r-2").contains(&crate::recovery::UNVERIFIED.to_owned()));
        assert_eq!(crate::recovery::unverified(&store).len(), 1);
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
    fn recovery_deletes_sensitive_artifacts_first_d85() {
        let dir = std::env::temp_dir().join(format!("ordo-recover-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.join("state"));
        let root = dir.join("art");
        std::fs::create_dir_all(root.join("r-1")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("r-1").join("s.bin"), "secret").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("r-1").join("k.bin"), "kept").unwrap_or_else(|e| panic!("{e}"));
        let r = root.to_string_lossy().replace('\\', "/");
        let table = serde_json::json!({ "program": "sh", "handoff": "stdin", "dialect": "sh",
            "os": "linux", "target": "local", "artifacts": { "root": r, "console_root": r } });
        let pipe = ordo_config::pipeline_from_toml(
            "x.toml",
            "schema = 1\nid = \"x\"\nkind = \"pipeline\"\ntitle = \"t\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"run\"\nexecutor = \"loc\"\nscript = \"true\"\nno_gates = \"x\"\nproduces = [{ name = \"s\", path = \"s.bin\", sensitive = true }, { name = \"k\", path = \"k.bin\" }]\n",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let step = serde_json::to_value(pipe.stages[0].steps[0].as_run()).unwrap_or_default();
        let doc = serde_json::json!({ "kind": "pipeline", "executors": { "loc": { "table": table } },
            "steps": [ { "n": 1, "type": "run", "step": step } ] });
        crashed(&store, "r-1", &doc, true);
        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
        let config = ordo_config::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
        let report = recover(&store, &config).unwrap_or_else(|e| panic!("{e}"));
        assert!(!root.join("r-1").join("s.bin").exists(), "{report:?}");
        assert!(root.join("r-1").join("k.bin").exists());
        let events = store.events("r-1").unwrap_or_default();
        let deleted = events
            .iter()
            .position(|e| e.ev == "artifact-deleted")
            .unwrap_or(usize::MAX);
        let ended = events.iter().position(|e| e.ev == "ended").unwrap_or(0);
        assert!(deleted < ended, "sensitive artifacts first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_journal_or_record_is_reported_by_recovery_never_skipped() {
        let dir = std::env::temp_dir().join(format!("ordo-recover-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.join("state"));
        let runs = dir.join("state").join("runs");
        std::fs::create_dir_all(runs.join("r-j").join("events.jsonl"))
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(runs.join("r-r").join("record.json"))
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(runs.join("r-r").join("events.jsonl"), "").unwrap_or_else(|e| panic!("{e}"));
        let report = crate::recovery::retry_leftovers(&store).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            report
                .iter()
                .any(|l| l.starts_with("r-j: journal unreadable")),
            "{report:?}"
        );
        assert!(
            report
                .iter()
                .any(|l| l.starts_with("r-r: record unreadable")),
            "{report:?}"
        );
        let unverified = crate::recovery::unverified(&store);
        assert!(
            unverified.iter().any(
                |(r, why)| r.as_deref() == Some("r-j") && why.starts_with("journal unreadable")
            ),
            "{unverified:?}"
        );
        std::fs::remove_dir_all(&runs).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(&runs, "not a directory").unwrap_or_else(|e| panic!("{e}"));
        let unverified = crate::recovery::unverified(&store);
        assert!(
            matches!(unverified.as_slice(), [(None, why)] if why.starts_with("runs unreadable")),
            "{unverified:?}"
        );
        assert!(crate::recovery::retry_leftovers(&store).is_err());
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
