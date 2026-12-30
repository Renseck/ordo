//! The pipeline run driver (spec 11; D28-D31, D38, D46, D48): drives the general engine through
//! a pipeline run the human approved. Pipeline locks for the whole run, step and executor locks
//! per step; the tree re-check with HEAD equality before every run step; each step's text is its
//! approved template with the nonce and earlier steps' `::set` values filled in; approve steps,
//! waivers and finally offers ask the human in this terminal. Only the operator client calls it,
//! after the human approved (hard rule 3).

use crate::admission::{Admission, Claim, Entered, Start};
use crate::driver::{Attempt, Blocked};
use crate::human::{self, Human, Phase, Subject, YesNo, operator, yes_no};
use crate::out::{note, say};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use ordo_engine::{Action, Cause, FinallyPlan, Input, Plan, Planned, Run};
use ordo_exec::template::Fill;
use ordo_gate::refs::{RunRefs, StepValues};
use ordo_model::record::{
    Approval, Definition, DefinitionSource, GateResult, ObligationsRecord, RunRecord, RunState,
    StepOutcome, StepRecord, StepType, TreeRecord, Warning,
};
use ordo_store::ProjectStore;
use ordo_store::cancel::FinallyStep;
use ordo_store::locks::{LockError, own_locks};
use ordo_store::obligations::Opened;
use serde_json::{Value, json};

use crate::artifacts::{StepArtifacts, Tried};
use crate::ctx::{Project, Source};
use crate::driver::{
    Job, Ran, ask_waivers, engine_fail, internal, lock_failed, print_gates, redact_rules, run_job,
    step_timeout, unspawned, wait_for_locks, wait_for_terminal,
};
use crate::exit::{CmdResult, Exit, Fail};
use crate::locks::{Locks, tree_left_behind};
use crate::pipeline::{
    Kind, OUTPUT_CHANGED, Origin, PPrepared, PStep, output_changed, show_step_document,
    step_document, stored_output,
};
use crate::recovery::Sensitive;
use crate::runs::{self, event, exit_for, now};

/// The `created` event's fields of a pipeline run.
pub fn created_fields(p: &PPrepared) -> Value {
    let (sub, sha, by, context) = match &p.origin {
        Origin::Start => (None, None, None, None),
        Origin::Request {
            sub,
            sha256,
            submitted_by,
            context,
        } => (
            Some(sub),
            Some(sha256),
            submitted_by.as_ref(),
            context.as_ref(),
        ),
    };
    let mut fields = json!({
        "submission": sub, "kind": p.kind(), "pipeline": p.pipeline.id, "title": p.title,
        "submission_sha256": sha, "submitted_by": by, "context": context,
        "release_required": p.release_required,
        "recovers": p.recovery.as_ref().map(|r| r.run.clone()),
    });
    if let Some(probe) = &p.probe {
        crate::pipeline::merge(&mut fields, json!({ "probe": probe }));
    }
    if let Some(run) = p.choices_run() {
        crate::pipeline::merge(&mut fields, json!({ "choices_run": run }));
    }
    fields
}

/// The locks a step takes for itself: its own and its executor's, minus what the run holds (D48).
fn step_own_locks(p: &PPrepared, s: &PStep) -> Vec<String> {
    let Some(r) = s.run() else {
        return Vec::new();
    };
    let executor = p
        .executors
        .get(&r.step.executor)
        .map(|e| e.executor.locks.as_slice())
        .unwrap_or_default();
    own_locks(&p.run_locks, &r.locks, executor)
}

fn plan(p: &PPrepared, sharing: bool) -> Plan {
    let main = p.steps[..p.main]
        .iter()
        .map(|s| match s.kind {
            Kind::Approve(_) => Planned::Approve,
            Kind::Run(_) => Planned::Run {
                step_locks: !step_own_locks(p, s).is_empty(),
            },
        })
        .collect();
    let finally = p.steps[p.main..]
        .iter()
        .map(|s| FinallyPlan {
            always: s.finally == Some(ordo_model::pipeline::FinallyWhen::Always),
            step_locks: !step_own_locks(p, s).is_empty(),
        })
        .collect();
    let tty = |s: &PStep| s.run().is_some_and(|r| r.step.tty);
    let steps = p.steps.iter().enumerate();
    let terminal = steps.filter(|(_, s)| sharing && tty(s));
    Plan {
        main,
        finally,
        terminal: terminal.map(|(i, _)| i).collect(),
    }
}

/// What the run's steps left so far, by global index.
struct Done {
    ran: Vec<Option<Ran>>,
    approved: Vec<Option<StepRecord>>,
}

impl Done {
    /// The records of the steps that ran, with the engine's outcomes, in run order.
    fn records(&self, engine: &Run) -> Vec<StepRecord> {
        let mut out = Vec::new();
        for (i, r) in self.ran.iter().enumerate() {
            let record = match (r, self.approved.get(i).and_then(Option::as_ref)) {
                (Some(r), _) => r.record.clone(),
                (None, Some(a)) => a.clone(),
                (None, None) => continue,
            };
            out.push(with_outcome(record, engine, i));
        }
        out
    }

    /// The sha256 of each produced artifact that was hashed, by name (spec 11.8).
    fn produced(&self) -> BTreeMap<String, String> {
        self.ran
            .iter()
            .flatten()
            .flat_map(|r| &r.record.artifacts)
            .filter(|a| a.role == "produced")
            .filter_map(|a| Some((a.name.clone(), a.sha256.clone()?)))
            .collect()
    }

