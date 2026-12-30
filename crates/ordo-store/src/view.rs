//! What a run looks like from outside (D101; spec 12.4, 13.3, 13.4): the record as an agent may
//! see it, one observation of a run or submission, the release check and the exit code of an
//! outcome. `show`, `log`, `wait`, `status` and the console call this one module, so there is one
//! implementation of what may be shown before release (hard rule 4).

use std::path::Path;

use ordo_model::RunRecord;
use ordo_model::facts::{Observation, ObservedRun, SCHEMA};
use ordo_model::record::RunState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::cancel::FinallyStep;
use crate::exit::{Exit, Fail};
use crate::locks::console_lock_free;
use crate::{Event, ProjectStore, QueueState};

/// The journal event of a cancel request (D107).
pub const CANCEL_REQUESTED: &str = "cancel-requested";
/// The journal event a run writes when it arrives at a finally step, before the step's locks:
/// its `n` and `id`, and `main`, how the main phase ended.
pub const FINALLY_STEP: &str = "finally-step";
/// The journal event of an I/O error on a lock file; the run, or the finally step, fails.
pub const LOCK_FAILED: &str = "lock-failed";
/// The journal event that ends a blackout wait (the window ended, or an override).
pub const BLACKOUT_CLEARED: &str = "blackout-cleared";

/// The journal event that names the recovery run of an interrupted run (D91).
pub const RECOVERED_BY: &str = "recovered-by";

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// What an id names now.
pub enum Target {
    /// A queued (or taken, not yet created) submission.
    Queued {
        /// The submission.
        id: String,
        /// Where it is.
        state: QueueState,
    },
    /// A run.
    Run {
        /// The run.
        id: String,
        /// The submission it was named by.
        sub: Option<String>,
    },
}

/// What `id` names: a run id, or a submission id, which follows its run once it has one.
pub fn target(store: &ProjectStore, id: &str) -> Result<Target, Fail> {
    if crate::files::is_id('r', id) {
        if !store.run_dir(id).is_dir() {
            return Err(Fail::new(Exit::NotFound, format!("no run {id}")));
        }
        return Ok(Target::Run {
            id: id.into(),
            sub: None,
        });
    }
    if !crate::files::is_id('s', id) {
        return Err(Fail::new(
            Exit::Usage,
            format!("{id:?} is neither a run nor a submission id"),
        ));
    }
    let run = store
        .run_for_submission(id)
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    if let Some(run) = run {
        return Ok(Target::Run {
            id: run,
            sub: Some(id.into()),
        });
    }
    match store.queue_state(id) {
        QueueState::Absent => Err(Fail::new(Exit::NotFound, format!("no submission {id}"))),
        state => Ok(Target::Queued {
            id: id.into(),
            state,
        }),
    }
}

/// A run as the journal and record say now.
pub struct Seen {
    /// Its state.
    pub state: RunState,
    /// Why it ended, when it did.
    pub reason: Option<String>,
    /// Its worst step outcome.
    pub outcome: Option<String>,
    /// Whether it ended.
    pub ended: bool,
    /// The record's release verifies (the journal alone never counts).
    pub released: bool,
    /// The record carries a release whose hash no longer matches: read as unreleased.
    pub release_mismatch: bool,
    /// Whether the agent needs a release to see its output.
    pub release_required: bool,
    /// Its record, once written.
    pub record: Option<RunRecord>,
    /// Its title.
    pub title: String,
    /// The submission it was taken from.
    pub submission: Option<String>,
    /// Raw files whose sha256 no longer matches the record (D54), as `step <n> <stream>`.
    pub raw_mismatch: Vec<String>,
    /// What the run waits for from the human (`approve <step>`, `waiver <step>`, `finally
    /// <step>`), from the last journal event when it is `waiting`.
    pub next: Option<String>,
    /// While blocked by a blackout window: when it ends (D88).
    pub blackout_until: Option<String>,
    /// While blocked: by what, as the journal says it.
    pub blocked: Option<String>,
    /// What a run of a refresh did not wait for (D151), once it ended.
    pub not_waited: Option<String>,
}

/// The journal event that says what a run of a refresh did not wait for: the fields of `blocked`.
pub const NOT_WAITED: &str = "not-waited";

