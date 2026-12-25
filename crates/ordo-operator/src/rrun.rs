//! Recovery runs (spec 11.6, D47, D91, D92): after crash recovery, an interrupted pipeline run's
//! finally steps that did not end are offered as a new run built from its stored approval
//! document. The stored document is history; the human's new approval of the recovery
//! document is the authority (hard rule 3).

use crate::admission::Admission;
use crate::human::{Approval, Human, Phase, ask_run};
use crate::out::{note, say};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use ordo_exec::template::{Slot, Template};
use ordo_model::names::var_name;
use ordo_model::pipeline::{FinallyWhen, Pipeline, PipelineKind, RunStep, Step};
use ordo_model::record::RunState;
use ordo_store::{Event, ProjectStore};
use serde_json::{Value, json};

use crate::ctx::Project;
use crate::echeck::Checks;
use crate::exit::{CmdResult, Exit, Fail};
use crate::pipeline::{ExecPrep, Kind, Origin, PPrepared, PStep, RecoveredVar, Recovery, document};
use crate::runs::{self, event};
use crate::session::Session;
use crate::trees::Trees;

/// The event in the interrupted run that names its recovery run: it is offered once (D91).
pub const RECOVERED_BY: &str = ordo_store::view::RECOVERED_BY;

/// An interrupted run that may be offered a recovery.
pub struct Candidate {
    /// The run.
    pub run: String,
    events: Vec<Event>,
}

/// The runs to offer, and what could not be read: never taken as "no offers" (D127).
#[derive(Default)]
pub struct Candidates {
    /// The runs, oldest first.
    pub found: Vec<Candidate>,
    /// One line per run, or for all of them, that could not be read.
    pub errors: Vec<String>,
}

/// The interrupted runs to offer: runs of pipelines and probes ended `interrupted` by crash
/// recovery or by the repair of a failed run (D128), which started a step and were not offered
/// before (D156).
pub(crate) fn candidates(store: &ProjectStore) -> Candidates {
    let mut out = Candidates::default();
    let runs = match store.runs() {
        Ok(r) => r,
        Err(e) => {
            out.errors
                .push(format!("no recovery offered: runs unreadable: {e}"));
            return out;
        }
    };
    for run in runs {
        match store.events(&run) {
            Ok(events) if offerable(&events) => out.found.push(Candidate { run, events }),
            Ok(_) => {}
            Err(e) => out.errors.push(format!(
                "{run}: no recovery offered: journal unreadable: {e}"
            )),
        }
    }
    out
}

/// Whether the clean-up of a run is still owed. Its finally steps run only when a main step was
/// spawned (D46), and `step-started` is on disk before the spawn. A recovery run is owed it
/// always: the run it recovers did start steps, and is not offered again (D156).
fn offerable(events: &[Event]) -> bool {
    let created = events.first();
    let kind = created.and_then(|e| e.str_field("kind"));
    let recovers = created.is_some_and(|e| e.str_field("recovers").is_some());
    let owed = recovers || events.iter().any(|e| e.ev == "step-started");
    let has_finally = matches!(kind, Some("pipeline" | "probe"));
    let reason = runs::ended(events).and_then(|e| e.str_field("reason"));
    let interrupted = matches!(reason, Some(runs::CLIENT_DIED | runs::INTERNAL_ERROR));
    let offered = events.iter().any(|e| e.ev == RECOVERED_BY);
    has_finally && owed && interrupted && !offered
}

/// What became of a candidate.
pub enum Offer {
    /// Its recovery run, to show and approve.
    Ready(Box<Ready>),
    /// Every finally step already ran: nothing to offer.
    Nothing,
    /// It cannot be offered; the line says why.
    Refused(String),
}

/// A prepared recovery run and the definitions it was prepared with (D129).
pub struct Ready {
    pub(crate) project: Arc<Project>,
    /// The recovery run.
    pub prepared: PPrepared,
}