    /// What finished steps expose to references (spec 10.4): passed or waived gates, exported
    /// vars, rc.
    fn values(&self, engine: &Run) -> BTreeMap<String, StepValues> {
        let mut out = BTreeMap::new();
        for (i, r) in self.ran.iter().enumerate() {
            let Some(r) = r else {
                continue;
            };
            let waived_step = engine.outcome(i) == Some(StepOutcome::Waived);
            let mut v = StepValues {
                rc: r.record.rc,
                vars: r.exported.iter().cloned().collect(),
                parsed: r.parsed.clone(),
                ..StepValues::default()
            };
            for g in &r.record.gates {
                let waived = waived_step && g.waiver.is_some();
                if g.result != GateResult::Pass && !waived {
                    continue;
                }
                // The raw value kept in memory; the record holds it redacted (10.4).
                if let Some(a) = r.actuals.get(&g.name) {
                    v.gates.insert(g.name.clone(), a.clone());
                }
                if waived {
                    v.waived.insert(g.name.clone());
                }
            }
            out.insert(r.record.id.clone(), v);
        }
        out
    }
}

fn with_outcome(mut record: StepRecord, engine: &Run, i: usize) -> StepRecord {
    record.outcome = engine.outcome(i);
    record.reason = engine.reason(i).map(str::to_owned);
    if record.outcome == Some(StepOutcome::Waived) {
        for g in &mut record.gates {
            if g.waiver.is_some() {
                g.result = GateResult::Waived;
            }
        }
    }
    record
}

/// A record for a step without a process: an approve step, or a step that never started.
/// The process fields are absent (D72).
fn bare_step(p: &PStep) -> StepRecord {
    let step_type = match &p.kind {
        Kind::Approve(_) => StepType::Approve,
        Kind::Run(_) => StepType::Run,
    };
    StepRecord {
        n: p.n,
        stage: p.stage.clone(),
        id: p.id.clone(),
        step_type,
        executor: None,
        handoff: None,
        handoff_sha256: None,
        handoff_encoding: None,
        io: None,
        text: p.run().map(|r| r.text.clone()).unwrap_or_default(),
        started: None,
        ended: None,
        rc_expected: p.run().map_or(0, |r| r.step.rc),
        rc: None,
        killed: None,
        outcome: None,
        reason: None,
        locks: Vec::new(),
        normaliser: None,
        no_gates: p.run().and_then(|r| r.step.no_gates.clone()),
        gates: Vec::new(),
        parsed: BTreeMap::new(),
        parsers: Vec::new(),
        infos: Vec::new(),
        vars: Vec::new(),
        warnings: Vec::new(),
        redactions: BTreeMap::new(),
        lossy_chars: None,
        artifacts: Vec::new(),
        output: None,
    }
}

fn warning(code: &str, detail: String) -> Warning {
    Warning {
        code: code.into(),
        detail,
    }
}

/// The journal event that says what a run of a refresh did not wait for: the fields of `blocked`.
pub const NOT_WAITED: &str = ordo_store::view::NOT_WAITED;

/// Which locks a wait is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Run,
    Step,
}

struct Driver<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    p: &'a PPrepared,
    engine: Run,
    done: Done,
    approvals: Vec<Approval>,
    by: String,
    run_held: Option<Locks>,
    step_held: Option<Locks>,
    step_locks: Vec<String>,
    want: Want,
    /// The client's runs and locks (D103).
    table: &'a Admission,
    /// Why the last try for locks failed.
    blocked: Option<Blocked>,
    started_at: Option<String>,
    start: Instant,
    /// Per step: whether ordo was about to start its process. Its sensitive artifacts are deleted
    /// from then on, also when it left no record (D194).
    spawned: Vec<bool>,
    /// Per step: whether its `step-ended` event was written or tried (D91).
    journaled: Vec<bool>,
    /// Per step: why its `step-ended` write failed; the step then counts as in flight (D91).
    journal_failed: Vec<Option<String>>,
    /// The blackout window the current step waits for (D49).
    blackout: Option<ordo_config::blackout::Hit>,
    /// The finally step last journaled as the current one (D107).
    finally_at: Option<usize>,
    overridden: crate::blackout::Overridden,
    /// The trees at the last re-check: what a finally offer shows, and an accepted one covers
    /// (D123).
    trees_now: Vec<TreeRecord>,
    /// The obligations this run opened and closed (section 11.7).
    obligations: ObligationsRecord,
}

impl<'a> Driver<'a> {
    /// Journals `step-ended` for every step the engine has given an outcome since the last
    /// call (D91), with its exported vars, redacted, each marked when redaction changed it
    /// (D92). A failed write is kept for the record as a warning, never dropped.
    fn journal_ended_steps(&mut self) -> Result<(), Fail> {
        let mut rules = redact_rules(&self.project.config)?;
        for i in 0..self.p.steps.len() {
            if self.journaled[i] {
                continue;
            }
            let Some(outcome) = self.engine.outcome(i) else {
                continue;
            };
            self.journaled[i] = true;
            if matches!(outcome, StepOutcome::Passed | StepOutcome::Waived) {
                self.obligations_of(i);
            }
            let ran = self.done.ran[i].as_ref();
            let vars: Vec<Value> = ran
                .map(|r| r.exported.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|(name, value)| {
                    let stored = rules.value(value);
                    json!({ "name": name, "value": stored, "redacted": &stored != value })
                })
                .collect();
            let s = &self.p.steps[i];
            let fields = json!({ "n": s.n, "id": s.id, "outcome": outcome.as_str(),
                                 "rc": ran.and_then(|r| r.record.rc),
                                 "reason": self.engine.reason(i), "vars": vars });
            if let Err(e) = self.journal("step-ended", fields) {
                self.journal_failed[i] = Some(e.to_string());
            }
        }
        Ok(())
    }

    /// Journals that the run arrived at a finally step, and tells the client: from here on a
    /// cancel request must name that step (D107).
    fn at_finally(&mut self, human: &mut dyn Human) {
        let at = self.engine.finally_step();
        if at == self.finally_at {
            return;
        }
        self.finally_at = at;
        let step = at.and_then(|i| self.p.steps.get(i)).map(|s| FinallyStep {
            n: s.n,
            id: s.id.clone(),
        });
        if let Some(s) = &step {
            let main = self.engine.main_result().unwrap_or(RunState::Succeeded);
            let fields = json!({ "n": s.n, "id": s.id, "main": runs::state_name(main) });
            let _ = self.journal(ordo_store::view::FINALLY_STEP, fields);
        }
        human.at_finally(&self.p.run_id, step);
    }

