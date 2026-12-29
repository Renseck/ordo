//! What one run shows while a human watches it (spec 17.3): what the agent sees of it, its
//! steps, and the stored output of one of them.

use std::sync::Arc;

use ordo_exec::visible;
use ordo_model::facts::Observation;
use ordo_model::record::{RunRecord, StepOutcome, StepRecord};
use ordo_store::view::{FINALLY_STEP, observe, seen, show_json};
use ordo_store::{Event, ProjectStore};
use serde_json::Value;

pub use ordo_store::view::visible as visible_record;

use crate::exit::Exit;
use crate::facts::{Stream, output, text};

/// What to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    /// A run, or an entry of the queue.
    pub id: String,
    /// The step whose output is read; `None`: the last one that started.
    pub step: Option<u32>,
    /// The stream.
    pub stream: Stream,
    /// The stored bytes, not the normalised text.
    pub raw: bool,
    /// Only this many lines, the last ones.
    pub tail: Option<usize>,
}

/// What the agent sees of it now: `wait --json` and `status <id> --json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSees {
    /// The JSON's fields.
    pub facts: Observation,
    /// What `wait` exits with now; `None`: it keeps waiting.
    pub exit: Option<Exit>,
    /// The same for `wait --until released`.
    pub exit_released: Option<Exit>,
}

/// A step, as far as it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepLine {
    /// Its number.
    pub n: u32,
    /// Its id.
    pub id: String,
    /// Its outcome; `None` while it runs.
    pub outcome: Option<StepOutcome>,
    /// Its rc.
    pub rc: Option<i32>,
    /// Why it failed.
    pub reason: Option<String>,
    /// Whether it is a finally step.
    pub finally: bool,
}

/// One reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    /// What was asked for.
    pub watch: Watch,
    /// What the agent sees, or why it cannot be read.
    pub agent: Result<AgentSees, String>,
    /// The steps that started, in order.
    pub steps: Vec<StepLine>,
    /// The step that `output` is of.
    pub step: Option<u32>,
    /// Its output, safe for a terminal.
    pub output: Arc<String>,
    /// How many lines before it were left out.
    pub omitted: usize,
    /// What could not be read of it.
    pub errors: Vec<String>,
    /// What the reader must know of the output, in a line each.
    pub notes: Vec<String>,
    /// The mismatch warnings that `show` and `log` print.
    pub warnings: Vec<String>,
    /// The lengths of the stored files when the output was read.
    files: [Option<u64>; 3],
    /// The run ended, and its record's time and length were these.
    ended: Option<(std::time::SystemTime, u64)>,
}

/// Reads what `watch` asks for. What cannot have changed since `before` is not read again.
pub fn watched(store: &ProjectStore, watch: &Watch, before: Option<&Arc<Watched>>) -> Arc<Watched> {
    let before = before.filter(|b| b.watch == *watch);
    let agent = agent_sees(store, &watch.id);
    let run = agent.as_ref().ok().and_then(|a| a.facts.run.clone());
    let mut out = Watched {
        watch: watch.clone(),
        agent,
        steps: Vec::new(),
        step: None,
        output: Arc::default(),
        omitted: 0,
        errors: Vec::new(),
        notes: Vec::new(),
        warnings: Vec::new(),
        files: [None; 3],
        ended: None,
    };
    let Some(run) = run else {
        return Arc::new(out);
    };
    // Before the record is read: one that is written after this has another stamp the next time.
    out.ended = crate::facts::stamp(store, &run);
    let record = store.read_record(&run).ok().flatten();
    match store.events(&run) {
        Ok(events) => out.steps = steps(record.as_ref(), &events),
        Err(e) => out.errors.push(format!("events.jsonl: {e}")),
    }
    out.step = watch.step.or(out.steps.last().map(|s| s.n));
    // The raw files are hashed again when the record is another one, not at every reading.
    let known = before.filter(|b| b.ended == out.ended);
    out.warnings = match known {
        Some(b) => b.warnings.clone(),
        None => warnings(store, &run),
    };
    let Some(step) = out.step else {
        return Arc::new(out);
    };
    out.files = lengths(store, &run, step);
    if let Some(b) = known.filter(|b| b.step == out.step && b.files == out.files) {
        out.output = Arc::clone(&b.output);
        out.omitted = b.omitted;
        out.notes = b.notes.clone();
        out.errors.extend(b.errors.iter().cloned());
        return Arc::new(out);
    }
    let read = output(store, &run, step, watch.stream);
    let text = match watch.raw {
        true => visible::bytes(&read.bytes),
        false => {
            let text = text(store, &run, record.as_ref(), step, watch.stream, &read);
            out.notes = text.notes;
            text.lines.join("\n")
        }
    };
    out.errors.extend(read.errors);
    let lines = text.lines().count();
    out.omitted = watch.tail.map_or(0, |n| lines.saturating_sub(n));
    let kept: Vec<&str> = text.lines().skip(out.omitted).collect();
    out.output = Arc::new(kept.join("\n"));
    Arc::new(out)
}