/// Builds the recovery run of `of`.
pub(crate) fn prepare_offer(
    project: Arc<Project>,
    store: &ProjectStore,
    of: &Candidate,
    checks: &Checks,
) -> Offer {
    match prepare(&project, store, &of.run, &of.events, checks) {
        Ok(Some(prepared)) => Offer::Ready(Box::new(Ready { project, prepared })),
        Ok(None) => Offer::Nothing,
        Err(why) => refused(&of.run, &why),
    }
}

/// The offer of `run` that cannot be made.
pub(crate) fn refused(run: &str, why: &str) -> Offer {
    Offer::Refused(format!("{run}: no recovery offered: {why}"))
}

/// The step ids of the interrupted run's `step-ended` events, with their outcome, and its
/// journaled vars (D91, D92).
fn journal_state(
    events: &[Event],
) -> (
    BTreeMap<String, String>,
    BTreeMap<(String, String), RecoveredVar>,
) {
    let mut ended = BTreeMap::new();
    let mut vars = BTreeMap::new();
    for e in events.iter().filter(|e| e.ev == "step-ended") {
        let Some(id) = e.str_field("id") else {
            continue;
        };
        let outcome = e.str_field("outcome").unwrap_or("unknown");
        ended.insert(id.to_owned(), outcome.to_owned());
        for v in e
            .fields
            .get("vars")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(name) = v["name"].as_str() else {
                continue;
            };
            let value = if v["redacted"] == true {
                RecoveredVar::Redacted
            } else {
                RecoveredVar::Value(v["value"].as_str().unwrap_or_default().to_owned())
            };
            vars.insert((id.to_owned(), name.to_owned()), value);
        }
    }
    (ended, vars)
}