    /// Opens and closes the obligations of step `i`, which passed or was waived (section 11.7,
    /// D50): each change is journaled; the edge cases and a failed write are warnings on the
    /// step, which still passes.
    fn obligations_of(&mut self, i: usize) {
        let s = &self.p.steps[i];
        let Some(r) = s.run() else {
            return;
        };
        let mut warnings = Vec::new();
        if let Some(name) = &r.opens {
            match self
                .store
                .open_obligation(name, &self.p.run_id, &s.id, &now())
            {
                Ok(how) => {
                    if how == Opened::Reopened {
                        warnings.push(warning("obligation-reopened", name.clone()));
                    }
                    self.obligations.opened.push(name.clone());
                    self.note_obligation(&mut warnings, "opened", name, s.n);
                }
                Err(e) => warnings.push(warning("obligation-failed", format!("{name}: {e}"))),
            }
        }
        if let Some(name) = &r.closes {
            match self.store.close_obligation(name) {
                Ok(true) => {
                    self.obligations.closed.push(name.clone());
                    self.note_obligation(&mut warnings, "closed", name, s.n);
                }
                Ok(false) => warnings.push(warning("obligation-not-open", name.clone())),
                Err(e) => warnings.push(warning("obligation-failed", format!("{name}: {e}"))),
            }
        }
        if let Some(ran) = self.done.ran[i].as_mut() {
            ran.record.warnings.extend(warnings);
        }
    }

    /// Journals an `obligation` event; a failed write becomes a warning (D91).
    fn note_obligation(&self, warnings: &mut Vec<Warning>, how: &str, name: &str, n: u32) {
        let fields = json!({ "n": n, "name": name, "how": how });
        if let Err(e) = self.journal("obligation", fields) {
            warnings.push(warning(
                "journal-failed",
                format!("obligation {how} {name}: {e}"),
            ));
        }
    }

    fn journal(&self, ev: &str, fields: Value) -> std::io::Result<()> {
        self.store
            .append_event(&self.p.run_id, &event(ev, self.start, fields))
    }

