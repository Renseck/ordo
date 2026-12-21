//! Agent commands that read (spec 12.4, 13.1, 13.4): `show`, `log`, `runs`, `status`, `wait`,
//! `doctor`. Before release (when required) they show state, rc and gate pass/fail only: no
//! output, actual values, parsed values, vars or infos (hard rule 4).

use crate::out::{note, say};
use ordo_exec::visible::field;
use std::path::Path;
use std::time::{Duration, Instant};

use ordo_model::RunRecord;
use ordo_model::record::RunState;
use ordo_store::locks::console_lock_free;
use ordo_store::{Event, ProjectStore, QueueState};
use serde_json::{Value, json};

use crate::ctx::{self, State};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, exit_for, state_name};

/// What an id names now.
enum Target {
    /// A queued (or taken, not yet created) submission.
    Queued { id: String, state: QueueState },
    /// A run.
    Run { id: String, sub: Option<String> },
}

fn target(store: &ProjectStore, id: &str) -> Result<Target, Fail> {
    if ordo_store::files::is_id('r', id) {
        if !store.run_dir(id).is_dir() {
            return Err(Fail::new(Exit::NotFound, format!("no run {id}")));
        }
        return Ok(Target::Run {
            id: id.into(),
            sub: None,
        });
    }
    if !ordo_store::files::is_id('s', id) {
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
struct Seen {
    state: RunState,
    reason: Option<String>,
    outcome: Option<String>,
    ended: bool,
    /// The record's release verifies (the journal alone never counts).
    released: bool,
    /// The record carries a release whose hash no longer matches: read as unreleased.
    release_mismatch: bool,
    release_required: bool,
    record: Option<RunRecord>,
    title: String,
    /// Raw files whose sha256 no longer matches the record (D54), as `step <n> <stream>`.
    raw_mismatch: Vec<String>,
    /// What the run waits for from the human (`approve <step>`, `waiver <step>`, `finally
    /// <step>`), from the last journal event when it is `waiting`.
    next: Option<String>,
    /// While blocked by a blackout window: when it ends (D88).
    blackout_until: Option<String>,
}

fn str_of(e: &Event, k: &str) -> Option<String> {
    e.str_field(k).map(str::to_owned)
}

fn seen(store: &ProjectStore, run: &str) -> Result<Seen, Fail> {
    let events = store
        .events(run)
        .map_err(|e| Fail::new(Exit::Internal, format!("{run}: {e}")))?;
    let record = store
        .read_record(run)
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let created = events.first();
    let title = created.and_then(|e| str_of(e, "title")).unwrap_or_default();
    let release_required = created
        .and_then(|e| e.fields.get("release_required"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let check = record
        .as_ref()
        .map_or(runs::ReleaseCheck::Absent, runs::check_release);
    let released = check == runs::ReleaseCheck::Verified;
    let release_mismatch = check == runs::ReleaseCheck::Mismatch;
    if let Some(end) = runs::ended(&events) {
        let state = end
            .str_field("state")
            .and_then(|s| serde_json::from_value(Value::String(s.into())).ok())
            .unwrap_or(RunState::Failed);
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
            raw_mismatch: Vec::new(),
            next: None,
            blackout_until: None,
        });
    }
    let last_block = events.iter().rposition(|e| e.ev == "blocked");
    let last_acquired = events
        .iter()
        .rposition(|e| e.ev == "lock-acquired" || e.ev == crate::blackout::CLEARED);
    let next = events
        .last()
        .filter(|e| e.ev == "waiting")
        .and_then(|e| str_of(e, "next"));
    let state = match (last_block, last_acquired) {
        _ if next.is_some() => RunState::WaitingHuman,
        (Some(b), a) if a.is_none_or(|a| a < b) => RunState::Blocked,
        _ if events.iter().any(|e| e.ev == "approved") => RunState::Running,
        _ => RunState::AwaitingStart,
    };
    let blackout_until = last_block
        .filter(|_| state == RunState::Blocked)
        .and_then(|b| str_of(&events[b], "until"));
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
        raw_mismatch: Vec::new(),
        next,
        blackout_until,
    })
}

