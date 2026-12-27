//! Journal events, crash recovery and the outcome-to-exit mapping shared by `approve`, `wait` and
//! `status` (spec 11.6, 12.1, 13.3).

use std::collections::BTreeMap;
use std::time::Instant;

use ordo_model::facts::{Leftover, Unreadable};
use ordo_model::record::{
    Definition, DefinitionSource, ObligationsRecord, ProbeRef, RefreshRef, RunKind, RunRecord,
    RunState,
};
use ordo_store::{Event, ProjectStore};
use serde_json::Value;

pub use ordo_store::view::{
    INVALID, NO_OUTER_JOB, POLICY_PREFIX, ended, exit_for, raw_mismatches, release_hash, state_name,
};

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
    let value = |k: &str| created.fields.get(k).cloned();
    let kind = value("kind").and_then(|v| serde_json::from_value(v).ok());
    let probe = value("probe").and_then(|v| serde_json::from_value(v).ok());
    RunRecord {
        record_schema: RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: run.into(),
        project: project.into(),
        kind: kind.unwrap_or(RunKind::Block),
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
        cancel: None,
        refresh: None,
        probe,
        choices_run: field("choices_run"),
        release: None,
    }
}

/// The refresh a run belongs to, as its `approved` event names it (D146).
pub fn refresh_of(events: &[Event]) -> Option<RefreshRef> {
    let approved = events.iter().find(|e| e.ev == "approved")?;
    serde_json::from_value(approved.fields.get("refresh")?.clone()).ok()
}

/// What a run probes. The `approved` event goes before `created`: the run of a choices command is
/// created before there is a value (D149).
pub fn probe_of(events: &[Event]) -> Option<ProbeRef> {
    let field = |ev: &str| {
        let e = events.iter().find(|e| e.ev == ev)?;
        serde_json::from_value(e.fields.get("probe")?.clone()).ok()
    };
    field("approved").or_else(|| field("created"))
}

/// The reason of a run its operator client did not live to end.
pub const CLIENT_DIED: &str = "operator-client-died";
/// The reason of a run that failed inside an operator client that lives on (D128).
pub const INTERNAL_ERROR: &str = "internal-error";

/// Ends a run that has no end and no live process as `interrupted`, with `reason`: its
/// sensitive artifacts and hand-off directories are deleted first, then the journal, then the
/// record. Returns one line per deletion, and why the record could not be written: the run has
/// its end by then.
pub(crate) fn interrupt(
    store: &ProjectStore,
    project: &str,
    run: &str,
    events: &[Event],
    reason: &str,
) -> std::io::Result<(Vec<String>, std::io::Result<()>)> {
    let start = Instant::now();
    let report = crate::recovery::clean(store, run, events, start)?;
    let outcome = (!in_flight(events).is_empty()).then_some("interrupted");
    let fields = serde_json::json!({ "outcome": outcome });
    store.append_event(run, &event("interrupted", start, fields))?;
    let fields =
        serde_json::json!({ "state": "interrupted", "reason": reason, "outcome": outcome });
    store.append_event(run, &event("ended", start, fields))?;
    let Some(created) = events.first().filter(|e| e.ev == "created") else {
        return Ok((report, Ok(())));
    };
    let mut record = bare_record(project, run, created, RunState::Interrupted, reason);
    // D36: what the run's choices commands recorded before it was interrupted.
    (record.approvals, record.choices) = crate::choices::from_events(events);
    record.cancel = crate::requests::from_events(events);
    record.refresh = refresh_of(events);
    record.probe = probe_of(events);
    let approved = events.iter().find(|e| e.ev == "approved");
    let choices_run = approved.and_then(|e| e.str_field("choices_run"));
    record.choices_run = choices_run.map(str::to_owned).or(record.choices_run);
    record.title = ordo_store::view::approved_title(events).unwrap_or(record.title);
    Ok((report, store.write_record(&record)))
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
        let (lines, recorded) = interrupt(store, &project.id, &run, &events, CLIENT_DIED)?;
        report.extend(lines);
        recorded?;
        report.push(format!("{run}: marked interrupted"));
    }
    for sub in store.orphaned_takes()? {
        report.push(orphaned(store, &sub)?);
    }
    Ok(report)
}