    fn step(&self) -> Result<&'a PStep, Fail> {
        let p: &'a PPrepared = self.p;
        p.steps.get(self.engine.current()).ok_or_else(|| {
            Fail::new(
                Exit::Internal,
                "engine-unexpected: no step at the current index",
            )
        })
    }

    /// One try for the pipeline locks or the current step's: taken and held, or why not.
    fn attempt(&mut self, want: Want) -> Result<Attempt, Fail> {
        let dir = self.store.dir();
        let run = &self.p.run_id;
        let (locks, got) = match want {
            Want::Run => {
                let acquire = |l: &[String]| Locks::acquire(dir, l);
                (
                    self.p.run_locks.clone(),
                    self.table.try_start(run, &acquire),
                )
            }
            Want::Step => {
                let locks = step_own_locks(self.p, self.step()?);
                let got = match Locks::acquire(dir, &locks) {
                    Ok(h) => Ok(Start::Started(h)),
                    Err(LockError::Busy(lock)) => Ok(Start::Busy(lock)),
                    Err(e) => Err(e),
                };
                (locks, got)
            }
        };
        Ok(match got {
            Ok(Start::Started(h)) => {
                self.hold(want, h, locks);
                Ok(None)
            }
            Ok(Start::Busy(lock)) => Ok(Some(Blocked::lock(self.store, self.table, lock))),
            Ok(Start::LockOrder(runs)) => Ok(Some(Blocked::Order(runs))),
            Err(e) => Err(e),
        })
    }

    fn acquire(&mut self, want: Want, human: &mut dyn Human) -> Result<Option<Input>, Fail> {
        self.want = want;
        Ok(Some(match self.attempt(want)? {
            Ok(None) => Input::LocksAcquired,
            Ok(Some(why)) => {
                let input = why.input();
                if !self.engine.waits() {
                    self.not_waited(&why.why(), why.fields(), human);
                }
                self.blocked = Some(why);
                input
            }
            Err(e) => {
                let journal = |ev: &str, fields: Value| self.journal(ev, fields);
                lock_failed(&e, &journal, human)
            }
        }))
    }

    /// A run of a refresh does not wait for this (D151): it is told and journaled, and the run ends.
    fn not_waited(&self, why: &str, fields: Value, human: &mut dyn Human) {
        let _ = self.journal(NOT_WAITED, fields);
        say!(human, "{why}; a run of a refresh does not wait");
    }

    fn hold(&mut self, want: Want, h: Locks, locks: Vec<String>) {
        self.table.took(&self.p.run_id, &locks);
        let _ = self.journal("lock-acquired", json!({ "locks": locks }));
        match want {
            Want::Run => self.run_held = Some(h),
            Want::Step => {
                self.step_held = Some(h);
                self.step_locks = locks;
            }
        }
    }

    fn wait(&mut self, holder: String, human: &mut dyn Human) -> Result<Input, Fail> {
        let why = match self.blocked.take() {
            Some(why) => why,
            None => Blocked::lock(self.store, self.table, holder),
        };
        let (store, run, start) = (self.store, &self.p.run_id, self.start);
        let journal = |ev: &str, fields: Value| store.append_event(run, &event(ev, start, fields));
        let want = self.want;
        // The step exists: the engine asked for its locks. An error here ends the wait like
        // one of the lock files.
        let mut failed = None;
        let mut attempt = || match self.attempt(want) {
            Ok(tried) => tried,
            Err(f) => {
                let name = "step".to_owned();
                let source = std::io::Error::other(f.message.clone());
                failed = Some(f);
                Err(LockError::Io { name, source })
            }
        };
        let input = wait_for_locks(run, why, &journal, &mut attempt, human);
        failed.map_or(Ok(input), Err)
    }

    /// The tree re-check before a run step: against the approval and the definitions commit
    /// (D30, D31), or against what the accepted offer showed (D123).
    fn check_trees(&mut self, since_offer: bool) -> Input {
        if self.started_at.is_none() {
            self.started_at = Some(now());
        }
        let config = &self.project.config;
        let policy = &config.policy.definitions;
        let checked = &self.p.checked;
        let (changed, now) = if since_offer {
            checked.recheck_since(&self.trees_now, config, policy, None)
        } else {
            checked.recheck(config, policy, self.p.commit.as_deref())
        };
        self.trees_now = now;
        let mut fields = json!({ "n": self.step().map(|s| s.n).ok(), "changed": changed });
        if since_offer {
            fields["since"] = json!("offer");
        }
        let _ = self.journal("tree-checked", fields);
        Input::TreesChecked { changed }
    }

    fn start_step(&mut self, human: &mut dyn Human) -> Result<Input, Fail> {
        let index = self.engine.current();
        let s = self.step()?;
        let Kind::Run(r) = &s.kind else {
            return Err(Fail::new(
                Exit::Internal,
                "engine-unexpected: StartStep at an approve step",
            ));
        };
        let values = self.done.values(&self.engine);
        let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
        let recovery = self.p.recovery.as_ref();
        let fill = |step: &str, name: &str| {
            let Some(v) = values.get(step) else {
                // A recovery run's sources are the interrupted run's steps (D47, D92).
                return recovery.map_or(Fill::NotRun, |r| r.fill(step, name));
            };
            v.vars
                .get(name)
                .map_or(Fill::NotSet, |x| Fill::Value(x.clone()))
        };
        // A fill error fails this step before anything is spawned; it never aborts the run (D28).
        let filled = r.template.fill(&nonce, &fill);
        // D82: a parser script's slots get the step's values or comments; it has no nonce.
        let parser_texts = r
            .parsers
            .iter()
            .map(|t| {
                t.as_ref().map(|t| {
                    t.fill("", &fill)
                        .map(|(text, _)| text)
                        .map_err(|e| e.to_string())
                })
            })
            .collect();
        let (text, unassigned, fill_error) = match filled {
            Ok((text, unassigned)) => (text, unassigned, None),
            Err(e) => (r.text.clone(), Vec::new(), Some(e.to_string())),
        };
        let refs = RunRefs {
            inputs: self.p.inputs.clone(),
            steps: values.clone(),
            run_started_at: self.started_at.clone(),
            step_started_at: Some(now()),
        };
        let e = self.p.executors.get(&r.step.executor).ok_or_else(|| {
            Fail::new(
                Exit::Internal,
                format!("executor {} not prepared", r.step.executor),
            )
        })?;
        let mut locks = self.p.run_locks.clone();
        locks.extend(self.step_locks.iter().cloned());
        locks.sort();
        locks.dedup();
        let timeout = step_timeout(r.step.timeout.as_deref())?;
        let (own, used) =
            crate::artifacts::named_for(&r.step.produces, &r.step.consumes, &self.p.produced);
        let shas = self.done.produced();
        let consumes = used
            .into_iter()
            .map(|a| {
                let sha = shas.get(&a.name).cloned();
                (a, sha)
            })
            .collect();
        let artifacts = StepArtifacts::new(&e.executor, &self.p.run_id, own, consumes);
        let job = Job {
            n: s.n,
            stage: s.stage.clone(),
            id: s.id.clone(),
            name: &r.step.executor,
            executor: &e.executor,
            program: e.program.clone(),
            run_id: &self.p.run_id,
            text,
            nonce,
            tty: r.step.tty,
            timeout,
            rc_expected: r.step.rc,
            gates: &r.step.gates,
            parsers: &r.step.parsers,
            parser_texts,
            changed_tasks: ordo_config::pipeline::wants_changed_tasks(&self.p.pipeline, &s.id),
            sets: Some(&r.step.sets),
            no_gates: r.step.no_gates.clone(),
            refs: &refs,
            locks,
            artifacts,
        };
        let config = &self.project.config;
        // Spec 11.8: consumed artifacts are re-hashed before anything is spawned.
        let consumed = job
            .artifacts
            .as_ref()
            .map_or(Ok(Vec::new()), StepArtifacts::verify_consumed);
        let mut ran = if let Some(e) = fill_error {
            unspawned(&job, config, Cause::Preamble, &e, human)?
        } else if let Err(e) = &consumed {
            unspawned(&job, config, Cause::Artifact, e, human)?
        } else if let Err(e) = self.journal("step-started", json!({ "n": s.n, "id": s.id })) {
            // Written before the spawn; without it nothing is spawned (12.1).
            unspawned(&job, config, Cause::Journal, &e.to_string(), human)?
        } else {
            say!(human, "--- step {} {}", s.n, s.id);
            self.spawned[index] = true;
            run_job(&job, config, self.store, human)?
        };
        if let Ok(c) = consumed
            && ran.record.started.is_some()
        {
            ran.record.artifacts.extend(c);
        }
        for (g, spec) in ran.record.gates.iter_mut().zip(&r.step.gates) {
            g.input_waived = refs.input_waived(spec);
        }
        for u in unassigned {
            ran.record.warnings.push(Warning {
                code: "var-unassigned".into(),
                detail: u.line,
            });
        }
        print_gates(&ran.record, human);
        let end = ran.end.clone();
        if let Some(slot) = self.done.ran.get_mut(index) {
            *slot = Some(ran);
        }
        Ok(Input::StepEnded(end))
    }

    fn ask_approval(&mut self, human: &mut dyn Human) -> Result<Input, Fail> {
        let index = self.engine.current();
        let s = self.step()?;
        let Kind::Approve(a) = &s.kind else {
            return Err(Fail::new(
                Exit::Internal,
                "engine-unexpected: AskApproval at a run step",
            ));
        };
        let records = self.done.records(&self.engine);
        let output = stored_output(self.store, &self.p.run_id);
        let doc = step_document(&self.p.run_id, a, &self.p.doc_sha256, &records, &output);
        human.view(true);
        let sha = show_step_document(&doc, human);
        human.view(false);
        let _ = self.journal("waiting", json!({ "next": format!("approve {}", s.id) }));
        // D29: a stored output that changed leaves no hash to type, only decline or cancel.
        let changed = output_changed(&doc);
        let prompt = if changed {
            format!(
                "approve step {}: {OUTPUT_CHANGED}; n to decline, Ctrl-C to cancel: ",
                s.id
            )
        } else {
            format!(
                "approve step {}: type the first 8 hex digits of the step document sha256, or n to decline: ",
                s.id
            )
        };
        let mut record = bare_step(s);
        record.started = Some(now());
        let subject = Subject {
            run: Some(self.p.run_id.clone()),
            sha256: (!changed).then(|| sha.clone()),
        };
        let wrong = "that is not the step document's hash";
        let answer = match human::hash(human, human::Kind::StepHash, &subject, &prompt, wrong) {
            human::Approval::Approved => Input::StepApproved,
            human::Approval::Declined => Input::StepDeclined,
            human::Approval::Interrupt | human::Approval::Left => {
                human.cancelled(&self.p.run_id);
                Input::Cancel
            }
        };
        record.ended = Some(now());
        if answer == Input::StepApproved {
            self.approvals.push(Approval {
                what: format!("step:{}", s.id),
                by: self.by.clone(),
                at: now(),
                sha256: sha.clone(),
                lints: Vec::new(),
                note: None,
            });
            let _ = self.journal("step-approved", json!({ "id": s.id, "sha256": sha }));
        } else {
            let _ = self.journal("step-declined", json!({ "id": s.id }));
        }
        if let Some(slot) = self.done.approved.get_mut(index) {
            *slot = Some(record);
        }
        Ok(answer)
    }

    fn ask_finally(
        &mut self,
        tree_changed: bool,
        again: bool,
        human: &mut dyn Human,
    ) -> Result<Input, Fail> {
        let s = self.step()?;
        let _ = self.journal("waiting", json!({ "next": format!("finally {}", s.id) }));
        if again {
            say!(
                human,
                "TREE CHANGED since you accepted: finally step {} is offered again",
                s.id
            );
        } else if tree_changed {
            say!(
                human,
                "TREE CHANGED since approval: finally step {} is not run automatically",
                s.id
            );
        }
        // An accepted offer covers the trees as they are shown here.
        if tree_changed {
            crate::trees::print_trees(&self.trees_now, human);
        }
        let always = s.finally == Some(ordo_model::pipeline::FinallyWhen::Always);
        if always {
            say!(
                human,
                "ALWAYS: finally step {} is a cleanup that runs after every outcome",
                s.id
            );
        }
        let prompt = format!("run finally step {} ({})? [y/N] ", s.id, s.n);
        // D66: Ctrl-C or end of input skips this and every later finally step.
        match yes_no(
            human,
            human::Kind::Finally,
            &Subject::run(&self.p.run_id),
            &prompt,
        ) {
            YesNo::Yes => {}
            YesNo::No => {
                let _ = self.journal("finally-declined", json!({ "id": s.id }));
                return Ok(Input::FinallyDeclined);
            }
            YesNo::Stop => {
                let _ = self.journal("finally-declined", json!({ "id": s.id, "rest": true }));
                return Ok(Input::Cancel);
            }
        }
        self.approvals.push(Approval {
            what: format!("finally:{}", s.id),
            by: self.by.clone(),
            at: now(),
            sha256: String::new(),
            lints: Vec::new(),
            note: None,
        });
        let _ = self.journal("finally-accepted", json!({ "id": s.id }));
        Ok(Input::FinallyAccepted)
    }

    /// Every resource of the current step: the run's locks, the step's and its executor's
    /// (spec 11.2), with its expected duration.
    fn step_resources(&self) -> Result<(Vec<String>, Option<&'a str>), Fail> {
        let s = self.step()?;
        let mut locks = self.p.run_locks.clone();
        locks.extend(step_own_locks(self.p, s));
        let expected = s.run().and_then(|r| r.step.expected_duration.as_deref());
        Ok((locks, expected))
    }

    /// D49, D88: the blackout check before a run step.
    fn check_blackout(&mut self, human: &mut dyn Human) -> Result<Input, Fail> {
        let (locks, expected) = self.step_resources()?;
        let hit = crate::blackout::check(&self.project.config, &locks, expected);
        let Some(hit) = hit else {
            return Ok(Input::BlackoutClear);
        };
        if self.overridden.covers(self.engine.current(), &hit) {
            return Ok(Input::BlackoutClear);
        }
        let until = hit.until.to_string();
        if !self.engine.waits() {
            self.not_waited(
                &crate::blackout::told(&hit),
                crate::blackout::fields(&hit),
                human,
            );
        }
        self.blackout = Some(hit);
        Ok(Input::BlackoutBlocked { until })
    }

    fn wait_blackout(&mut self, human: &mut dyn Human) -> Result<Input, Fail> {
        let (locks, expected) = self.step_resources()?;
        let id = self.step()?.id.clone();
        let Some(mut hit) = self.blackout.take() else {
            return Ok(Input::BlackoutClear);
        };
        let store = self.store;
        let run_id = self.p.run_id.clone();
        let start = self.start;
        let journal =
            |ev: &str, fields: Value| store.append_event(&run_id, &event(ev, start, fields));
        let w = crate::blackout::Waiting {
            what: format!("override:{id}"),
            locks: &locks,
            expected,
            by: &self.by,
        };
        let given = self.approvals.len();
        let input = crate::blackout::wait(
            &self.project.config,
            &w,
            &mut hit,
            &self.p.run_id,
            &mut self.approvals,
            &journal,
            human,
        );
        if self.approvals.len() > given {
            self.overridden.note(self.engine.current(), hit);
        }
        Ok(input)
    }

    fn await_terminal(&mut self, human: &mut dyn Human) -> Result<Input, Fail> {
        let (store, run, start) = (self.store, &self.p.run_id, self.start);
        let journal = |ev: &str, fields: Value| store.append_event(run, &event(ev, start, fields));
        Ok(wait_for_terminal(run, &self.step()?.id, &journal, human))
    }

    fn waivers(&mut self, gates: &[String], human: &mut dyn Human) -> Result<Vec<Input>, Fail> {
        let index = self.engine.current();
        let id = self.step()?.id.clone();
        let store = self.store;
        let run_id = self.p.run_id.clone();
        let start = self.start;
        let journal =
            |ev: &str, fields: Value| store.append_event(&run_id, &event(ev, start, fields));
        let ran = self.done.ran.get_mut(index).and_then(Option::as_mut);
        Ok(ask_waivers(
            gates,
            &self.p.run_id,
            &id,
            ran,
            &mut self.approvals,
            &self.by,
            &journal,
            human,
        ))
    }

    /// One engine action; `Some` input to feed back, `None` when the action needs none.
    fn act(
        &mut self,
        action: Action,
        actions: &mut VecDeque<Action>,
        ended: &mut Option<(RunState, Option<&'static str>)>,
        human: &mut dyn Human,
    ) -> Result<Option<Input>, Fail> {
        let input = match action {
            Action::AcquireLocks => self.acquire(Want::Run, human)?,
            Action::AcquireStepLocks => self.acquire(Want::Step, human)?,
            Action::WaitForLocks { holder } => Some(self.wait(holder, human)?),
            Action::CheckBlackout => Some(self.check_blackout(human)?),
            Action::WaitForBlackout { .. } => Some(self.wait_blackout(human)?),
            Action::CheckTrees => Some(self.check_trees(false)),
            Action::CheckTreesSinceOffer => Some(self.check_trees(true)),
            Action::AwaitTerminal => Some(self.await_terminal(human)?),
            Action::ReleaseTerminal => {
                human.release_terminal();
                None
            }
            Action::StartStep => Some(self.start_step(human)?),
            Action::KillStep => None,
            Action::AskWaiver { gates } => {
                let mut answers = self.waivers(&gates, human)?;
                let last = answers.pop();
                for answer in answers {
                    actions.extend(self.engine.input(answer).map_err(engine_fail)?);
                }
                last
            }
            Action::AskApproval => Some(self.ask_approval(human)?),
            Action::AskFinally {
                tree_changed,
                again,
            } => Some(self.ask_finally(tree_changed, again, human)?),
            Action::ReleaseStepLocks => {
                release(&mut self.step_held);
                self.table.released(&self.p.run_id, &self.step_locks);
                let _ = self.journal("lock-released", json!({ "locks": self.step_locks }));
                self.step_locks.clear();
                None
            }
            Action::ReleaseLocks => {
                release(&mut self.step_held);
                release(&mut self.run_held);
                self.table.leave(&self.p.run_id);
                let _ = self.journal("lock-released", json!({ "locks": self.p.run_locks }));
                None
            }
            Action::End { state, reason } => {
                *ended = Some((state, reason));
                None
            }
        };
        Ok(input)
    }
}

