//! Crash-recovery targets (spec 11.6, D85): what a run may delete comes from its stored
//! `approval.json`, after its sha256 matches the `approved` event, never from the current
//! project config. Sensitive artifacts go first, hand-off directories after; every attempt is
//! journaled. Leftover sensitive files are retried at every operator-client start.

use std::collections::BTreeMap;
use std::time::Instant;

use ordo_exec::artifacts::Deletion;
use ordo_model::facts::{Leftover, Unverified};
use ordo_model::pipeline::RunStep;
use ordo_model::project::Executor;
use ordo_store::{Event, ProjectStore};
use serde_json::{Value, json};

use crate::runs::{self, event};

/// The event that says a run's targets could not be verified; nothing of it was deleted.
pub const UNVERIFIED: &str = "recovery-unverified";

/// A sensitive artifact a run may have produced.
#[derive(Debug, Clone)]
pub struct Sensitive {
    /// The producing step's number.
    pub n: u32,
    /// The artifact's name.
    pub name: String,
    /// The producing step's executor, as approved.
    pub executor: String,
    /// The path under `<root>/<run-id>/`.
    pub path: String,
}

/// What recovery may delete for one run.
#[derive(Debug, Clone, Default)]
pub struct Targets {
    /// The executors as approved, by name.
    pub executors: BTreeMap<String, Executor>,
    /// Every sensitive artifact the run's steps declare.
    pub sensitive: Vec<Sensitive>,
}