fn agent_sees(store: &ProjectStore, id: &str) -> Result<AgentSees, String> {
    let at = |released| observe(store, true, id, released).map_err(|f| f.message);
    let (now, released) = (at(false)?, at(true)?);
    Ok(AgentSees {
        facts: now.facts,
        exit: now.exit,
        exit_released: released.exit,
    })
}

fn warnings(store: &ProjectStore, run: &str) -> Vec<String> {
    let Ok(mut s) = seen(store, run) else {
        return Vec::new();
    };
    s.rehash(store, run);
    s.warnings(run)
}

fn lengths(store: &ProjectStore, run: &str, step: u32) -> [Option<u64>; 3] {
    let dir = store.run_dir(run).join("steps").join(step.to_string());
    ["out.raw", "err.raw", "index.jsonl"].map(|f| Some(std::fs::metadata(dir.join(f)).ok()?.len()))
}

/// The steps that started: from the record once it is written, before that from the journal.
fn steps(record: Option<&RunRecord>, events: &[Event]) -> Vec<StepLine> {
    if let Some(r) = record {
        let one = |s: &StepRecord, finally| StepLine {
            n: s.n,
            id: s.id.clone(),
            outcome: s.outcome,
            rc: s.rc,
            reason: s.reason.clone(),
            finally,
        };
        let main = r.steps.iter().map(|s| one(s, false));
        return main.chain(r.finally.iter().map(|s| one(s, true))).collect();
    }
    let n_of = |e: &Event| u32::try_from(e.fields.get("n")?.as_u64()?).ok();
    let mut out: Vec<StepLine> = Vec::new();
    for e in events {
        let known = ["step-started", "step-ended", FINALLY_STEP].contains(&e.ev.as_str());
        let Some(n) = n_of(e).filter(|_| known) else {
            continue;
        };
        let at = out.iter().position(|s| s.n == n).unwrap_or_else(|| {
            out.push(StepLine {
                n,
                id: "block".to_owned(),
                outcome: None,
                rc: None,
                reason: None,
                finally: false,
            });
            out.len() - 1
        });
        let step = &mut out[at];
        if let Some(id) = e.str_field("id") {
            step.id = id.to_owned();
        }
        step.finally |= e.ev == FINALLY_STEP;
        if e.ev == "step-ended" {
            let outcome = e.fields.get("outcome").cloned();
            step.outcome = outcome.and_then(|o| serde_json::from_value(o).ok());
            step.reason = e.str_field("reason").map(str::to_owned);
            let rc = e.fields.get("rc").and_then(Value::as_i64);
            step.rc = rc.and_then(|rc| i32::try_from(rc).ok());
        }
    }
    out
}

/// A run's record, as its human and as the agent may see it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordRead {
    /// The run.
    pub run: String,
    /// The mismatch warnings, and what could not be read.
    pub warnings: Vec<String>,
    /// The note of a run that was declined at an approve step (D29).
    pub declined: Option<String>,
    /// Whether output, gate values and infos are withheld from the agent.
    pub withheld: bool,
    /// All of it, in the form of `ordo show --json`. A run without a record has the little that
    /// is printed for it.
    pub operator: Value,
    /// What `ordo show --json` prints now, from the same code (D101).
    pub agent: Value,
    /// The run that recovers it (D91).
    pub recovered_by: Option<String>,
    /// Its journal, a line per event.
    pub journal: Vec<Event>,
    /// The record's time and length, and the journal's length.
    stamp: (Option<(std::time::SystemTime, u64)>, Option<u64>),
}

/// Reads the record of `run`, unless it is the same as `before`.
pub fn record(
    store: &ProjectStore,
    run: &str,
    before: Option<&Arc<RecordRead>>,
) -> Arc<RecordRead> {
    let journal = std::fs::metadata(store.run_dir(run).join("events.jsonl"));
    let stamp = (
        crate::facts::stamp(store, run),
        journal.ok().map(|m| m.len()),
    );
    if let Some(b) = before.filter(|b| b.run == run && b.stamp == stamp && stamp.0.is_some()) {
        return Arc::clone(b);
    }
    let mut out = RecordRead {
        run: run.to_owned(),
        withheld: true,
        stamp,
        ..RecordRead::default()
    };
    match store.events(run) {
        Ok(events) => out.journal = events,
        Err(e) => out.warnings.push(format!("events.jsonl: {e}")),
    }
    out.recovered_by = ordo_store::view::recovered_by(&out.journal);
    let mut s = match seen(store, run) {
        Ok(s) => s,
        Err(f) => {
            out.warnings.push(f.message);
            return Arc::new(out);
        }
    };
    s.rehash(store, run);
    out.warnings.extend(s.warnings(run));
    out.withheld = s.withheld();
    out.declined = ordo_store::view::declined_note(s.record.as_ref());
    out.agent = show_json(run, &s);
    out.operator = match &s.record {
        Some(r) => visible_record(r, false, s.release_mismatch),
        None => out.agent.clone(),
    };
    if let Some(o) = out.operator.as_object_mut() {
        o.insert("released".into(), Value::Bool(!out.withheld));
    }
    Arc::new(out)
}