fn release(held: &mut Option<Locks>) {
    if let Some(held) = held.take() {
        held.release();
    }
}

/// A run that is on disk with its approval and did nothing yet.
pub(crate) struct Approved {
    start: Instant,
    /// The time of its `created` event.
    created_at: String,
    by: String,
    /// When it was approved.
    at: String,
}

/// Runs an approved pipeline: journal, locks, re-checks, steps, approve steps, waivers, finally
/// steps, then the record. Returns the run's exit code as `wait` would.
pub fn execute(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    table: &Admission,
    human: &mut dyn Human,
) -> CmdResult {
    human.phase(Phase::Run);
    // Approved now: this is its place among the runs that wait for their locks (D103).
    let entered = enter(table, p);
    let approved = approve(project, store, p, None)?;
    run_in(project, store, p, table, entered, approved, human)
}

/// Runs one that [`approve`] put on disk: a run of a refresh, whose turn it is.
pub(crate) fn run(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    table: &Admission,
    approved: Approved,
    human: &mut dyn Human,
) -> CmdResult {
    human.phase(Phase::Run);
    let entered = enter(table, p);
    run_in(project, store, p, table, entered, approved, human)
}

/// Ends a run that [`approve`] put on disk and whose turn does not come: `cancelled`, with its record.
pub(crate) fn never_started(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    table: &Admission,
    approved: Approved,
    reason: &'static str,
    human: &mut dyn Human,
) -> CmdResult {
    let d = driver(project, store, p, table, &approved, human);
    let state = RunState::Cancelled;
    finish(&d, state, Some(reason), approved.created_at, human)
}