/// The run's stored approval document, after its sha256 matched the `approved` event (D47,
/// D85); an error says why it may not be used.
pub fn stored_document(store: &ProjectStore, run: &str, events: &[Event]) -> Result<Value, String> {
    // The run's approval, or before it the latest choices-command approval (D36): each stored
    // its document as approval.json.
    let approved = events
        .iter()
        .rev()
        .find(|e| e.ev == "approved" || e.ev == crate::choices::APPROVED)
        .and_then(|e| e.str_field("sha256"))
        .ok_or("no approved event")?;
    let bytes = store
        .read_approval(run)
        .map_err(|e| format!("approval.json: {}", e.kind()))?
        .ok_or("no approval.json (made before it was stored)")?;
    if ordo_exec::process::sha256_hex(&bytes) != approved {
        return Err("approval.json does not match the approved event".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "approval.json does not parse".to_owned())
}

/// The run's targets from `approval.json` (D85); an error says why nothing may be deleted.
pub fn targets(store: &ProjectStore, run: &str, events: &[Event]) -> Result<Targets, String> {
    from_document(&stored_document(store, run, events)?)
}

/// The targets an approval document names: its executors' tables and the sensitive artifacts
/// of its run steps.
pub fn from_document(doc: &Value) -> Result<Targets, String> {
    let mut t = Targets::default();
    let table = |v: &Value| -> Result<Executor, String> {
        serde_json::from_value(v.clone()).map_err(|_| "an executor table does not parse".into())
    };
    if doc["kind"] == "block" || doc["kind"] == "choices" {
        let name = doc["executor"]["name"].as_str().ok_or("no executor name")?;
        t.executors
            .insert(name.to_owned(), table(&doc["executor"]["table"])?);
        return Ok(t);
    }
    for (name, e) in doc["executors"].as_object().into_iter().flatten() {
        t.executors.insert(name.clone(), table(&e["table"])?);
    }
    for s in doc["steps"].as_array().into_iter().flatten() {
        if s["type"] != "run" {
            continue;
        }
        let step: RunStep = serde_json::from_value(s["step"].clone())
            .map_err(|_| "a step does not parse".to_owned())?;
        let n = s["n"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("a step has no number")?;
        for p in step.produces.iter().filter(|p| p.sensitive) {
            t.sensitive.push(Sensitive {
                n,
                name: p.name.clone(),
                executor: step.executor.clone(),
                path: p.path.clone(),
            });
        }
    }
    Ok(t)
}

/// Deletes one sensitive artifact under its approved executor, re-validating the path (D32
/// grammar, D59 per-component check including `<run-id>`), and journals the attempt.
fn delete_journaled(
    store: &ProjectStore,
    run: &str,
    t: &Targets,
    s: &Sensitive,
    start: Instant,
) -> std::io::Result<Deletion> {
    let d = match t.executors.get(&s.executor) {
        Some(e) => crate::artifacts::delete_one(e, run, &s.path),
        None => Deletion::Failed(format!("executor {} is not in approval.json", s.executor)),
    };
    let fields = json!({ "n": s.n, "name": s.name, "deleted": d.deleted(), "detail": d.detail() });
    store.append_event(run, &event("artifact-deleted", start, fields))?;
    Ok(d)
}

/// Recovery step 1 (spec 11.6): the sensitive artifacts first, then the hand-off directories,
/// all from `approval.json`. Returns report lines; when the targets cannot be verified, nothing
/// is deleted and a `recovery-unverified` event says why.
pub fn clean(
    store: &ProjectStore,
    run: &str,
    events: &[Event],
    start: Instant,
) -> std::io::Result<Vec<String>> {
    let t = match targets(store, run, events) {
        Ok(t) => t,
        Err(why) => {
            store.append_event(run, &event(UNVERIFIED, start, json!({ "reason": why })))?;
            return Ok(vec![format!("{run}: nothing deleted: {why}")]);
        }
    };
    let mut report = Vec::new();
    for s in &t.sensitive {
        let d = delete_journaled(store, run, &t, s, start)?;
        report.push(format!(
            "{run}: sensitive artifact {} {}",
            s.name,
            describe(&d)
        ));
    }
    for (name, e) in &t.executors {
        let Some(file) = &e.file else { continue };
        let dir = std::path::Path::new(&file.console_dir).join(run);
        if !dir.exists() {
            continue;
        }
        let removed = std::fs::remove_dir_all(&dir);
        let error = removed.as_ref().err().map(|e| format!("{:?}", e.kind()));
        let fields = json!({ "executor": name, "removed": removed.is_ok(), "error": error });
        store.append_event(run, &event("handoff-deleted", start, fields))?;
        report.push(format!(
            "{run}: hand-off files of {name} removed: {}{}",
            removed.is_ok(),
            error.map(|e| format!(" ({e})")).unwrap_or_default()
        ));
    }
    Ok(report)
}

fn describe(d: &Deletion) -> String {
    match d {
        Deletion::Deleted => "deleted".into(),
        Deletion::AlreadyAbsent => "already absent".into(),
        Deletion::Failed(e) => format!("NOT deleted: {e}"),
    }
}

/// D85: at every operator-client start, before anything else, every sensitive file recorded
/// `deleted: false` is tried again under the run's approved targets; each attempt is journaled.
/// A run whose targets cannot be verified is reported, nothing of it deleted.
pub fn retry_leftovers(store: &ProjectStore) -> std::io::Result<Vec<String>> {
    retry(store, None)
}

/// The same for `these` files only: a run that lives has files of its own, and one that starts
/// meanwhile gets some (D112).
pub(crate) fn retry_these(
    store: &ProjectStore,
    these: &[Leftover],
) -> std::io::Result<Vec<String>> {
    retry(store, Some(these))
}

fn retry(store: &ProjectStore, only: Option<&[Leftover]>) -> std::io::Result<Vec<String>> {
    let mut report = Vec::new();
    let start = Instant::now();
    for run in store.runs()? {
        let events = match store.events(&run) {
            Ok(e) => e,
            Err(e) => {
                report.push(format!(
                    "{run}: journal unreadable, leftover sensitive files unknown and not retried: {e}"
                ));
                continue;
            }
        };
        let record = match store.read_record(&run) {
            Ok(r) => r,
            Err(e) => {
                report.push(format!(
                    "{run}: record unreadable, leftover sensitive files unknown and not retried: {e}"
                ));
                continue;
            }
        };
        let mut left = runs::leftovers(&run, record.as_ref(), &events);
        left.retain(|l| only.is_none_or(|these| these.contains(l)));
        if left.is_empty() {
            continue;
        }
        let t = match targets(store, &run, &events) {
            Ok(t) => t,
            Err(why) => {
                report.push(format!(
                    "{run}: leftover sensitive files not retried: {why}"
                ));
                continue;
            }
        };
        for l in &left {
            let Some(s) = t.sensitive.iter().find(|s| s.n == l.n && s.name == l.name) else {
                report.push(format!(
                    "{run}: {} is not in approval.json; not retried",
                    l.name
                ));
                continue;
            };
            let d = delete_journaled(store, &run, &t, s, start)?;
            report.push(format!("{run}: retried {}: {}", s.name, describe(&d)));
        }
    }
    Ok(report)
}

/// Runs whose recovery could not verify its targets (D85), with the reason: `status` and
/// `doctor` list them. A run whose journal cannot be read, or the runs directory itself
/// (`None`), is listed too: its recovery state is unknown, never taken as clean.
pub fn unverified(store: &ProjectStore) -> Vec<Unverified> {
    let runs = match store.runs() {
        Ok(r) => r,
        Err(e) => {
            return vec![Unverified {
                run: None,
                reason: format!("runs unreadable: {e}"),
            }];
        }
    };
    let mut out = Vec::new();
    for run in runs {
        let events = match store.events(&run) {
            Ok(e) => e,
            Err(e) => {
                out.push(Unverified {
                    run: Some(run),
                    reason: format!("journal unreadable: {e}"),
                });
                continue;
            }
        };
        let last = events.iter().rev().find(|e| e.ev == UNVERIFIED);
        if let Some(e) = last {
            out.push(Unverified {
                run: Some(run),
                reason: e.str_field("reason").unwrap_or_default().to_owned(),
            });
        }
    }
    out
}