/// D29: the note for a run declined at an approve step.
fn declined_note(record: Option<&RunRecord>) -> Option<String> {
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
    fn withheld(&self) -> bool {
        (self.release_required || self.release_mismatch) && !self.released
    }

    /// Prints the mismatch warning on stderr, when there is one.
    fn warn(&self, run: &str) {
        if self.release_mismatch && self.raw_mismatch.is_empty() {
            note!("ordo: release hash mismatch for {run}");
        }
        for m in &self.raw_mismatch {
            note!("ordo: output hash mismatch for {run} {m}");
        }
    }

    /// D54: once the release verifies, re-hashes the raw files; a mismatch reads as withheld,
    /// like a release hash mismatch.
    fn rehash(&mut self, store: &ProjectStore, run: &str) {
        if !self.released {
            return;
        }
        let Some(record) = &self.record else {
            return;
        };
        self.raw_mismatch = runs::raw_mismatches(record, &store.run_dir(run));
        if !self.raw_mismatch.is_empty() {
            self.released = false;
            self.release_mismatch = true;
        }
    }
}

fn failed_gates(record: Option<&RunRecord>) -> Vec<String> {
    record
        .into_iter()
        .flat_map(|r| r.steps.iter().chain(&r.finally))
        .flat_map(|s| s.gates.iter())
        .filter(|g| g.result == ordo_model::record::GateResult::Fail)
        .map(|g| g.name.clone())
        .collect()
}

/// The record as the agent may see it: before release, without output summaries, actual
/// values, parsed values, vars and infos, in main and finally steps. A pipeline step's text and
/// its gates' resolved operands are withheld too: the text carries earlier steps' `::set` values
/// (D28) and a resolved operand can carry an earlier gate's actual value (D39).
fn visible(record: &RunRecord, withheld: bool, mismatch: bool) -> Value {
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
    let pipeline = record.kind == ordo_model::record::RunKind::Pipeline;
    // D93: a choices command's output is withheld; its values stay.
    for c in v["choices"].as_array_mut().into_iter().flatten() {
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
            withhold_step(step, pipeline);
        }
    }
    v
}