fn enter<'a>(table: &'a Admission, p: &PPrepared) -> Entered<'a> {
    let steps = p.steps.iter().map(|s| step_own_locks(p, s));
    table.enter(Claim::new(&p.run_id, &p.run_locks, steps))
}

/// Puts a run that the human approved on disk: `created`, the approval document, for a run of a
/// refresh that document too, and `approved`.
pub(crate) fn approve(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    refresh: Option<&str>,
) -> Result<Approved, Fail> {
    let start = Instant::now();
    // D36: a run with choices commands exists from the take.
    let created_at = p.pre.as_ref().map_or_else(now, |r| r.created.t.clone());
    if p.pre.is_none() {
        store.create_run(&p.run_id).map_err(internal("run"))?;
    }
    let journal = |ev: &str, fields: Value| {
        let written = store.append_event(&p.run_id, &event(ev, start, fields));
        written.map_err(internal("journal"))
    };
    if p.pre.is_none() {
        journal("created", created_fields(p))?;
    }
    // D47, D85: the approved document is history for crash recovery; the bytes stored are the
    // bytes whose sha256 the human typed.
    let document = crate::pipeline::document(p, project);
    let doc = document.to_string();
    if ordo_exec::process::sha256_hex(doc.as_bytes()) != p.doc_sha256 {
        return Err(Fail::new(
            Exit::Internal,
            "the approval document changed since it was shown",
        ));
    }
    store
        .write_approval(&p.run_id, doc.as_bytes())
        .map_err(internal("approval.json"))?;
    if let Some(text) = refresh {
        store
            .write_refresh(&p.run_id, text.as_bytes())
            .map_err(internal("refresh.json"))?;
    }
    let by = operator();
    let mut approved = json!({ "sha256": p.doc_sha256, "by": by });
    if let Some(refresh) = &p.refresh {
        let of = json!({ "refresh": refresh, "probe": p.probe });
        crate::pipeline::merge(&mut approved, of);
    }
    // D149: the run of a command had no value yet when it was created.
    if let (Some(_), Some(run)) = (&p.refresh, p.choices_run()) {
        crate::pipeline::merge(&mut approved, json!({ "choices_run": run }));
    }
    // D162: its `created` event is older than its inputs, and so has no title or an unrendered one.
    if p.pre.is_some() {
        crate::pipeline::merge(&mut approved, json!({ "title": document["title"] }));
    }
    journal("approved", approved)?;
    // D91: the interrupted run names its recovery run only now, with the approval stored: a
    // death before this point leaves it to be offered again; after it, this run is itself
    // recoverable from its own approval document.
    crate::rrun::mark_recovered(store, p)?;
    if let Origin::Request { sub, .. } = &p.origin {
        let _ = store.finish_take(sub);
    }
    Ok(Approved {
        start,
        created_at,
        by,
        at: now(),
    })
}