/// What became of `sub`, taken and left: no run was made of it, or its client died between the
/// run's `created` event and the approval (D140). A run stands for its entry, which then goes.
fn orphaned(store: &ProjectStore, sub: &str) -> std::io::Result<String> {
    let Some(run) = store.run_for_submission(sub)? else {
        return Ok(format!(
            "{sub}: taken by an operator client that died before creating its run; resubmit it"
        ));
    };
    let approved = store.events(&run)?.iter().any(|e| e.ev == "approved");
    store.finish_take(sub)?;
    Ok(if approved {
        format!("{sub}: its run is {run}; the entry it left in the queue is removed")
    } else {
        format!("{sub}: its run {run} was interrupted before the approval; resubmit it")
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
    fn a_probe_run_that_was_cut_off_is_recorded_as_one_d146() {
        let dir = std::env::temp_dir().join(format!("ordo-cut-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        store.create_run("r-1").unwrap_or_else(|e| panic!("{e}"));
        let probe = json!({ "id": "disk", "value": "alpha", "definition_sha256": "d0" });
        let refresh = json!({ "id": "f-1", "sha256": "f0" });
        let created = json!({ "kind": "probe", "probe": probe, "choices_run": "r-0" });
        for (ev, fields) in [
            ("created", created),
            ("approved", json!({ "sha256": "a0", "refresh": refresh })),
        ] {
            let line = event(ev, Instant::now(), fields);
            store
                .append_event("r-1", &line)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let events = store.events("r-1").unwrap_or_else(|e| panic!("{e}"));
        let done = interrupt(&store, "p", "r-1", &events, CLIENT_DIED);
        assert!(done.is_ok_and(|(_, recorded)| recorded.is_ok()));
        let record = store.read_record("r-1").ok().flatten();
        let record = serde_json::to_value(record).unwrap_or_default();
        assert_eq!(record["kind"], "probe");
        assert_eq!(record["probe"], probe);
        assert_eq!(record["refresh"], refresh);
        assert_eq!(record["choices_run"], "r-0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_entry_left_taken_says_whether_a_run_was_made_of_it_d140() {
        let dir = std::env::temp_dir().join(format!("ordo-orphans-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let ok = |r: std::io::Result<()>| r.unwrap_or_else(|e| panic!("{e}"));
        for (sub, run, events) in [
            ("s-1", None, vec![]),
            ("s-2", Some("r-2"), vec!["created"]),
            ("s-3", Some("r-3"), vec!["created", "approved"]),
        ] {
            ok(store.enqueue(sub, b"{}"));
            ok(store.take(sub).map(|_| ()));
            let Some(run) = run else {
                continue;
            };
            ok(store.create_run(run).map(|_| ()));
            for ev in events {
                let fields = serde_json::json!({ "submission": sub });
                ok(store.append_event(run, &event(ev, Instant::now(), fields)));
            }
        }
        let line = |sub: &str| orphaned(&store, sub).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            line("s-1"),
            "s-1: taken by an operator client that died before creating its run; resubmit it"
        );
        assert_eq!(
            line("s-2"),
            "s-2: its run r-2 was interrupted before the approval; resubmit it"
        );
        assert_eq!(
            line("s-3"),
            "s-3: its run is r-3; the entry it left in the queue is removed"
        );
        assert_eq!(store.orphaned_takes().unwrap_or_default(), ["s-1"]);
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
            unverified
                .iter()
                .any(|u| u.run.as_deref() == Some("r-j")
                    && u.reason.starts_with("journal unreadable")),
            "{unverified:?}"
        );
        std::fs::remove_dir_all(&runs).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(&runs, "not a directory").unwrap_or_else(|e| panic!("{e}"));
        let unverified = crate::recovery::unverified(&store);
        assert!(
            matches!(unverified.as_slice(), [u] if u.run.is_none() && u.reason.starts_with("runs unreadable")),
            "{unverified:?}"
        );
        assert!(crate::recovery::retry_leftovers(&store).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