/// Builds the recovery run of `run` from its stored document, or says why it cannot be
/// offered. `Ok(None)` when every finally step already ran.
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    run: &str,
    events: &[Event],
    checks: &Checks,
) -> Result<Option<PPrepared>, String> {
    let doc = crate::recovery::stored_document(store, run, events)?;
    let approved_sha256 = events
        .iter()
        .find(|e| e.ev == "approved")
        .and_then(|e| e.str_field("sha256"))
        .unwrap_or_default()
        .to_owned();
    let (ended, mut vars) = journal_state(events);
    let started: BTreeSet<String> = events
        .iter()
        .filter(|e| e.ev == "step-started")
        .filter_map(|e| e.fields.get("n").and_then(Value::as_u64))
        .filter_map(|n| step_id_at(&doc, n))
        .collect();
    let mut executors = BTreeMap::new();
    for (name, e) in doc["executors"].as_object().into_iter().flatten() {
        let snapshot = e["snapshot_sha256"].as_str().unwrap_or_default().to_owned();
        let executor: ordo_model::project::Executor = serde_json::from_value(e["table"].clone())
            .map_err(|_| "a stored executor table does not parse".to_owned())?;
        // D34, D87: the check of the stored snapshot; a failed one refuses the offer.
        let check = checks.result(project, store, &executor, &snapshot);
        if check.state == ordo_model::record::CheckState::Failed {
            return Err(format!("{}: {}", crate::echeck::REFUSED, check.line(name)));
        }
        executors.insert(
            name.clone(),
            ExecPrep::from_table(e["table"].clone(), snapshot, check)?,
        );
    }
    // Every declared `sets` of the interrupted run, to name the var placeholders.
    let mut declared: Vec<(String, String)> = Vec::new();
    let mut produced = BTreeMap::new();
    let mut steps = Vec::new();
    let mut already_ran = Vec::new();
    let mut in_flight = Vec::new();
    let mut finally = Vec::new();
    let stored: Vec<&Value> = doc["steps"].as_array().into_iter().flatten().collect();
    for s in &stored {
        let Ok(step) = serde_json::from_value::<RunStep>(s["step"].clone()) else {
            continue;
        };
        declared.extend(step.sets.iter().map(|n| (step.id.clone(), n.clone())));
        produced.extend(step.produces.iter().map(|p| (p.name.clone(), p.clone())));
    }
    // A recovery run interrupted in turn (its document has a `recovery` block): what it
    // recovered carries over, so the chain loses neither names nor values.
    let mut fill_ended: BTreeSet<String> = ended.keys().cloned().collect();
    inherit(
        &doc["recovery"],
        &mut declared,
        &mut produced,
        &mut fill_ended,
        &mut vars,
    )?;
    let inputs: BTreeMap<String, String> =
        serde_json::from_value(doc["inputs"].clone()).unwrap_or_default();
    let run_id = store.new_run_id().map_err(|e| e.to_string())?;
    let name_of = |step: &str, var: &str| {
        declared
            .iter()
            .find(|(s, n)| s == step && var_name(s, n) == var)
            .map(|(_, n)| n.clone())
    };
    for s in stored.iter().filter(|s| !s["finally"].is_null()) {
        let step: RunStep = serde_json::from_value(s["step"].clone())
            .map_err(|_| "a stored finally step does not parse".to_owned())?;
        if let Some(outcome) = ended.get(&step.id) {
            already_ran.push((step.id.clone(), outcome.clone()));
            continue;
        }
        if started.contains(&step.id) {
            in_flight.push(step.id.clone());
        }
        let executor = &executors
            .get(&step.executor)
            .ok_or_else(|| format!("executor {} is not in the stored document", step.executor))?
            .executor;
        let text = s["step_text"].as_str().unwrap_or_default();
        let parser_texts: Vec<Option<String>> =
            serde_json::from_value(s["parser_texts"].clone()).unwrap_or_default();
        let slots: Vec<(String, String)> = Template::from_static(executor.dialect, text, &name_of)?
            .slots()
            .into_iter()
            .filter_map(|slot| match slot {
                Slot::Var { step, name } => Some((step.clone(), name.clone())),
                Slot::Nonce => None,
            })
            .collect();
        let script = script_of(text)?;
        let parsers: Vec<Option<&str>> = parser_texts
            .iter()
            .map(|t| t.as_deref().map(script_of).transpose())
            .collect::<Result<_, _>>()?;
        let build = |id: &str| {
            crate::pipeline::recovery_prep(
                project, id, &inputs, &produced, &step, executor, &slots, script, &parsers,
            )
        };
        // The stored texts must rebuild byte for byte for the interrupted run before they are
        // built for the recovery run: only the run id and what derives from it change.
        let old = build(run)?;
        if old.text != text || old.parser_texts != parser_texts {
            return Err(format!(
                "the stored text of step {} does not rebuild; no recovery offered",
                step.id
            ));
        }
        let prep = build(&run_id)?;
        let n = u32::try_from(steps.len() + 1).unwrap_or(u32::MAX);
        finally.push(Step::Run(Box::new(step.clone())));
        steps.push(PStep {
            n,
            stage: None,
            id: step.id.clone(),
            finally: step.when.or(Some(FinallyWhen::Offer)),
            kind: Kind::Run(Box::new(prep)),
        });
    }
    if steps.is_empty() {
        return Ok(None);
    }
    let mut config = project.config.clone();
    config.executors = executors
        .iter()
        .map(|(n, e)| (n.clone(), e.executor.clone()))
        .collect();
    let order: Vec<String> = executors.keys().cloned().collect();
    let checked =
        Trees::check(&order, &config, store, &config.policy.definitions).map_err(|f| f.message)?;
    let trees = checked.records();
    let title = format!(
        "recovery of {run}: {}",
        doc["title"].as_str().unwrap_or_default()
    );
    let pipeline = Pipeline {
        schema: 1,
        id: doc["pipeline"].as_str().unwrap_or_default().to_owned(),
        kind: PipelineKind::Pipeline,
        title: title.clone(),
        release: None,
        locks: Vec::new(),
        for_each: None,
        stale_after: None,
        inputs: BTreeMap::new(),
        stages: Vec::new(),
        finally,
    };
    // Without its locks a recovery run could run next to whoever holds them now.
    let run_locks = serde_json::from_value(doc["locks"].clone())
        .map_err(|_| "the stored pipeline locks do not parse".to_owned())?;
    let commit = doc["definitions"]["commit"].as_str().map(str::to_owned);
    let mut p = PPrepared {
        pipeline,
        path: doc["path"].as_str().unwrap_or_default().to_owned(),
        run_id,
        title,
        inputs,
        fixed: BTreeSet::new(),
        run_locks,
        main: 0,
        steps,
        executors,
        lints: Vec::new(),
        trees,
        checked,
        commit,
        release_required: doc["release_required"].as_bool().unwrap_or(true),
        origin: Origin::Start,
        doc_sha256: String::new(),
        produced,
        recovery: Some(Recovery {
            run: run.to_owned(),
            approved_sha256,
            ended: fill_ended,
            vars,
            already_ran,
            in_flight,
            declared,
        }),
        pre: None,
        probe: None,
        choices_run: None,
        refresh: None,
    };
    p.doc_sha256 = ordo_exec::process::sha256_hex(document(&p, project).to_string().as_bytes());
    Ok(Some(p))
}