fn withhold_step(step: &mut Value, pipeline: bool) {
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
    if pipeline {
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
            if pipeline {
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
        if pipeline {
            g.remove("resolved");
        }
    }
}

/// Prints one step's status line, gate table, waivers, and (when released) infos and warnings.
fn print_step(s: &ordo_model::record::StepRecord, finally: bool, withheld: bool) {
    let outcome = s.outcome.map(|o| o.as_str()).unwrap_or("?");
    let place = match (&s.stage, finally) {
        (_, true) => " (finally)".to_owned(),
        (Some(stage), false) => format!(" (stage {stage})"),
        (None, false) => String::new(),
    };
    if s.step_type == ordo_model::record::StepType::Approve {
        say!("step {} {}{place}: approve, {outcome}", s.n, s.id);
        return;
    }
    let rc = s.rc.map_or_else(|| "-".into(), |r| r.to_string());
    say!(
        "step {} {}{place}: {outcome} rc {rc} (expected {})",
        s.n,
        s.id,
        s.rc_expected
    );
    for g in &s.gates {
        let expected = serde_json::to_value(&g.declared)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let actual = if withheld {
            "(withheld)".into()
        } else {
            g.actual
                .as_ref()
                .map_or("-".to_owned(), |a| field(&a.to_string()))
        };
        say!("  {} | {expected} | {actual} | {:?}", g.name, g.result);
        if let Some(w) = &g.waiver {
            say!(
                "  waived by {} at {}: {}",
                field(&w.by),
                w.at,
                field(&w.note)
            );
        }
    }
    if withheld {
        return;
    }
    for i in &s.infos {
        say!("  info {} = {}", i.name, field(&i.value));
    }
    for w in &s.warnings {
        say!("  warning {}: {}", w.code, field(&w.detail));
    }
}

/// `ordo show <id> [--json] [--output]`.
pub fn show(flag: Option<&Path>, id: &str, as_json: bool, output: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false)?;
    let store = &state.store;
    let (run, _sub) = match target(store, id)? {
        Target::Queued { id, state } => {
            let s = match state {
                QueueState::Withdrawn => "withdrawn",
                QueueState::Taken => "taken by the operator client",
                _ => "queued",
            };
            if as_json {
                println!(
                    "{}",
                    json!({ "schema": 1, "id": id, "state": s, "released": false })
                );
            } else {
                say!("{id}: {s}");
            }
            return if output {
                Err(Fail::new(Exit::Withheld, "output withheld: no run yet"))
            } else {
                Ok(Exit::Ok)
            };
        }
        Target::Run { id, sub } => (id, sub),
    };
    let mut seen = seen(store, &run)?;
    seen.rehash(store, &run);
    seen.warn(&run);
    if output && seen.withheld() {
        return Err(Fail::new(
            Exit::Withheld,
            format!("output withheld until release (`ordo release {run}`)"),
        ));
    }
    if as_json {
        let v = match &seen.record {
            Some(r) => visible(r, seen.withheld(), seen.release_mismatch),
            None => {
                json!({ "record_schema": 1, "run": run, "state": state_name(seen.state), "title": seen.title, "released": false })
            }
        };
        println!("{v}");
        return Ok(Exit::Ok);
    }
    say!(
        "{run}: {} — {}{}",
        field(&seen.title),
        state_name(seen.state),
        seen.reason
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default()
    );
    let Some(record) = &seen.record else {
        return Ok(Exit::Ok);
    };
    if let Some(note) = declined_note(Some(record)) {
        say!("{note}");
    }
    for t in &record.trees {
        if let Some(head) = &t.head {
            say!("tree {}: HEAD {head}", t.executor);
        }
    }
    for a in &record.approvals {
        say!("approved {} by {} at {}", a.what, field(&a.by), a.at);
    }
    if let Some(commit) = &record.definition.commit {
        say!(
            "definitions: {} at {commit}",
            record.definition.git_ref.as_deref().unwrap_or("?")
        );
    }
    for (name, value) in &record.inputs {
        say!("input {name} = {value:?}");
    }
    for s in &record.steps {
        print_step(s, false, seen.withheld());
    }
    for s in &record.finally {
        print_step(s, true, seen.withheld());
    }
    if seen.withheld() {
        say!("output withheld until release");
        return Ok(Exit::Ok);
    }
    if output {
        let runs = record.steps.iter().chain(&record.finally);
        for s in runs.filter(|s| s.step_type == ordo_model::record::StepType::Run) {
            let raw = std::fs::read(
                store
                    .run_dir(&run)
                    .join("steps")
                    .join(s.n.to_string())
                    .join("out.raw"),
            )
            .unwrap_or_default();
            say!("--- step {} output ---", s.n);
            for line in ordo_exec::normalise::normalise(&raw).lines {
                say!("{line}");
            }
        }
    }
    Ok(Exit::Ok)
}

/// `ordo log <id> [--step N] [--stream out|err|merged] [--raw] [--tail N]`.
pub fn log(
    flag: Option<&Path>,
    id: &str,
    step: u32,
    stream: &str,
    raw: bool,
    tail: Option<usize>,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false)?;
    let store = &state.store;
    let Target::Run { id: run, .. } = target(store, id)? else {
        return Err(Fail::new(Exit::Withheld, "output withheld: no run yet"));
    };
    let mut seen = seen(store, &run)?;
    seen.rehash(store, &run);
    seen.warn(&run);
    if seen.withheld() {
        return Err(Fail::new(
            Exit::Withheld,
            format!("output withheld until release (`ordo release {run}`)"),
        ));
    }
    let dir = store.run_dir(&run).join("steps").join(step.to_string());
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap_or_default();
    let bytes = match stream {
        "out" => read("out.raw"),
        "err" => read("err.raw"),
        "merged" => merged(&dir),
        other => {
            return Err(Fail::new(
                Exit::Usage,
                format!("--stream {other}: out, err or merged"),
            ));
        }
    };
    if raw {
        use std::io::Write;
        let _ = std::io::stdout().write_all(&bytes);
        return Ok(Exit::Ok);
    }
    let lines = ordo_exec::normalise::normalise(&bytes).lines;
    let skip = tail.map_or(0, |n| lines.len().saturating_sub(n));
    if skip > 0 {
        say!("-- {skip} earlier lines omitted --");
    }
    for line in &lines[skip..] {
        say!("{line}");
    }
    Ok(Exit::Ok)
}