/// Why a `blocked` event says a run waits, or [`NOT_WAITED`] that it did not.
fn blocked_by(e: &Event) -> String {
    let text = |k: &str| e.str_field(k).unwrap_or("unknown");
    match e.str_field("reason") {
        Some("blackout") => format!(
            "blackout on {} (window {}) until {}",
            text("lock"),
            text("resource"),
            text("until")
        ),
        Some("lock-order") => {
            let runs = e.fields.get("runs").and_then(Value::as_array);
            let runs = runs.into_iter().flatten().filter_map(Value::as_str);
            format!("lock-order: {}", runs.collect::<Vec<_>>().join(", "))
        }
        _ => format!("lock {} (holder: {})", text("lock"), text("holder")),
    }
}

fn str_of(e: &Event, k: &str) -> Option<String> {
    e.str_field(k).map(str::to_owned)
}

/// The title in the document that was approved, where the journal has it beside the approval: for a
/// run that is older than its inputs, because a choices command ran in it (D162).
pub fn approved_title(events: &[Event]) -> Option<String> {
    let approved = events.iter().find(|e| e.ev == "approved")?;
    str_of(approved, "title")
}

/// Reads run `run`: its journal and, when written, its record.
pub fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
    let events = store
        .events(run)
        .map_err(|e| Fail::new(Exit::Internal, format!("{run}: {e}")))?;
    let record = store
        .read_record(run)
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let created = events.first();
    let title = approved_title(&events)
        // A run from before D162: once it ended, its record has the title that was approved.
        .or_else(|| record.as_ref().map(|r| r.title.clone()))
        .or_else(|| created.and_then(|e| str_of(e, "title")))
        .unwrap_or_default();
    let submission = created.and_then(|e| str_of(e, "submission"));
    let release_required = created
        .and_then(|e| e.fields.get("release_required"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let check = record.as_ref().map_or(ReleaseCheck::Absent, check_release);
    let released = check == ReleaseCheck::Verified;
    let release_mismatch = check == ReleaseCheck::Mismatch;
    if let Some(end) = ended(&events) {
        let state = end
            .str_field("state")
            .and_then(|s| serde_json::from_value(Value::String(s.into())).ok())
            .unwrap_or(RunState::Failed);
        let not_waited = events.iter().rev().find(|e| e.ev == NOT_WAITED);
        return Ok(Seen {
            state,
            reason: str_of(end, "reason"),
            outcome: str_of(end, "outcome"),
            ended: true,
            released,
            release_mismatch,
            release_required,
            record,
            title,
            submission,
            raw_mismatch: Vec::new(),
            next: None,
            blackout_until: None,
            blocked: None,
            not_waited: not_waited.map(blocked_by),
        });
    }
    let last_block = events.iter().rposition(|e| e.ev == "blocked");
    let last_acquired = events
        .iter()
        .rposition(|e| ["lock-acquired", BLACKOUT_CLEARED, LOCK_FAILED].contains(&e.ev.as_str()));
    // A cancel request that was not applied leaves the open question open (D107).
    let not_applied = |e: &&Event| {
        e.ev == CANCEL_REQUESTED && e.fields.get("applied") == Some(&Value::Bool(false))
    };
    let next = events
        .iter()
        .rev()
        .find(|e| !not_applied(e))
        .filter(|e| e.ev == "waiting")
        .and_then(|e| str_of(e, "next"));
    let state = match (last_block, last_acquired) {
        _ if next.is_some() => RunState::WaitingHuman,
        (Some(b), a) if a.is_none_or(|a| a < b) => RunState::Blocked,
        _ if waits_for_its_turn(&events) => RunState::Waiting,
        _ if events.iter().any(|e| e.ev == "approved") => RunState::Running,
        _ => RunState::AwaitingStart,
    };
    let blackout_until = last_block
        .filter(|_| state == RunState::Blocked)
        .and_then(|b| str_of(&events[b], "until"));
    let blocked = last_block.filter(|_| state == RunState::Blocked);
    let blocked = blocked.map(|b| blocked_by(&events[b]));
    Ok(Seen {
        state,
        reason: None,
        outcome: None,
        ended: false,
        released,
        release_mismatch,
        release_required,
        record,
        title,
        submission,
        raw_mismatch: Vec::new(),
        next,
        blackout_until,
        blocked,
        not_waited: None,
    })
}

/// Whether a journal is that of a run of a refresh that was approved and started nothing since
/// (D161). A choices command ran before the approval, so it is no start of the run.
fn waits_for_its_turn(events: &[Event]) -> bool {
    let Some(at) = events.iter().position(|e| e.ev == "approved") else {
        return false;
    };
    let of_refresh = events[at].fields.get("refresh");
    let started = |e: &Event| ["step-started", FINALLY_STEP].contains(&e.ev.as_str());
    of_refresh.is_some_and(|r| !r.is_null()) && !events[at..].iter().any(started)
}

/// The finally step a journal says the run is at.
pub fn finally_step(events: &[Event]) -> Option<FinallyStep> {
    let n_of = |e: &Event| e.fields.get("n").and_then(Value::as_u64);
    let i = events.iter().rposition(|e| e.ev == FINALLY_STEP)?;
    let at = &events[i];
    let over = events[i..]
        .iter()
        .any(|e| e.ev == "step-ended" && n_of(e) == n_of(at));
    if over {
        return None;
    }
    Some(FinallyStep {
        n: n_of(at).and_then(|n| u32::try_from(n).ok())?,
        id: str_of(at, "id")?,
    })
}

/// Whether a journal says the run, or a step of it, was already cancelled.
pub fn cancelled_before(events: &[Event]) -> bool {
    let is = |e: &Event, k: &str| e.str_field(k) == Some("cancelled");
    events.iter().any(|e| match e.ev.as_str() {
        FINALLY_STEP => is(e, "main"),
        "step-ended" => is(e, "reason"),
        CANCEL_REQUESTED => e.fields.get("applied") == Some(&Value::Bool(true)),
        _ => false,
    })
}

/// D29: the note for a run declined at an approve step.
pub fn declined_note(record: Option<&RunRecord>) -> Option<String> {
    let step = record?.steps.iter().find(|s| {
        s.step_type == ordo_model::record::StepType::Approve
            && s.reason.as_deref() == Some("declined")
    })?;
    Some(format!(
        "declined at approve step {}; earlier steps may have run, see the record",
        step.id
    ))
}

impl Seen {
    /// Whether output, values and infos are withheld from the agent.
    pub fn withheld(&self) -> bool {
        (self.release_required || self.release_mismatch) && !self.released
    }

    /// The mismatch warnings, one line each.
    pub fn warnings(&self, run: &str) -> Vec<String> {
        if self.release_mismatch && self.raw_mismatch.is_empty() {
            return vec![format!("release hash mismatch for {run}")];
        }
        self.raw_mismatch
            .iter()
            .map(|m| format!("output hash mismatch for {run} {m}"))
            .collect()
    }

    /// D54: once the release verifies, re-hashes the raw files; a mismatch reads as withheld,
    /// like a release hash mismatch.
    pub fn rehash(&mut self, store: &ProjectStore, run: &str) {
        if !self.released {
            return;
        }
        let Some(record) = &self.record else {
            return;
        };
        self.mismatched(raw_mismatches(record, &store.run_dir(run)));
    }

    /// The same with what an earlier [`Seen::rehash`] of this record found.
    pub fn mismatched(&mut self, wrong: Vec<String>) {
        self.raw_mismatch = wrong;
        if !self.raw_mismatch.is_empty() {
            self.released = false;
            self.release_mismatch = true;
        }
    }
}

/// The gates that failed, in every step.
pub fn failed_gates(record: Option<&RunRecord>) -> Vec<String> {
    record
        .into_iter()
        .flat_map(|r| r.steps.iter().chain(&r.finally))
        .flat_map(|s| s.gates.iter())
        .filter(|g| g.result == ordo_model::record::GateResult::Fail)
        .map(|g| g.name.clone())
        .collect()
}

/// The record as the agent may see it: before release, without output summaries, actual
/// values, parsed values, vars and infos, in main and finally steps. Of every run but a block a
/// step's text and its gates' resolved operands are withheld too: the text carries earlier steps'
/// `::set` values (D28) and a resolved operand can carry an earlier gate's actual value (D39).
pub fn visible(record: &RunRecord, withheld: bool, mismatch: bool) -> Value {
    let mut v = serde_json::to_value(record).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.insert("released".into(), Value::Bool(!withheld));
        if mismatch {
            o.insert("release_mismatch".into(), Value::Bool(true));
        }
    }
    if !withheld {
        return v;
    }
    let texts = record.kind != ordo_model::record::RunKind::Block;
    // D93: a choices command's output is withheld; its values stay.
    // Indexing would add the field that a record without any leaves out.
    let choices = v.get_mut("choices").and_then(Value::as_array_mut);
    for c in choices.into_iter().flatten() {
        if let Some(o) = c.as_object_mut() {
            o.remove("output");
            o.remove("stderr");
        }
    }
    // D93: the executor check's output is withheld; its status stays.
    for e in v["executors"].as_object_mut().into_iter().flatten() {
        if let Some(o) = e.1.as_object_mut() {
            o.remove("check_output");
        }
    }
    for list in ["steps", "finally"] {
        for step in v[list].as_array_mut().into_iter().flatten() {
            withhold_step(step, texts);
        }
    }
    v
}