/// The driver of a run that did nothing yet.
fn driver<'a>(
    project: &'a Project,
    store: &'a ProjectStore,
    p: &'a PPrepared,
    table: &'a Admission,
    approved: &Approved,
    human: &dyn Human,
) -> Driver<'a> {
    let plan = plan(p, human.shares_terminal());
    let engine = match (&p.recovery, &p.refresh) {
        (Some(_), _) => Run::recovery(plan),
        (None, Some(_)) => Run::refreshed(plan),
        (None, None) => Run::new(plan),
    };
    let own = Approval {
        what: "run".into(),
        by: approved.by.clone(),
        at: approved.at.clone(),
        sha256: p.doc_sha256.clone(),
        lints: p.lints.clone(),
        note: None,
    };
    let before = p.pre.iter().flat_map(|r| r.approvals.iter().cloned());
    Driver {
        project,
        store,
        p,
        engine,
        done: Done {
            ran: (0..p.steps.len()).map(|_| None).collect(),
            approved: vec![None; p.steps.len()],
        },
        approvals: before.chain(std::iter::once(own)).collect(),
        by: approved.by.clone(),
        run_held: None,
        step_held: None,
        step_locks: Vec::new(),
        want: Want::Run,
        table,
        blocked: None,
        started_at: None,
        start: approved.start,
        spawned: vec![false; p.steps.len()],
        journaled: vec![false; p.steps.len()],
        journal_failed: vec![None; p.steps.len()],
        blackout: None,
        finally_at: None,
        overridden: Default::default(),
        trees_now: Vec::new(),
        obligations: ObligationsRecord::default(),
    }
}

fn run_in(
    project: &Project,
    store: &ProjectStore,
    p: &PPrepared,
    table: &Admission,
    entered: Entered,
    approved: Approved,
    human: &mut dyn Human,
) -> CmdResult {
    let mut d = driver(project, store, p, table, &approved, human);
    let mut actions: VecDeque<Action> =
        d.engine.input(Input::Approved).map_err(engine_fail)?.into();
    let mut ended = None;
    // D84: the run directories are created after approval, before the first step; without
    // them the run fails and no step runs (so no finally step either, D46).
    let dirs = crate::artifacts::create_dirs(p.executors.values().map(|e| &e.executor), &p.run_id);
    if let Err((reason, message)) = dirs {
        note!(human, "ordo: {message}");
        actions.clear();
        ended = Some((RunState::Failed, Some(reason)));
    }
    let driven = drive(&mut d, &mut actions, &mut ended, human);
    if let Err(f) = driven {
        // What still runs may use the files: the next start deletes them (D128).
        if tree_left_behind() {
            return Err(f);
        }
        d.run_held = None;
        d.step_held = None;
        // Hard rule 8: sensitive artifacts are deleted on every exit path; without a record,
        // the attempts go into the journal.
        let (mut steps, mut finally) = step_records(&d);
        for a in delete_sensitive(&d, &mut steps, &mut finally) {
            journal_deletion(&d, &a);
        }
        return Err(f);
    }
    release(&mut d.run_held);
    release(&mut d.step_held);
    entered.leave();
    let (state, reason) = ended.unwrap_or((RunState::Failed, Some("engine")));
    finish(&d, state, reason, approved.created_at, human)
}