/// Takes over a stored recovery block (a recovery run that was itself interrupted): its
/// declared names, produced artifacts, ended steps and vars. The run's own journal wins for a
/// var both hold. Nothing when `recovery` is null.
fn inherit(
    recovery: &Value,
    declared: &mut Vec<(String, String)>,
    produced: &mut BTreeMap<String, ordo_model::pipeline::Produce>,
    ended: &mut BTreeSet<String>,
    vars: &mut BTreeMap<(String, String), RecoveredVar>,
) -> Result<(), String> {
    if recovery.is_null() {
        return Ok(());
    }
    let bad = |what: &str| format!("the stored recovery block's {what} does not parse");
    let pairs: Vec<BTreeMap<String, String>> =
        serde_json::from_value(recovery["declared"].clone()).map_err(|_| bad("declared"))?;
    for p in pairs {
        let (Some(step), Some(name)) = (p.get("step"), p.get("name")) else {
            return Err(bad("declared"));
        };
        declared.push((step.clone(), name.clone()));
    }
    let stored: BTreeMap<String, ordo_model::pipeline::Produce> =
        serde_json::from_value(recovery["produced"].clone()).map_err(|_| bad("produced"))?;
    for (name, p) in stored {
        produced.entry(name).or_insert(p);
    }
    let steps: Vec<String> =
        serde_json::from_value(recovery["steps_ended"].clone()).map_err(|_| bad("steps_ended"))?;
    ended.extend(steps);
    for v in recovery["vars"].as_array().into_iter().flatten() {
        let (Some(step), Some(name)) = (v["step"].as_str(), v["name"].as_str()) else {
            return Err(bad("vars"));
        };
        let value = if v["redacted"] == true {
            RecoveredVar::Redacted
        } else {
            RecoveredVar::Value(v["value"].as_str().ok_or_else(|| bad("vars"))?.to_owned())
        };
        vars.entry((step.to_owned(), name.to_owned()))
            .or_insert(value);
    }
    Ok(())
}

/// The script a stored static text carries: everything after the separator line.
fn script_of(text: &str) -> Result<&str, String> {
    let sep = format!("{}\n", ordo_exec::preamble::SEPARATOR);
    text.find(&sep)
        .map(|i| &text[i + sep.len()..])
        .ok_or_else(|| "a stored text has no separator".to_owned())
}

/// The id of the stored document's step numbered `n`.
fn step_id_at(doc: &Value, n: u64) -> Option<String> {
    doc["steps"]
        .as_array()?
        .iter()
        .find(|s| s["n"].as_u64() == Some(n))
        .and_then(|s| s["id"].as_str())
        .map(str::to_owned)
}

/// Offers every interrupted run's recovery once (spec 11.6): shown, then approved by short hash
/// and run, or declined (the run ends `rejected`, `declined`). Either way the interrupted run's
/// journal names the recovery run and it is not offered again.
pub(crate) fn offer_all<H: Human>(session: &Session, human: &mut H) {
    let candidates = session.candidates();
    for line in &candidates.errors {
        note!(human, "ordo: {line}");
    }
    for c in &candidates.found {
        let p = match session.prepare_offer(c) {
            Offer::Ready(p) => p,
            Offer::Nothing => continue,
            Offer::Refused(line) => {
                note!(human, "ordo: {line}");
                continue;
            }
        };
        // `recovered-by` is journaled only once the human has answered: by the recovery run
        // after its approval is stored, or on a decline. A client that dies during the offer
        // leaves the run to be offered again.
        if let Err(f) = session.answer_offer(&p, human) {
            note!(human, "ordo: recovery {}: {}", p.prepared.run_id, f.message);
        }
    }
}