/// The two streams interleaved by the index (approximate order, spec 9.2).
fn merged(dir: &Path) -> Vec<u8> {
    let out = std::fs::read(dir.join("out.raw")).unwrap_or_default();
    let err = std::fs::read(dir.join("err.raw")).unwrap_or_default();
    let index = std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default();
    let mut bytes = Vec::new();
    for line in index.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (Some(offset), Some(len)) = (e["offset"].as_u64(), e["len"].as_u64()) else {
            continue;
        };
        let src = if e["stream"] == "err" { &err } else { &out };
        let (a, b) = (offset as usize, (offset + len) as usize);
        if let Some(chunk) = src.get(a..b) {
            bytes.extend_from_slice(chunk);
        }
    }
    bytes
}

/// `ordo runs [--state s] [--limit N] [--json]`.
pub fn list(flag: Option<&Path>, want: Option<&str>, limit: usize, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false)?;
    let store = &state.store;
    let mut rows = Vec::new();
    for run in store
        .runs()
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?
        .iter()
        .rev()
    {
        let Ok(s) = seen(store, run) else { continue };
        let name = state_name(s.state);
        if want.is_some_and(|w| w != name) {
            continue;
        }
        rows.push(json!({ "run": run, "state": name, "title": s.title, "released": s.released }));
        if rows.len() >= limit {
            break;
        }
    }
    if as_json {
        println!("{}", json!({ "schema": 1, "runs": rows }));
        return Ok(Exit::Ok);
    }
    for r in &rows {
        say!(
            "{}  {:<14} {}",
            r["run"].as_str().unwrap_or(""),
            r["state"].as_str().unwrap_or(""),
            field(r["title"].as_str().unwrap_or(""))
        );
    }
    Ok(Exit::Ok)
}

/// One `wait`/`status` observation.
struct Observed {
    json: Value,
    exit: Option<Exit>,
    note_once: Option<&'static str>,
}