/// Feeds the engine until it ends the run.
fn drive(
    d: &mut Driver,
    actions: &mut VecDeque<Action>,
    ended: &mut Option<(RunState, Option<&'static str>)>,
    human: &mut dyn Human,
) -> Result<(), Fail> {
    while let Some(action) = actions.pop_front() {
        d.at_finally(human);
        let input = d.act(action, actions, ended, human)?;
        if let Some(input) = input {
            actions.extend(d.engine.input(input).map_err(engine_fail)?);
            d.journal_ended_steps()?;
        }
    }
    d.journal_ended_steps()
}

/// The sensitive artifacts that the spawned steps declare in the approved plan (D194).
fn sensitive_targets(d: &Driver) -> Vec<Sensitive> {
    let spawned = d.p.steps.iter().zip(&d.spawned).filter(|(_, s)| **s);
    let mut targets = Vec::new();
    for (s, _) in spawned {
        let Some(r) = s.run() else { continue };
        for p in r.step.produces.iter().filter(|p| p.sensitive) {
            targets.push(Sensitive {
                n: s.n,
                name: p.name.clone(),
                executor: r.step.executor.clone(),
                path: p.path.clone(),
            });
        }
    }
    targets
}

/// Deletes the run's sensitive artifacts (spec 11.8) and says so in the step records.
fn delete_sensitive(
    d: &Driver,
    steps: &mut [StepRecord],
    finally: &mut [StepRecord],
) -> Vec<Tried> {
    let executors: BTreeMap<String, ordo_model::project::Executor> =
        d.p.executors
            .iter()
            .map(|(n, e)| (n.clone(), e.executor.clone()))
            .collect();
    let targets = sensitive_targets(d);
    crate::artifacts::delete_sensitive(&targets, steps, finally, &executors, &d.p.run_id)
}

/// Journals a deletion that no record tells of.
fn journal_deletion(d: &Driver, a: &Tried) {
    let _ = d.journal(
        "artifact-deleted",
        json!({ "n": a.n, "name": a.name, "deleted": a.deletion.deleted(),
                "detail": a.deletion.detail() }),
    );
}

fn step_records(d: &Driver) -> (Vec<StepRecord>, Vec<StepRecord>) {
    let mut main = Vec::new();
    let mut finally = Vec::new();
    for (i, s) in d.p.steps.iter().enumerate() {
        let record = match (&d.done.ran[i], &d.done.approved[i]) {
            (Some(r), _) => r.record.clone(),
            (None, Some(a)) => a.clone(),
            (None, None) if d.engine.outcome(i).is_some() => bare_step(s),
            (None, None) => continue,
        };
        let mut record = with_outcome(record, &d.engine, i);
        if let Some(e) = &d.journal_failed[i] {
            record.warnings.push(Warning {
                code: "journal-failed".into(),
                detail: format!("step-ended: {e}"),
            });
        }
        if i < d.p.main {
            main.push(record);
        } else {
            finally.push(record);
        }
    }
    (main, finally)
}

fn finish(
    d: &Driver,
    state: RunState,
    reason: Option<&'static str>,
    created_at: String,
    human: &mut dyn Human,
) -> CmdResult {
    let p = d.p;
    let (mut steps, mut finally) = step_records(d);
    // Spec 11.8: after the finally steps, sensitive artifacts are deleted; the record says how, or
    // the journal for a step without a record.
    let attempts = delete_sensitive(d, &mut steps, &mut finally);
    for a in attempts.iter().filter(|a| !a.recorded) {
        journal_deletion(d, a);
    }
    let worst = steps
        .iter()
        .chain(&finally)
        .filter_map(|s| s.outcome)
        .find(|o| matches!(o, StepOutcome::UnknownOnTarget | StepOutcome::Interrupted))
        .map(StepOutcome::as_str);
    let (git_ref, commit, blobs, source) = match &d.project.source {
        Source::Worktree => (None, None, BTreeMap::new(), DefinitionSource::Worktree),
        Source::Ref {
            name,
            commit,
            blobs,
        } => (
            Some(name.clone()),
            Some(commit.clone()),
            blobs.clone(),
            DefinitionSource::Ref,
        ),
    };
    let source = if p.recovery.is_some() {
        DefinitionSource::Recovery
    } else {
        source
    };
    let (submission_sha256, submitted_by, context) = match &p.origin {
        Origin::Start => (None, None, None),
        Origin::Request {
            sha256,
            submitted_by,
            context,
            ..
        } => (Some(sha256.clone()), submitted_by.clone(), context.clone()),
    };
    let record = RunRecord {
        record_schema: runs::RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: p.run_id.clone(),
        project: d.project.config.id.clone(),
        kind: p.kind(),
        title: p.title.clone(),
        state,
        reason: reason.map(str::to_owned),
        release_required: p.release_required,
        created: created_at,
        started: d.started_at.clone(),
        ended: Some(now()),
        duration_ms: u64::try_from(d.start.elapsed().as_millis()).ok(),
        definition: Definition {
            source,
            git_ref,
            commit,
            blobs,
            submission_sha256,
            submitted_by,
            context,
            recovers: p.recovery.as_ref().map(|r| r.run.clone()),
        },
        trees: p.trees.clone(),
        approvals: d.approvals.clone(),
        inputs: p.inputs.clone(),
        executors: p
            .executors
            .iter()
            .map(|(n, e)| (n.clone(), e.check.record(&e.snapshot_sha256)))
            .collect(),
        steps,
        finally,
        tzdb: Some(crate::blackout::tzdb()),
        choices: p
            .pre
            .as_ref()
            .map(|r| r.records.clone())
            .unwrap_or_default(),
        obligations: d.obligations.clone(),
        cancel: human.cancel_of(&p.run_id).map(|c| c.record),
        refresh: p.refresh.clone(),
        probe: p.probe.clone(),
        choices_run: p.choices_run().cloned(),
        release: None,
    };
    d.store.write_record(&record).map_err(internal("record"))?;
    d.journal(
        "ended",
        json!({ "state": runs::state_name(state), "reason": reason, "outcome": worst }),
    )
    .map_err(internal("journal"))?;
    say!(
        human,
        "{}: {}{}",
        p.run_id,
        runs::state_name(state),
        reason.map(|r| format!(" ({r})")).unwrap_or_default()
    );
    if reason == Some("declined") && !record.steps.is_empty() {
        say!(
            human,
            "declined at an approve step; earlier steps ran, see the record"
        );
    }
    if p.release_required {
        say!(
            human,
            "the agent sees output after `ordo release {}`",
            p.run_id
        );
    }
    Ok(exit_for(state, worst, reason))
}