/// `texts`: its text and resolved operands too.
fn withhold_step(step: &mut Value, texts: bool) {
    let Some(s) = step.as_object_mut() else {
        return;
    };
    for k in [
        "parsed",
        "infos",
        "vars",
        "output",
        "redactions",
        "lossy_chars",
    ] {
        s.remove(k);
    }
    if texts {
        s.remove("text");
    }
    // A parser's error describes the output it read (D93): withheld with it.
    for parser in s
        .get_mut("parsers")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(p) = parser.as_object_mut() {
            p.remove("error");
            // A parser script's final text carries the step's var values, like its step text.
            if texts {
                p.remove("text");
            }
        }
    }
    for gate in s
        .get_mut("gates")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(g) = gate.as_object_mut() else {
            continue;
        };
        g.remove("actual");
        g.remove("line");
        if texts {
            g.remove("resolved");
        }
    }
}

/// The JSON of `ordo show <run> --json`, and of the console's Agent view: the same bytes.
pub fn show_json(run: &str, seen: &Seen) -> Value {
    match &seen.record {
        Some(r) => visible(r, seen.withheld(), seen.release_mismatch),
        None => json!({ "record_schema": 1, "run": run, "state": state_name(seen.state),
                        "title": seen.title, "released": false }),
    }
}