fn observe(state: &State, id: &str, until_released: bool) -> Result<Observed, Fail> {
    let store = &state.store;
    let observable = ordo_store::statedir::locks_observable(&state.facts, &state.resolved);
    let console_free = observable.then(|| console_lock_free(store.dir()).unwrap_or(false));
    match target(store, id)? {
        Target::Queued { id, state: q } => {
            let (name, exit) = match q {
                QueueState::Withdrawn => ("withdrawn", Some(Exit::Rejected)),
                QueueState::Taken => ("awaiting_start", None),
                _ => ("queued", None),
            };
            let note = match console_free {
                None => Some("operator client status unknown"),
                Some(true) if exit.is_none() => Some("no operator client running; waiting"),
                _ => None,
            };
            let json = json!({ "schema": 1, "id": id, "run": null, "state": name, "outcome": null,
                "failed_gates": [], "released": false, "next": if exit.is_some() { "none" } else { "start" }, "note": note });
            Ok(Observed {
                json,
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
            let recovered_by = store
                .events(&run)
                .ok()
                .and_then(|e| crate::rrun::recovered_by(&e));
            let json = json!({ "schema": 1, "id": sub.unwrap_or_else(|| run.clone()), "run": run,
                "state": state_name(s.state), "outcome": s.outcome, "reason": s.reason, "failed_gates": failed,
                "released": s.released, "release_mismatch": s.release_mismatch, "next": next, "note": note,
                "recovered_by": recovered_by });
            Ok(Observed {
                json,
                exit,
                note_once: None,
            })
        }
    }
}

/// `ordo wait <id> [--until terminal|released] [--timeout <dur>] [--json]`.
pub fn wait(
    flag: Option<&Path>,
    id: &str,
    until: &str,
    timeout: Option<&str>,
    as_json: bool,
) -> CmdResult {
    let until_released = match until {
        "terminal" => false,
        "released" => true,
        other => {
            return Err(Fail::new(
                Exit::Usage,
                format!("--until {other}: terminal or released"),
            ));
        }
    };
    let limit = timeout
        .map(ordo_config::check::parse_duration)
        .transpose()
        .map_err(|e| Fail::new(Exit::Usage, format!("--timeout: {e}")))?;
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false)?;
    let started = Instant::now();
    let mut said = false;
    let mut warned = false;
    loop {
        let o = observe(&state, id, until_released)?;
        if let Some(note) = o.note_once.filter(|_| !said) {
            note!("ordo: {note}");
            said = true;
        }
        if o.json["release_mismatch"] == Value::Bool(true) && !warned {
            note!(
                "ordo: release hash mismatch for {}",
                o.json["run"].as_str().unwrap_or(id)
            );
            warned = true;
        }
        let expired = limit.is_some_and(|l| started.elapsed() >= l);
        let exit = o.exit.or(expired.then_some(Exit::Timeout));
        if let Some(exit) = exit {
            print_observed(&o.json, as_json);
            return Ok(exit);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn print_observed(v: &Value, as_json: bool) {
    if as_json {
        println!("{v}");
        return;
    }
    let s = |k: &str| v[k].as_str().unwrap_or("-").to_owned();
    say!(
        "{} {} state {} outcome {} next {}",
        s("id"),
        s("run"),
        s("state"),
        s("outcome"),
        s("next")
    );
    if let Some(n) = v["note"].as_str() {
        say!("note: {}", field(n));
    }
    if let Some(r) = v["recovered_by"].as_str() {
        say!("recovered by: {r}");
    }
}

/// `ordo status [<id>]`: one observation, or the project overview.
pub fn status(flag: Option<&Path>, id: Option<&str>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false)?;
    if let Some(id) = id {
        let o = observe(&state, id, false)?;
        print_observed(&o.json, as_json);
        return Ok(Exit::Ok);
    }
    let store = &state.store;
    let queued = store.queued().unwrap_or_default();
    let observable = ordo_store::statedir::locks_observable(&state.facts, &state.resolved);
    let console = if !observable {
        "unknown"
    } else if console_lock_free(store.dir()).unwrap_or(false) {
        "not running"
    } else {
        "running"
    };
    let mut active = Vec::new();
    for run in store.runs().unwrap_or_default() {
        if let Ok(s) = seen(store, &run)
            && !s.ended
        {
            active.push(
                json!({ "run": run, "state": state_name(s.state), "title": s.title,
                                "blackout_until": s.blackout_until }),
            );
        }
    }
    let leftovers = runs::all_leftovers(store);
    let unverified = crate::recovery::unverified(store);
    let obligations = open_obligations(store);
    if as_json {
        println!(
            "{}",
            json!({ "schema": 1, "project": project.config.id, "operator_client": console, "queued": queued, "active": active, "sensitive_leftovers": leftovers.files.iter().map(runs::Leftover::to_json).collect::<Vec<_>>(), "unreadable_runs": leftovers.unreadable.iter().map(runs::Unreadable::to_json).collect::<Vec<_>>(), "unverified_recovery": unverified_json(&unverified), "obligations": obligations })
        );
        return Ok(Exit::Ok);
    }
    say!("project {}: operator client {console}", project.config.id);
    say!(
        "queued: {}",
        if queued.is_empty() {
            "none".into()
        } else {
            queued.join(", ")
        }
    );
    for a in &active {
        say!(
            "active: {} {} {}",
            a["run"].as_str().unwrap_or(""),
            a["state"].as_str().unwrap_or(""),
            field(a["title"].as_str().unwrap_or(""))
        );
        if let Some(u) = a["blackout_until"].as_str() {
            say!("  !!! BLOCKED BY BLACKOUT until {u}");
        }
    }
    print_leftovers(&leftovers);
    for (run, why) in &unverified {
        let run = run.as_deref().unwrap_or("(runs directory)");
        say!("run {run}: sensitive artifacts and hand-off files not deleted: {why}");
    }
    print_obligations(&obligations);
    Ok(Exit::Ok)
}

/// The open obligations (section 11.7) as `status` and `doctor` show them: name, opener and
/// when; an unreadable directory is shown as such, never as none open.
fn open_obligations(store: &ProjectStore) -> Value {
    match store.open_obligations() {
        Ok(list) => list
            .iter()
            .map(|o| {
                json!({ "name": o["name"], "run": o["run"], "step": o["step"],
                        "opened_at": o["opened_at"] })
            })
            .collect(),
        Err(e) => json!({ "error": e.to_string() }),
    }
}

/// Prints the open obligations, highlighted: they never run anything (section 11.7).
fn print_obligations(obligations: &Value) {
    if let Some(e) = obligations["error"].as_str() {
        say!("obligations: unreadable ({e})");
        return;
    }
    for o in obligations.as_array().into_iter().flatten() {
        say!(
            "OBLIGATION OPEN: {} (run {} step {} at {})",
            o["name"].as_str().unwrap_or(""),
            o["run"].as_str().unwrap_or(""),
            o["step"].as_str().unwrap_or(""),
            o["opened_at"].as_str().unwrap_or("")
        );
    }
}

/// Runs whose recovery deleted nothing because `approval.json` was missing or did not match
/// (D85).
fn unverified_json(list: &[(Option<String>, String)]) -> Value {
    list.iter()
        .map(|(run, why)| json!({ "run": run, "reason": why }))
        .collect()
}

/// Lists sensitive artifacts not known to be deleted (spec 11.8).
fn print_leftovers(leftovers: &runs::AllLeftovers) {
    for u in &leftovers.unreadable {
        say!("{}", u.line());
    }
    for l in &leftovers.files {
        say!(
            "sensitive artifact not deleted: run {} step {} {}{}",
            l.run,
            l.n,
            l.name,
            l.detail
                .as_deref()
                .map(|d| format!(" ({})", field(d)))
                .unwrap_or_default()
        );
    }
}

/// Whether the operator client can put itself in its own job object (D27): tried on this
/// process, which then stays in it until it exits. Unix needs none.
fn outer_job() -> String {
    if !cfg!(windows) {
        return "not needed (process groups)".into();
    }
    match ordo_exec::contain_self() {
        Ok(()) => "available".into(),
        Err(e) => format!("unavailable: {e} (tty steps are refused, D27)"),
    }
}

/// `ordo doctor [--json]`: what this ordo sees; changes nothing outside this process.
pub fn doctor(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let facts = ctx::facts()?;
    let resolved = ordo_store::statedir::resolve(&facts);
    let project = ctx::load_project(flag);
    let shells: Vec<Value> = [ordo_exec::shells::Shell::Bash, ordo_exec::shells::Shell::Sh, ordo_exec::shells::Shell::Pwsh]
        .into_iter()
        .map(|s| json!({ "shell": format!("{s:?}").to_lowercase(), "path": ordo_exec::shells::locate(s).ok() }))
        .collect();
    let mut checks = json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "state_dir": resolved.as_ref().map(|r| r.root.display().to_string()).ok(),
        "state_dir_how": resolved.as_ref().map(|r| r.how.describe()).ok(),
        "state_dir_error": resolved.as_ref().err().map(ToString::to_string),
        "override": facts.override_dir.as_ref().map(|d| d.display().to_string()),
        "in_wsl": facts.in_wsl,
        "user_config": facts.user_config_path.as_ref().map(|p| p.display().to_string()),
        "project": project.as_ref().map(|p| p.config.id.clone()).ok(),
        "project_error": project.as_ref().err().map(|f| f.message.clone()),
        "shells": shells,
        "agent_context": crate::term::agent_context(),
        "outer_job": outer_job(),
    });
    if let (Ok(p), Ok(r)) = (&project, &resolved) {
        let dir = r.project_dir(&p.config.id);
        let observable = ordo_store::statedir::locks_observable(&facts, r);
        checks["locks_observable"] = Value::Bool(observable);
        checks["operator_client_running"] = observable
            .then(|| console_lock_free(&dir).map(|free| !free).ok())
            .flatten()
            .map_or(Value::Null, Value::Bool);
        checks["mode"] = json!(dir.is_dir().then(|| {
            match std::fs::metadata(&dir).map(|m| m.permissions().readonly()) {
                Ok(true) => "read-only",
                _ => "read-write (not probed)",
            }
        }));
        let store = ProjectStore::new(dir.clone());
        let leftovers = runs::all_leftovers(&store);
        checks["sensitive_leftovers"] = leftovers
            .files
            .iter()
            .map(runs::Leftover::to_json)
            .collect();
        checks["unreadable_runs"] = leftovers
            .unreadable
            .iter()
            .map(runs::Unreadable::to_json)
            .collect();
        checks["unverified_recovery"] = unverified_json(&crate::recovery::unverified(&store));
        checks["obligations"] = open_obligations(&store);
    }
    if as_json {
        println!("{checks}");
        return Ok(Exit::Ok);
    }
    for (k, v) in checks.as_object().into_iter().flatten() {
        say!("{k}: {v}");
    }
    Ok(Exit::Ok)
}