/// Shows the offer, then runs it once its hash is typed, or records that it was declined.
pub(crate) fn approve_and_run(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    table: &Admission,
    human: &mut dyn Human,
) -> CmdResult {
    human.phase(Phase::Approval);
    human.view(true);
    crate::pipeline::show(p, project, human);
    human.view(false);
    match ask_run(human, &p.run_id, &p.doc_sha256) {
        Approval::Approved => {
            let _held = crate::interrupts::hold();
            return crate::prun::execute(project, store, p, table, human);
        }
        // D127: nothing is written, so the run is offered again.
        Approval::Left => return Ok(Exit::Ok),
        Approval::Declined | Approval::Interrupt => {}
    }
    let created = crate::prun::created_fields(p);
    crate::approve::refuse_as(
        store,
        &project.config,
        &p.run_id,
        None,
        created,
        RunState::Rejected,
        "declined",
        human.cancel_of(&p.run_id),
    )?;
    mark_recovered(store, p)?;
    say!(human, "declined: {}", p.run_id);
    Ok(Exit::Rejected)
}

/// Journals `recovered-by` in the interrupted run that `p` recovers (D91): from then on it is
/// not offered again. Called after the human's answer, never before.
pub fn mark_recovered(store: &ProjectStore, p: &PPrepared) -> Result<(), Fail> {
    let Some(r) = &p.recovery else {
        return Ok(());
    };
    store
        .append_event(
            &r.run,
            &event(RECOVERED_BY, Instant::now(), json!({ "run": p.run_id })),
        )
        .map_err(crate::driver::internal("journal"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_that_cannot_be_read_are_errors_and_never_no_offers_d127() {
        let dir = std::env::temp_dir().join(format!("ordo-offers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let write = |run: &str, text: &str| {
            let _ = store.create_run(run);
            let path = store.run_dir(run).join("events.jsonl");
            std::fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
        };
        let line = |ev: &str, fields: Value| {
            let mut v = json!({ "t": "2026-01-01T00:00:00Z", "mono_ms": 0, "ev": ev });
            crate::pipeline::merge(&mut v, fields);
            format!("{v}\n")
        };
        let ended = line("ended", json!({ "reason": "operator-client-died" }));
        let started = line("step-started", json!({ "n": 1 }));
        let created_only = line("created", json!({ "kind": "pipeline", "recovers": null }));
        let created = format!("{created_only}{started}");
        write("r-1", &format!("{created}{ended}"));
        let failed = line("ended", json!({ "reason": "internal-error" }));
        write("r-4", &format!("{created}{failed}"));
        write("r-2", "{broken\n{}\n");
        write(
            "r-3",
            &format!("{}{ended}", line("created", json!({ "kind": "block" }))),
        );
        let probe = line("created", json!({ "kind": "probe" }));
        write("r-5", &format!("{probe}{started}{ended}"));
        // One that started nothing has nothing to clean up, unless it is itself a recovery.
        write("r-6", &format!("{created_only}{ended}"));
        write("r-7", &format!("{probe}{ended}"));
        let recovery = json!({ "kind": "pipeline", "recovers": "r-0" });
        write("r-8", &format!("{}{ended}", line("created", recovery)));
        let c = candidates(&store);
        let found: Vec<_> = c.found.iter().map(|c| c.run.as_str()).collect();
        assert_eq!(found, ["r-1", "r-4", "r-5", "r-8"]);
        assert_eq!(c.errors.len(), 1, "{:?}", c.errors);
        assert!(c.errors[0].starts_with("r-2: no recovery offered: journal unreadable"));
        let runs = dir.join("runs");
        std::fs::remove_dir_all(&runs).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(&runs, "x").unwrap_or_else(|e| panic!("{e}"));
        let c = candidates(&store);
        assert!(c.found.is_empty());
        assert!(c.errors[0].starts_with("no recovery offered: runs unreadable"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