/// The newest run whose journal took `lock` and never released it (O13): history that names a
/// likely holder, never proof that it still holds the lock.
pub fn last_taker(store: &ProjectStore, lock: &str) -> Option<String> {
    let names = |e: &Event| {
        let list = e.fields.get("locks").and_then(Value::as_array);
        list.is_some_and(|l| l.iter().any(|x| x == lock))
    };
    let took = |run: &String| {
        let events = store.events(run).unwrap_or_default();
        let last = events
            .iter()
            .rfind(|e| matches!(e.ev.as_str(), "lock-acquired" | "lock-released") && names(e));
        last.is_some_and(|e| e.ev == "lock-acquired")
    };
    store
        .runs()
        .unwrap_or_default()
        .into_iter()
        .rev()
        .find(took)
}

/// One `wait`/`status` observation.
pub struct Observed {
    /// What `wait --json` and `status <id> --json` print.
    pub facts: Observation,
    /// The exit code, once there is nothing left to wait for.
    pub exit: Option<Exit>,
    /// A note `wait` prints once on stderr.
    pub note_once: Option<&'static str>,
}

/// Observes run or submission `id` once. `observable`: whether lock state can be read here
/// (D15); without it the operator client's status is unknown.
pub fn observe(
    store: &ProjectStore,
    observable: bool,
    id: &str,
    until_released: bool,
) -> Result<Observed, Fail> {
    // A lock that cannot be probed is taken as held, and the error is carried.
    let probe = observable.then(|| console_lock_free(store.dir()));
    let lock_error = match &probe {
        Some(Err(e)) => Some(e.to_string()),
        _ => None,
    };
    let console_free = probe.map(|p| p.unwrap_or(false));
    match target(store, id)? {
        Target::Queued { id, state: q } => {
            let (state, exit) = match q {
                QueueState::Withdrawn => (RunState::Withdrawn, Some(Exit::Rejected)),
                QueueState::Taken => (RunState::AwaitingStart, None),
                _ => (RunState::Queued, None),
            };
            let note = match console_free {
                None => Some("operator client status unknown"),
                Some(true) if exit.is_none() => Some("no operator client running; waiting"),
                _ => None,
            };
            let facts = Observation {
                schema: SCHEMA,
                id,
                run: None,
                state,
                outcome: None,
                failed_gates: Vec::new(),
                released: false,
                next: if exit.is_some() { "none" } else { "start" }.into(),
                note: note.map(str::to_owned),
                of_run: None,
                lock_error,
            };
            Ok(Observed {
                facts,
                exit,
                note_once: note.filter(|_| console_free == Some(true)),
            })
        }
        Target::Run { id: run, sub } => {
            let s = seen(store, &run)?;
            let failed = failed_gates(s.record.as_ref());
            let next = match s.state {
                RunState::WaitingHuman => s.next.clone().unwrap_or_else(|| "waiver block".into()),
                _ if s.ended && s.withheld() => "release".into(),
                _ => "none".into(),
            };
            // D88: a run blocked by a blackout says until when.
            let declined = declined_note(s.record.as_ref()).or_else(|| {
                s.blackout_until
                    .as_ref()
                    .map(|u| format!("blocked by blackout until {u}"))
            });
            let mut note: Option<&str> = declined.as_deref();
            let mut exit = None;
            // --until released: once released, the run's own outcome code, as without it.
            if s.ended && (!until_released || s.released || !s.release_required) {
                exit = Some(exit_for(s.state, s.outcome.as_deref(), s.reason.as_deref()));
            } else if !s.ended {
                match console_free {
                    None => note = Some("operator client status unknown"),
                    Some(true) => {
                        note = Some(
                            "operator client not running; outcome recorded at next console start",
                        );
                        exit = Some(Exit::Interrupted);
                    }
                    Some(false) => {}
                }
            }
            // D91: an interrupted run names the recovery run offered for its finally steps.
            let recovered_by = store.events(&run).ok().and_then(|e| recovered_by(&e));
            let facts = Observation {
                schema: SCHEMA,
                id: sub.unwrap_or_else(|| run.clone()),
                run: Some(run),
                state: s.state,
                failed_gates: failed,
                released: s.released,
                next,
                note: note.map(str::to_owned),
                of_run: Some(ObservedRun {
                    reason: s.reason,
                    release_mismatch: s.release_mismatch,
                    recovered_by,
                }),
                outcome: s.outcome,
                lock_error,
            };
            Ok(Observed {
                facts,
                exit,
                note_once: None,
            })
        }
    }
}

/// The hash a release covers: sha256 over the record serialised as `release` writes it
/// (`serde_json::to_vec_pretty`) with `release` set to null (spec 12.3).
pub fn release_hash(record: &RunRecord) -> Result<String, serde_json::Error> {
    let mut bare = record.clone();
    bare.release = None;
    let bytes = serde_json::to_vec_pretty(&bare)?;
    Ok(sha256_hex(&bytes))
}

/// D54: re-hashes every raw file the record has a sha256 for (`out.raw`, `err.raw` of main and
/// finally steps) and names each that no longer matches, as `step <n> <stream>`.
pub fn raw_mismatches(record: &RunRecord, run_dir: &Path) -> Vec<String> {
    let mut bad = Vec::new();
    for s in record.steps.iter().chain(&record.finally) {
        let dir = run_dir.join("steps").join(s.n.to_string());
        // D45, D54: a parser script's stored stderr is re-hashed like the step's streams.
        for (i, p) in s.parsers.iter().enumerate() {
            let Some(summary) = &p.stderr else { continue };
            let k = i + 1;
            let bytes = std::fs::read(dir.join(format!("parser-{k}.err.raw"))).unwrap_or_default();
            if sha256_hex(&bytes) != summary.sha256 {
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
            if sha256_hex(&bytes) != summary.sha256 {
                bad.push(format!("step {} {stream}", s.n));
            }
        }
    }
    // D36, D54: a choices command's stored stderr too.
    for c in &record.choices {
        let Some(summary) = &c.stderr else { continue };
        let path = run_dir.join("choices").join(&c.input).join("err.raw");
        let bytes = std::fs::read(path).unwrap_or_default();
        if sha256_hex(&bytes) != summary.sha256 {
            bad.push(format!("choices {} stderr", c.input));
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

/// The recovery run that names `run` in its journal, for `status` (D91 `recovered_by`).
pub fn recovered_by(events: &[Event]) -> Option<String> {
    events
        .iter()
        .rev()
        .find(|e| e.ev == RECOVERED_BY)
        .and_then(|e| e.str_field("run"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A record as ordo wrote it before probes had runs, with its release.
    const BEFORE_P3: &str = r#"{"record_schema": 1, "ordo_version": "0.1.0", "run": "r-20260101T000000Z-0001", "project": "example", "kind": "pipeline", "title": "t", "state": "succeeded", "reason": null, "release_required": true, "created": "2026-01-01T00:00:00.000Z", "started": "2026-01-01T00:00:01.000Z", "ended": "2026-01-01T00:00:02.000Z", "duration_ms": 2000, "definition": {"source": "worktree", "ref": null, "commit": null, "blobs": {}, "submission_sha256": null, "submitted_by": null, "context": null}, "trees": [], "approvals": [], "inputs": {}, "executors": {}, "steps": [], "finally": [], "obligations": {"opened": [], "closed": []}, "release": {"by": "t", "at": "2026-01-01T00:00:03.000Z", "sha256": "169ff90a57d964f8e552706285afdd6d8d387cea67314643395eb428696569e2"}}"#;

    /// A record whose artifact has a sha256 is written and hashed as before D194; the hash is that of
    /// `0.1.0-rc.3`.
    #[test]
    fn the_release_hash_of_a_record_with_a_hashed_artifact_is_that_of_before_d194() {
        let mut value: Value = serde_json::from_str(BEFORE_P3).unwrap_or_else(|e| panic!("{e}"));
        value["steps"] = serde_json::json!([{
            "n": 1, "stage": null, "id": "s", "type": "run", "text": "", "started": null,
            "ended": null, "rc_expected": 0, "rc": 0, "outcome": "passed", "reason": null,
            "locks": [], "no_gates": null, "gates": [], "parsed": {}, "infos": [], "vars": [],
            "warnings": [], "redactions": {}, "artifacts": [{ "name": "plan", "sha256": "ab",
            "role": "produced", "deleted": true, "sensitive": true }]
        }]);
        let record: RunRecord = serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            release_hash(&record).unwrap_or_default(),
            "0beb53ab04f093d9836a6c68d17976e003a6effd11c901f1e668189b781123e5"
        );
    }

    #[test]
    fn the_release_of_a_record_from_before_probes_still_verifies() {
        let record: RunRecord = serde_json::from_str(BEFORE_P3).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(check_release(&record), ReleaseCheck::Verified);
        let again = serde_json::to_string(&record).unwrap_or_default();
        for name in ["refresh", "probe", "choices_run"] {
            assert!(!again.contains(name), "{name}: {again}");
        }
    }

    #[test]
    fn a_run_of_a_refresh_waits_until_something_of_it_starts_d161() {
        let dir = std::env::temp_dir().join(format!("ordo-waits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let created = ("created", json!({ "title": "t" }));
        let own = ("approved", json!({ "sha256": "a0" }));
        let refresh = json!({ "id": "f-1", "sha256": "f0" });
        let with_others = ("approved", json!({ "sha256": "a0", "refresh": refresh }));
        let bare = |ev| (ev, json!({}));
        let blocked = (
            "blocked",
            json!({ "reason": "lock", "lock": "l", "holder": "r-0" }),
        );
        let ended = ("ended", json!({ "state": "cancelled" }));
        let cases = [
            (vec![], RunState::AwaitingStart),
            (vec![with_others.clone()], RunState::Waiting),
            // What its command did came before the approval.
            (
                vec![
                    bare("tree-checked"),
                    bare("choices-ran"),
                    with_others.clone(),
                ],
                RunState::Waiting,
            ),
            // Its turn came, and nothing started yet.
            (
                vec![
                    with_others.clone(),
                    bare("lock-acquired"),
                    bare("tree-checked"),
                ],
                RunState::Waiting,
            ),
            (
                vec![with_others.clone(), bare("step-started")],
                RunState::Running,
            ),
            // A clean-up, though no step of it is known to have started.
            (
                vec![with_others.clone(), bare(FINALLY_STEP)],
                RunState::Running,
            ),
            (
                vec![with_others.clone(), bare(FINALLY_STEP), blocked],
                RunState::Blocked,
            ),
            (vec![with_others, ended], RunState::Cancelled),
            // An ordinary run between its approval and its first step.
            (vec![own.clone()], RunState::Running),
            (
                vec![own, bare("lock-acquired"), bare("tree-checked")],
                RunState::Running,
            ),
        ];
        for (n, (more, want)) in cases.into_iter().enumerate() {
            let run = format!("r-{n}");
            let _ = store.create_run(&run);
            for (ev, fields) in std::iter::once(created.clone()).chain(more) {
                let event = Event {
                    t: String::new(),
                    mono_ms: 0,
                    ev: ev.into(),
                    fields: fields.as_object().cloned().unwrap_or_default(),
                };
                store
                    .append_event(&run, &event)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
            let seen = seen(&store, &run).unwrap_or_else(|f| panic!("{}", f.message));
            assert_eq!(seen.state, want, "case {n}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_from_before_d162_has_the_title_of_its_record_once_it_ended() {
        let dir = std::env::temp_dir().join(format!("ordo-title-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let mut record: RunRecord =
            serde_json::from_str(BEFORE_P3).unwrap_or_else(|e| panic!("{e}"));
        let run = record.run.clone();
        let _ = store.create_run(&run);
        let log = |ev: &str, fields: Value| {
            let event = Event {
                t: String::new(),
                mono_ms: 0,
                ev: ev.into(),
                fields: fields.as_object().cloned().unwrap_or_default(),
            };
            store
                .append_event(&run, &event)
                .unwrap_or_else(|e| panic!("{e}"));
        };
        let title = || seen(&store, &run).map(|s| s.title).unwrap_or_default();
        log("created", json!({ "title": "unit {{ inputs.name }}" }));
        log("approved", json!({ "sha256": "a0" }));
        assert_eq!(title(), "unit {{ inputs.name }}");
        log("ended", json!({ "state": "succeeded" }));
        record.title = "unit one".into();
        store
            .write_record(&record)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(title(), "unit one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_record_can_say_that_its_run_waits_d161() {
        let text = BEFORE_P3.replace("\"succeeded\"", "\"waiting\"");
        assert_ne!(text, BEFORE_P3);
        assert!(serde_json::from_str::<RunRecord>(&text).is_err());
    }

    #[test]
    fn the_last_taker_is_the_newest_run_that_never_released_the_lock_o13() {
        let dir = std::env::temp_dir().join(format!("ordo-taker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let log = |run: &str, ev: &str, locks: &[&str]| {
            let fields = json!({ "locks": locks });
            let event = Event {
                t: String::new(),
                mono_ms: 0,
                ev: ev.into(),
                fields: fields.as_object().cloned().unwrap_or_default(),
            };
            let _ = store.create_run(run);
            store
                .append_event(run, &event)
                .unwrap_or_else(|e| panic!("{e}"));
        };
        log("r-1", "lock-acquired", &["a", "b"]);
        log("r-2", "lock-acquired", &["a"]);
        log("r-2", "lock-released", &["a"]);
        assert_eq!(last_taker(&store, "a").as_deref(), Some("r-1"));
        log("r-3", "lock-acquired", &["a"]);
        assert_eq!(last_taker(&store, "a").as_deref(), Some("r-3"));
        assert_eq!(last_taker(&store, "b").as_deref(), Some("r-1"));
        assert_eq!(last_taker(&store, "c"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
