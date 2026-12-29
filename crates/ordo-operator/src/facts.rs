//! The read commands' facts (D101, spec 13.1), as values of [`ordo_model::facts`]: gathered here
//! for the command line and the console, printed by neither. What could not be read is carried
//! as an error next to the value, never taken as empty. Nothing here executes a step, a check or
//! a choices command.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use ordo_config::check::{BlockError, check_block, lints};
use ordo_config::inputs::{check_given, discover};
use ordo_exec::env::resolve_program;
use ordo_exec::normalise::{self, Reading};
use ordo_exec::shells::{self, Shell};
use ordo_exec::visible;
use ordo_gate::compare::CURSOR_UNRESOLVED;
use ordo_model::ProjectConfig;
use ordo_model::Submission;
use ordo_model::claude::Commands;
use ordo_model::facts::{
    ActiveRun, DefinitionsFacts, Doctor, ExecutorFacts, ExecutorReadiness, Executors, InputFacts,
    Obligations, OpenObligation, OperatorClient, PipelineFacts, Pipelines, RunRow, Runs, SCHEMA,
    ShellFacts, Status, StoreFacts, TreeKind, Unreadable,
};
use ordo_model::pipeline::{InputValue, Pipeline, PipelineKind, StartRequest};
use ordo_model::project::{Blackout, Executor, Handoff};
use ordo_model::record::{ApprovalLint, RunKind, RunRecord, RunState, StepRecord, Warning};
use ordo_store::locks::console_lock_free;
use ordo_store::view::{Seen, exit_for, seen, state_name};
use ordo_store::{ProjectStore, QueueState};
use serde_json::Value;

use crate::ctx::{self, Project, Source, State, var};
use crate::exit::{Exit, Fail};
use crate::runs;
use crate::session::Session;

/// Whether lock state can be read here (D15).
pub fn observable(state: &State) -> bool {
    ordo_store::statedir::locks_observable(&state.facts, &state.resolved)
}

/// `ordo status` without an id.
pub fn status(project: &Project, state: &State) -> Status {
    status_of(project, &state.store, operator_client(state))
}

/// The same from inside the operator client that holds `console.lock`.
pub fn overview(session: &Session) -> Status {
    let client = (OperatorClient::Running, None);
    status_of(&session.project(), session.store(), client)
}

fn status_of(
    project: &Project,
    store: &ProjectStore,
    (operator_client, lock_error): (OperatorClient, Option<String>),
) -> Status {
    let (queued, queue_error) = match store.queued() {
        Ok(q) => (q, None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    let (active, active_unreadable) = active(store);
    let leftovers = runs::all_leftovers(store);
    Status {
        schema: SCHEMA,
        project: project.config.id.clone(),
        operator_client,
        queued_titles: crate::queued::titles(project, store, &queued),
        queued,
        active,
        sensitive_leftovers: leftovers.files,
        unreadable_runs: leftovers.unreadable,
        unverified_recovery: crate::recovery::unverified(store),
        obligations: obligations(store),
        queue_error,
        lock_error,
        active_unreadable,
    }
}

/// Whether an operator client runs, and why its lock could not be probed: it is then taken as
/// running, as every reader of the lock does.
pub(crate) fn operator_client(state: &State) -> (OperatorClient, Option<String>) {
    if !observable(state) {
        return (OperatorClient::Unknown, None);
    }
    match console_lock_free(state.store.dir()) {
        Ok(true) => (OperatorClient::NotRunning, None),
        Ok(false) => (OperatorClient::Running, None),
        Err(e) => (OperatorClient::Running, Some(e.to_string())),
    }
}

/// The runs that have not ended, and those that could not be read.
fn active(store: &ProjectStore) -> (Vec<ActiveRun>, Vec<Unreadable>) {
    let runs = match store.runs() {
        Ok(r) => r,
        Err(e) => return (Vec::new(), vec![unreadable(None, format!("runs: {e}"))]),
    };
    let (mut active, mut bad) = (Vec::new(), Vec::new());
    for run in runs {
        match seen(store, &run) {
            Ok(s) if s.ended => {}
            Ok(s) => active.push(ActiveRun {
                run,
                state: s.state,
                title: s.title,
                blackout_until: s.blackout_until,
            }),
            Err(e) => bad.push(unreadable(Some(run), e.message)),
        }
    }
    (active, bad)
}

fn unreadable(run: Option<String>, detail: String) -> Unreadable {
    Unreadable { run, detail }
}

/// The open obligations (section 11.7).
pub fn obligations(store: &ProjectStore) -> Obligations {
    let list = match store.open_obligations() {
        Ok(l) => l,
        Err(e) => {
            return Obligations::Unreadable {
                error: e.to_string(),
            };
        }
    };
    let text = |o: &Value, k: &str| o[k].as_str().map(str::to_owned);
    let one = |o: &Value| OpenObligation {
        name: text(o, "name"),
        run: text(o, "run"),
        step: text(o, "step"),
        opened_at: text(o, "opened_at"),
    };
    Obligations::Open(list.iter().map(one).collect())
}

/// Who opened an obligation, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opener {
    /// The run.
    pub run: String,
    /// Its step.
    pub step: String,
    /// When.
    pub at: String,
}

/// An obligation with everybody who opened it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Obligation {
    /// Its name.
    pub name: String,
    /// The last one to open it.
    pub opener: Opener,
    /// Those before, oldest first (D50).
    pub previous: Vec<Opener>,
}

/// A dismissal (D50).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dismissal {
    /// The obligation as it was.
    pub was: Obligation,
    /// Who dismissed it.
    pub by: String,
    /// When.
    pub at: String,
    /// Why.
    pub note: String,
}

/// The obligations of a project: more than `status` tells of the open ones, and the dismissed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminders {
    /// The open ones by name, or why they cannot be read.
    pub open: Result<Vec<Obligation>, String>,
    /// The dismissals, oldest first.
    pub dismissed: Vec<Dismissal>,
    /// The dismissals that cannot be read.
    pub errors: Vec<String>,
}

/// Reads them.
pub fn reminders(store: &ProjectStore) -> Reminders {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("?").to_owned();
    let opener = |v: &Value| Opener {
        run: text(v, "run"),
        step: text(v, "step"),
        at: text(v, "opened_at"),
    };
    let one = |name: String, v: &Value| Obligation {
        name,
        opener: opener(v),
        previous: v["previous"]
            .as_array()
            .into_iter()
            .flatten()
            .map(opener)
            .collect(),
    };
    let open = store.open_obligations();
    let open = open.map(|l| l.iter().map(|v| one(text(v, "name"), v)).collect());
    let (dismissed, errors) = match store.dismissals() {
        Ok(read) => read,
        Err(e) => (Vec::new(), vec![e.to_string()]),
    };
    let dismissal = |v: &Value| Dismissal {
        was: one(text(v, "name"), &v["obligation"]),
        by: text(v, "by"),
        at: text(v, "at"),
        note: text(v, "note"),
    };
    Reminders {
        open: open.map_err(|e| e.to_string()),
        dismissed: dismissed.iter().map(dismissal).collect(),
        errors,
    }
}

/// `ordo runs`: at most `limit` runs, newest first; `want` keeps one state, by its name.
pub fn runs(store: &ProjectStore, want: Option<&str>, limit: usize) -> Result<Runs, Fail> {
    let all = store
        .runs()
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let mut out = Runs {
        schema: SCHEMA,
        runs: Vec::new(),
        unreadable: Vec::new(),
    };
    for run in all.into_iter().rev() {
        let s = match seen(store, &run) {
            Ok(s) => s,
            Err(e) => {
                out.unreadable.push(unreadable(Some(run), e.message));
                continue;
            }
        };
        if want.is_some_and(|w| w != state_name(s.state)) {
            continue;
        }
        out.runs.push(summary(run, s, None).row());
        if out.runs.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// A run in a list, as its journal and its record say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    /// The run.
    pub run: String,
    /// Its title.
    pub title: String,
    /// Whether its record is one of a probe.
    pub probe: bool,
    /// The submission it was taken from.
    pub submission: Option<String>,
    /// Its state.
    pub state: RunState,
    /// Why it ended, when it did.
    pub reason: Option<String>,
    /// Whether it ended.
    pub ended: bool,
    /// What `ordo wait` exits with for it, once it ended.
    pub exit: Option<Exit>,
    /// Whether its release verifies.
    pub released: bool,
    /// Its release no longer matches the record.
    pub release_mismatch: bool,
    /// Whether output, gate values and infos are withheld from the agent.
    pub withheld: bool,
    /// What it waits for from the human.
    pub next: Option<String>,
    /// While blocked: by what.
    pub blocked: Option<String>,
    /// What it did not wait for as a run of a refresh, and who holds it or until when.
    pub not_waited: Option<String>,
    /// What its steps warned of about obligations (D50).
    pub obligations: Vec<Warning>,
    /// Its record's time and length when it was read: an ended run changes only by a release.
    stamp: Option<(SystemTime, u64)>,
}

impl RunSummary {
    /// Why it ended; for a run that did not wait, who holds the lock or until when it would have
    /// waited.
    pub fn why(&self) -> Option<String> {
        let reason = self.reason.as_ref()?;
        Some(match &self.not_waited {
            Some(held) if held.starts_with(reason.as_str()) => held.clone(),
            Some(held) => format!("{reason}: {held}"),
            None => reason.clone(),
        })
    }

    /// Its row in `ordo runs`.
    pub fn row(&self) -> RunRow {
        RunRow {
            run: self.run.clone(),
            state: self.state,
            title: self.title.clone(),
            released: self.released,
        }
    }
}

/// Every run, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunList {
    /// Those that could be read.
    pub runs: Vec<Arc<RunSummary>>,
    /// The others; without a run when the runs cannot be listed.
    pub unreadable: Vec<Unreadable>,
}

/// Reads every run. One that `known` has as ended, with the same record, is not read again.
pub fn run_list(store: &ProjectStore, known: &RunList) -> RunList {
    let mut out = RunList::default();
    let all = match store.runs() {
        Ok(all) => all,
        Err(e) => {
            out.unreadable.push(unreadable(None, format!("runs: {e}")));
            return out;
        }
    };
    let known: BTreeMap<&str, _> = known.runs.iter().map(|r| (r.run.as_str(), r)).collect();
    for run in all.into_iter().rev() {
        let stamp = stamp(store, &run);
        let same = |r: &&&Arc<RunSummary>| r.ended && stamp.is_some() && r.stamp == stamp;
        if let Some(r) = known.get(run.as_str()).filter(same) {
            out.runs.push(Arc::clone(r));
            continue;
        }
        match seen(store, &run) {
            Ok(s) => out.runs.push(Arc::new(summary(run, s, stamp))),
            Err(e) => out.unreadable.push(unreadable(Some(run), e.message)),
        }
    }
    out
}

/// The time and the length of a run's record; `None` before it is written.
pub(crate) fn stamp(store: &ProjectStore, run: &str) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(store.run_dir(run).join("record.json")).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn summary(run: String, s: Seen, stamp: Option<(SystemTime, u64)>) -> RunSummary {
    let exit = || exit_for(s.state, s.outcome.as_deref(), s.reason.as_deref());
    let steps = s
        .record
        .iter()
        .flat_map(|r| r.steps.iter().chain(&r.finally));
    let warnings = steps.flat_map(|s| &s.warnings);
    let of_obligations = warnings.filter(|w| w.code.starts_with("obligation-"));
    RunSummary {
        exit: s.ended.then(exit),
        obligations: of_obligations.cloned().collect(),
        probe: s.record.as_ref().is_some_and(|r| r.kind == RunKind::Probe),
        withheld: s.withheld(),
        run,
        title: s.title,
        submission: s.submission,
        state: s.state,
        reason: s.reason,
        ended: s.ended,
        released: s.released,
        release_mismatch: s.release_mismatch,
        next: s.next,
        blocked: s.blocked,
        not_waited: s.not_waited,
        stamp,
    }
}

/// Which of a step's stored streams to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// `out.raw`.
    Out,
    /// `err.raw`.
    Err,
    /// Both, interleaved by the index (approximate order, spec 9.2).
    Merged,
}

/// A step's stored bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// The bytes that could be read.
    pub bytes: Vec<u8>,
    /// What could not be read, and why. A file that is not there is no error: the step wrote
    /// none.
    pub errors: Vec<String>,
}

/// The stored output of step `step` of `run`. The caller decides whether it may be shown (hard
/// rule 4): this reads the files and asks nothing.
pub fn output(store: &ProjectStore, run: &str, step: u32, stream: Stream) -> Output {
    let dir = store.run_dir(run).join("steps").join(step.to_string());
    let mut errors = Vec::new();
    let mut read = |name: &str| match std::fs::read(dir.join(name)) {
        Ok(b) => b,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!("{name}: {e}"));
            }
            Vec::new()
        }
    };
    let bytes = match stream {
        Stream::Out => read("out.raw"),
        Stream::Err => read("err.raw"),
        Stream::Merged => {
            let (out, err, index) = (read("out.raw"), read("err.raw"), read("index.jsonl"));
            match String::from_utf8(index) {
                Ok(index) => merged(&out, &err, &index, &mut errors),
                Err(e) => {
                    errors.push(format!("index.jsonl: {e}"));
                    Vec::new()
                }
            }
        }
    };
    Output { bytes, errors }
}

/// The lines of a step's stored output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    /// The lines.
    pub lines: Vec<String>,
    /// What the reader must know of them, in a line each.
    pub notes: Vec<String>,
}

/// The lines of `output`, which is stream `stream` of step `step` of `run`, read as the step's
/// record says (spec 9.3). Before there is a record the index says whether it was a terminal.
pub fn text(
    store: &ProjectStore,
    run: &str,
    record: Option<&RunRecord>,
    step: u32,
    stream: Stream,
    output: &Output,
) -> Text {
    let steps = record
        .into_iter()
        .flat_map(|r| r.steps.iter().chain(&r.finally));
    let step_record = steps.into_iter().find(|s| s.n == step);
    let (version, io) = step_record.map_or((None, None), |s| (s.normaliser, s.io));
    let tagged = version.is_none() && tagged_pty(store, run, step);
    let reading = match stream {
        // A terminal has one stream; its err.raw is empty.
        Stream::Err => Reading::Text,
        Stream::Out | Stream::Merged => Reading::stored(version, io, tagged),
    };
    let read = normalise::read(&output.bytes, reading);
    let unknown = version.filter(|v| *v > normalise::VERSION).map(|v| {
        format!(
            "step {step} was read with version {v} of the normaliser, which this ordo does not know; this is version {}",
            normalise::VERSION
        )
    });
    // The record says it of the bytes that the step wrote. A redacted row is drawn anew, so the
    // stored bytes decide only when there is no record.
    let found = match step_record {
        Some(s) if reading == Reading::Terminal => unresolved(s),
        Some(_) => None,
        None => read.unresolved.as_ref().map(ToString::to_string),
    };
    let unresolved = found.map(|what| format!("step {step}: {}", unresolved_note(&what)));
    Text {
        lines: read.lines,
        notes: unknown.into_iter().chain(unresolved).collect(),
    }
}

/// What the terminal of `step` did that the reader does not follow, as its record has it (D193).
pub(crate) fn unresolved(step: &StepRecord) -> Option<String> {
    let mut warnings = step.warnings.iter();
    let found = warnings.find(|w| w.code == CURSOR_UNRESOLVED)?;
    Some(found.detail.clone())
}

/// What a reader of such an output is told.
pub(crate) fn unresolved_note(what: &str) -> String {
    format!("{CURSOR_UNRESOLVED}: {what}; the lines may differ from what the terminal showed")
}

/// Whether the step's index has the tag of a pseudo-terminal.
fn tagged_pty(store: &ProjectStore, run: &str, step: u32) -> bool {
    use std::io::BufRead;
    let dir = store.run_dir(run).join("steps").join(step.to_string());
    let Ok(index) = std::fs::File::open(dir.join("index.jsonl")) else {
        return false;
    };
    let mut line = String::new();
    let _ = std::io::BufReader::new(index).read_line(&mut line);
    serde_json::from_str::<Value>(&line).is_ok_and(|e| e["stream"] == "pty")
}

/// The two streams interleaved by the index.
fn merged(out: &[u8], err: &[u8], index: &str, errors: &mut Vec<String>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (i, line) in index.lines().enumerate() {
        match chunk(out, err, line) {
            Some(c) => bytes.extend_from_slice(c),
            None => errors.push(format!("index.jsonl: line {} names no output", i + 1)),
        }
    }
    bytes
}

fn chunk<'a>(out: &'a [u8], err: &'a [u8], line: &str) -> Option<&'a [u8]> {
    let e: Value = serde_json::from_str(line).ok()?;
    let from = usize::try_from(e["offset"].as_u64()?).ok()?;
    let len = usize::try_from(e["len"].as_u64()?).ok()?;
    let src = if e["stream"] == "err" { err } else { out };
    src.get(from..from.checked_add(len)?)
}

/// Whether an executor's program resolves on this host; `None` for one of another OS.
pub fn program_resolves(e: &Executor) -> Option<bool> {
    (e.os == ordo_exec::env::host_os()).then(|| {
        resolve_program(
            &e.program,
            var("PATH").as_deref(),
            var("PATHEXT").as_deref(),
        )
        .is_some()
    })
}

/// `ordo executors`.
pub fn executors(project: &Project) -> Executors {
    let one = |(name, e): (&String, &Executor)| ExecutorFacts {
        name: name.clone(),
        dialect: e.dialect,
        os: e.os,
        target: e.target,
        handoff: e.handoff,
        tty: e.handoff == Handoff::File,
        tree: if e.workdir.is_some() {
            TreeKind::Git
        } else {
            TreeKind::None
        },
        locks: e.locks.clone(),
        routed: e.routed,
        program_resolves: program_resolves(e),
    };
    Executors {
        schema: SCHEMA,
        executors: project.config.executors.iter().map(one).collect(),
    }
}

/// `ordo pipelines`: glob choices are discovered, choices commands are not run (D36).
pub fn pipelines(project: &Project) -> Result<Pipelines, Fail> {
    let tree = ctx::definitions_tree(project)?;
    let from_ref = matches!(project.source, Source::Ref { .. });
    let mut list = Vec::new();
    for (id, loaded) in &project.defs.pipelines {
        let p = &loaded.pipeline;
        let choices = discover(p, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
        let command = p
            .inputs
            .values()
            .any(|s| s.choices.as_ref().is_some_and(|c| c.command.is_some()));
        list.push(PipelineFacts {
            id: id.clone(),
            kind: p.kind,
            title: p.title.clone(),
            path: loaded.path.clone(),
            inputs: inputs(p, &choices),
            needs_definitions_ref: command && !from_ref,
        });
    }
    Ok(Pipelines {
        schema: SCHEMA,
        pipelines: list,
    })
}

fn inputs(p: &Pipeline, choices: &BTreeMap<String, Vec<String>>) -> Vec<InputFacts> {
    p.inputs
        .iter()
        .map(|(name, spec)| InputFacts {
            name: name.clone(),
            input_type: spec.input_type,
            multi: spec.multi,
            pattern: spec.pattern.clone(),
            choices: choices.get(name).cloned(),
        })
        .collect()
}

/// What `validate` reads (D53).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A block submission (JSON).
    Block,
    /// A pipeline start request (JSON).
    Start,
    /// A pipeline file (TOML).
    Pipeline,
    /// A project config (TOML).
    Project,
}

impl Kind {
    /// Parses `--kind`.
    pub fn parse(text: &str) -> Result<Kind, Fail> {
        match text {
            "block" => Ok(Kind::Block),
            "start" => Ok(Kind::Start),
            "pipeline" => Ok(Kind::Pipeline),
            "project" => Ok(Kind::Project),
            other => Err(Fail::new(
                Exit::Usage,
                format!("--kind {other}: block, start, pipeline or project"),
            )),
        }
    }

    /// Its name, as `--kind` has it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Block => "block",
            Kind::Start => "start",
            Kind::Pipeline => "pipeline",
            Kind::Project => "project",
        }
    }

    /// What `validate` prints of one that is valid.
    pub fn valid(self) -> &'static str {
        match self {
            Kind::Block => "valid",
            Kind::Start => "valid start request",
            Kind::Pipeline => "valid pipeline",
            Kind::Project => "valid project config",
        }
    }

    /// D53: the first non-whitespace character after an optional UTF-8 byte order mark decides:
    /// `{` is JSON (a block or a start request by its `kind`), anything else TOML (a pipeline
    /// when it has a top-level `kind` key, else a project config).
    pub fn detect(text: &str) -> Kind {
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        if body.trim_start().starts_with('{') {
            return match ordo_config::submission_kind(body).as_deref() {
                Some("start") => Kind::Start,
                _ => Kind::Block,
            };
        }
        if ordo_config::toml_has_key(body, "kind") == Some(true) {
            Kind::Pipeline
        } else {
            Kind::Project
        }
    }
}

/// A lint of a block's script, as `validate` prints it.
pub fn lint_line(lint: &ApprovalLint) -> String {
    let at = lint.line.map(|l| format!(" (line {l})"));
    let (severity, message) = (&lint.severity, visible::field(&lint.message));
    format!("lint {severity}: {message}{}", at.unwrap_or_default())
}

/// Checks a block submission against the project, and returns it with the lints of its script.
pub fn checked_block(
    project: &Project,
    text: &str,
) -> Result<(Submission, Vec<ApprovalLint>), Fail> {
    let block = ordo_config::submission_from_json(text)
        .map_err(|e| Fail::new(Exit::Invalid, format!("submission: {e}")))?;
    match check_block(&project.config, &block) {
        Ok(()) => {}
        Err(BlockError::Invalid(errors)) => {
            return Err(Fail::new(Exit::Invalid, errors.join("; ")));
        }
        Err(BlockError::Forbidden(hits)) => return Err(forbidden(&hits)),
    }
    let found = lints(&project.config, &block.script);
    Ok((block, found))
}

/// What a queue entry holds, read as a take reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submitted {
    /// A block.
    Block {
        /// It.
        submission: Box<Submission>,
        /// The lints of its script.
        lints: Vec<ApprovalLint>,
        /// Why a take would end it, with the definitions as they are now.
        refusal: Option<Fail>,
    },
    /// A request to start a pipeline.
    Start(StartRequest),
    /// Neither, and why.
    Invalid(String),
}

/// Reads the file of a queue entry.
pub fn submitted(project: &Project, bytes: &[u8]) -> Submitted {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Submitted::Invalid("the submission is not valid UTF-8".into());
    };
    if ordo_config::submission_kind(text).as_deref() == Some("start") {
        let request = ordo_config::start_from_json(text);
        return request.map_or_else(|e| Submitted::Invalid(e.to_string()), Submitted::Start);
    }
    let submission = match ordo_config::submission_from_json(text) {
        Ok(b) => b,
        Err(e) => return Submitted::Invalid(e.to_string()),
    };
    Submitted::Block {
        lints: lints(&project.config, &submission.script),
        refusal: checked_block(project, text).err(),
        submission: Box::new(submission),
    }
}

/// A queue entry with its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    /// The submission.
    pub id: String,
    /// Where it is.
    pub state: QueueState,
    /// The run of a taken one, when there is one, or why the runs cannot be read.
    pub run: Result<Option<String>, String>,
    /// Its bytes as written, or why they cannot be read.
    pub file: Result<Vec<u8>, String>,
}

/// Every queue entry, oldest first. A file that `known` has in the same state is not read again:
/// it never changes there.
pub fn queue(
    store: &ProjectStore,
    known: &[Arc<QueueEntry>],
) -> Result<Vec<Arc<QueueEntry>>, String> {
    let entries = store.queue_entries().map_err(|e| e.to_string())?;
    let one = |(id, state): (String, QueueState)| {
        let before = known.iter().find(|e| e.id == id && e.state == state);
        if let Some(e) = before.filter(|e| state != QueueState::Taken && e.file.is_ok()) {
            return Arc::clone(e);
        }
        let taken = state == QueueState::Taken;
        let run = taken.then(|| store.run_for_submission(&id));
        Arc::new(QueueEntry {
            file: store.read_entry(&id, state).map_err(|e| e.to_string()),
            run: run.unwrap_or(Ok(None)).map_err(|e| e.to_string()),
            id,
            state,
        })
    };
    Ok(entries.into_iter().map(one).collect())
}

fn forbidden(hits: &[String]) -> Fail {
    Fail::new(Exit::Policy, format!("forbidden: {}", hits.join("; ")))
}

/// Refuses a probe: it runs from a refresh only (D52).
pub fn no_probe(pipeline: &Pipeline) -> Result<(), Fail> {
    if pipeline.kind != PipelineKind::Probe {
        return Ok(());
    }
    let id = &pipeline.id;
    let why =
        format!("{id}: a probe runs only from a refresh, which a human starts: ordo refresh {id}");
    Err(Fail::new(Exit::Invalid, why))
}

/// Checks a start request's pipeline and given inputs against the definitions (section 7.4):
/// no probe, input names, types, string patterns and glob choices; exit 10 otherwise.
pub fn checked_start<'a>(
    project: &'a Project,
    id: &str,
    given: &BTreeMap<String, InputValue>,
) -> Result<&'a Pipeline, Fail> {
    let loaded = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Fail::new(Exit::Invalid, format!("pipeline {id} is not defined")))?;
    no_probe(&loaded.pipeline)?;
    let tree = ctx::definitions_tree(project)?;
    let choices =
        discover(&loaded.pipeline, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
    check_given(&loaded.pipeline, given, &choices)
        .map_err(|e| Fail::new(Exit::Invalid, e.join("; ")))?;
    Ok(&loaded.pipeline)
}

/// `ordo validate` (D53) of `text`, which came from `name`; the lints of a block. The project is
/// loaded only for what needs one: a project config is checked on its own.
pub fn validate(
    project: &mut dyn FnMut() -> Result<Project, Fail>,
    name: &str,
    text: &str,
    kind: Kind,
) -> Result<Vec<ApprovalLint>, Fail> {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    if kind == Kind::Project {
        return project_config(body).map(|()| Vec::new());
    }
    let project = project()?;
    match kind {
        Kind::Block => checked_block(&project, body).map(|(_, lints)| lints),
        Kind::Start => {
            let request = ordo_config::start_from_json(body)
                .map_err(|e| Fail::new(Exit::Invalid, format!("start request: {e}")))?;
            checked_start(&project, &request.pipeline, &request.inputs)?;
            Ok(Vec::new())
        }
        Kind::Pipeline | Kind::Project => pipeline_file(&project, name, body).map(|()| Vec::new()),
    }
}

fn project_config(body: &str) -> Result<(), Fail> {
    let config = ordo_config::project_from_toml(body)
        .map_err(|e| Fail::new(Exit::Invalid, format!("project config: {e}")))?;
    let errors = ordo_config::check::check_project(&config);
    if errors.is_empty() {
        return Ok(());
    }
    Err(Fail::new(Exit::Invalid, errors.join("; ")))
}

fn pipeline_file(project: &Project, name: &str, body: &str) -> Result<(), Fail> {
    let pipe = ordo_config::pipeline_from_toml(name, body)
        .map_err(|e| Fail::new(Exit::Invalid, format!("pipeline: {e}")))?;
    let (errors, forbid) =
        ordo_config::pipeline::check_pipeline(&project.config, &pipe, &project.defs.scripts);
    if !errors.is_empty() {
        return Err(Fail::new(Exit::Invalid, errors.join("; ")));
    }
    if !forbid.is_empty() {
        return Err(forbidden(&forbid));
    }
    Ok(())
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

/// Where the definitions came from and what the policy said when they were loaded (D121).
fn definitions(project: &Result<Project, Fail>) -> Option<DefinitionsFacts> {
    let facts = |source: &str, policy: &str| DefinitionsFacts {
        source: source.into(),
        git_ref: None,
        commit: None,
        policy: policy.into(),
        error: None,
    };
    match project {
        Ok(p) => Some(match &p.source {
            Source::Ref { name, commit, .. } => DefinitionsFacts {
                git_ref: Some(name.clone()),
                commit: Some(commit.clone()),
                ..facts("ref", "passed")
            },
            Source::Worktree => facts("worktree", "no ref"),
        }),
        Err(f) if f.exit == Exit::Policy => Some(DefinitionsFacts {
            error: Some(f.message.clone()),
            ..facts("ref", "refused")
        }),
        Err(_) => None,
    }
}

/// Per executor whether its program resolves and whether the operator client can verify it
/// (D121): a check is declared and the definitions passed the policy (D33). No check runs here.
pub fn readiness(project: &Project) -> Vec<ExecutorReadiness> {
    let from_ref = matches!(project.source, Source::Ref { .. });
    let one = |(name, e): (&String, &Executor)| {
        let why = match (e.check.is_some(), from_ref) {
            (false, _) => Some("no check declared"),
            (true, false) => Some("definitions from the working tree (D33)"),
            (true, true) => None,
        };
        ExecutorReadiness {
            name: name.clone(),
            program_resolves: program_resolves(e),
            check_declared: e.check.is_some(),
            can_be_verified: why.is_none(),
            why_not: why.map(str::to_owned),
        }
    };
    project.config.executors.iter().map(one).collect()
}

/// A blackout window and its next time, in UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowFacts {
    /// As declared.
    pub window: Blackout,
    /// Whether it is in force now; its margin is not in it.
    pub now: bool,
    /// When it starts and ends, now or next; `None` when its days never come.
    pub next: Option<(String, String)>,
}

/// The project's blackout windows.
pub fn windows(config: &ProjectConfig) -> Vec<WindowFacts> {
    let now = jiff::Timestamp::now();
    let one = |b: &Blackout| {
        let next = ordo_config::blackout::next(b, now);
        WindowFacts {
            window: b.clone(),
            now: next.is_some_and(|(from, _)| from <= now),
            next: next.map(|(from, until)| (from.to_string(), until.to_string())),
        }
    };
    let all = config.resources.iter().flat_map(|r| &r.blackout);
    all.map(one).collect()
}

/// The version of the tz database that the windows are computed with (D94).
pub fn tzdb() -> String {
    let of = crate::blackout::tzdb();
    let iana = of.iana.as_deref().unwrap_or("unknown");
    format!(
        "bundled tz database {iana} (jiff-tzdb {})",
        of.crate_version
    )
}

/// The state dir, and the projects it knows (D106).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The root that this client uses for as long as it runs.
    pub root: String,
    /// Where that came from.
    pub how: String,
    /// The root of the next start and where it comes from, or why that would be refused.
    pub next: Result<(String, String), String>,
    /// `ORDO_STATE_DIR`.
    pub override_dir: Option<String>,
    /// The user config's path.
    pub user_config: Option<String>,
    /// `state_dir` in it.
    pub user_state_dir: Option<String>,
    /// Every root of every project.
    pub known: Vec<KnownProject>,
    /// Why the projects cannot be listed.
    pub error: Option<String>,
}

/// A root of a project that has a directory in the state dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownProject {
    /// The project id.
    pub id: String,
    /// The root; empty when `project.json` cannot be read.
    pub root: String,
    /// Whether an operator client runs.
    pub lock: Lock,
}

/// Who has a project's `console.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lock {
    /// This client, for this root.
    Here,
    /// Another client; or this one, for another clone.
    Running,
    /// Nobody.
    Free,
    /// That cannot be known, for this reason.
    Unknown(String),
}

/// The state dir and the projects in it. Each lock is tried once (D122): never call it in a loop.
pub fn places(session: &Session) -> Places {
    let resolved = &session.resolved;
    let facts = session.facts();
    let next = facts.as_ref().map_err(|f| f.message.clone());
    let next = next.and_then(|f| ordo_store::statedir::resolve(f).map_err(|e| e.to_string()));
    let shown = |p: &Path| p.display().to_string();
    let facts = facts.unwrap_or_default();
    let mut out = Places {
        root: shown(&resolved.root),
        how: resolved.how.describe().to_owned(),
        next: next.map(|r| (shown(&r.root), r.how.describe().to_owned())),
        override_dir: facts.override_dir.as_deref().map(shown),
        user_config: facts.user_config_path.as_deref().map(shown),
        user_state_dir: facts.user_state_dir.clone(),
        known: Vec::new(),
        error: None,
    };
    let observable = ordo_store::statedir::locks_observable(&facts, resolved);
    let dirs = match std::fs::read_dir(resolved.root.join("projects")) {
        Ok(dirs) => dirs.filter_map(Result::ok).map(|d| d.path()),
        Err(e) => {
            out.error = Some(e.to_string());
            return out;
        }
    };
    let mut dirs: Vec<_> = dirs.filter(|d| d.is_dir()).collect();
    dirs.sort();
    for dir in dirs {
        known(&mut out.known, session, dir, observable);
    }
    out
}

fn known(
    all: &mut Vec<KnownProject>,
    session: &Session,
    dir: std::path::PathBuf,
    observable: bool,
) {
    let own = dir == session.store().dir();
    let looked = || match console_lock_free(&dir) {
        Ok(true) => Lock::Free,
        Ok(false) => Lock::Running,
        Err(e) => Lock::Unknown(e.to_string()),
    };
    let lock = match (own, observable) {
        // Its own is not tried.
        (true, _) => Lock::Running,
        (_, false) => Lock::Unknown("locks do not cross WSL and Windows (D15)".to_owned()),
        _ => looked(),
    };
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
    let file = match ProjectStore::new(dir).roots() {
        Ok(file) => file,
        Err(e) => {
            all.push(KnownProject {
                id: name.unwrap_or_default(),
                root: String::new(),
                lock: Lock::Unknown(format!("project.json: {e}")),
            });
            return;
        }
    };
    let here = session.project().root.clone();
    for root in file.roots {
        let here = own && ctx::same_folder(Path::new(&root.path), &here);
        all.push(KnownProject {
            id: file.id.clone(),
            root: root.path,
            lock: if here { Lock::Here } else { lock.clone() },
        });
    }
}

/// What hashing the output of the released runs found (D54).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Integrity {
    /// The runs that were hashed, each with its warnings.
    pub checked: BTreeMap<String, Vec<String>>,
    /// How many are still to do.
    pub left: usize,
}

/// Hashes the output of released runs that `known` does not have yet, for about `budget`: a large
/// project takes several calls.
pub fn integrity(
    store: &ProjectStore,
    runs: &RunList,
    known: &Integrity,
    budget: Duration,
) -> Integrity {
    let end = Instant::now() + budget;
    let mut out = Integrity::default();
    for r in runs.runs.iter().filter(|r| r.released) {
        if let Some(found) = known.checked.get(&r.run) {
            out.checked.insert(r.run.clone(), found.clone());
            continue;
        }
        if Instant::now() >= end {
            out.left += 1;
            continue;
        }
        // One that cannot be read any more is among the unreadable runs at the next reading.
        let Ok(mut s) = seen(store, &r.run) else {
            continue;
        };
        s.rehash(store, &r.run);
        out.checked.insert(r.run.clone(), s.warnings(&r.run));
    }
    out
}

/// `ordo doctor`; `agent_context` is the client's own finding, and `commands` are those of its
/// command line. It changes nothing outside this process.
pub fn doctor(
    flag: Option<&Path>,
    agent_context: bool,
    commands: &Commands,
) -> Result<Doctor, Fail> {
    doctor_of(&ctx::facts()?, flag, agent_context, commands)
}

/// The same from inside the operator client that has `session`; a console does not start in an
/// agent's context (exit 14).
pub fn diagnose(session: &Session, commands: &Commands) -> Result<Doctor, Fail> {
    let root = &session.project().root;
    doctor_of(&session.facts()?, Some(root), false, commands)
}

fn doctor_of(
    facts: &ordo_store::statedir::Facts,
    flag: Option<&Path>,
    agent_context: bool,
    commands: &Commands,
) -> Result<Doctor, Fail> {
    let resolved = ordo_store::statedir::resolve(facts);
    let project = ctx::load_project(flag);
    let shells = [Shell::Bash, Shell::Sh, Shell::Pwsh]
        .into_iter()
        .map(|s| ShellFacts {
            shell: format!("{s:?}").to_lowercase(),
            path: shells::locate(s).ok().map(|p| p.display().to_string()),
        })
        .collect();
    let store = match (&project, &resolved) {
        (Ok(p), Ok(r)) => Some(store_facts(p, r, facts)),
        _ => None,
    };
    let resolved = resolved.as_ref();
    let project_facts = project.as_ref().ok();
    let claude = crate::claude::facts(&crate::claude::Asked {
        version: env!("CARGO_PKG_VERSION"),
        commands,
        config_dir: facts.claude_dir.as_deref(),
        state_dir: resolved.ok().map(|r| r.root.as_path()),
        project: project_facts.map(|p| (p.root.as_path(), &p.config)),
    });
    Ok(Doctor {
        schema: SCHEMA,
        version: env!("CARGO_PKG_VERSION").into(),
        state_dir: resolved.map(|r| r.root.display().to_string()).ok(),
        state_dir_how: resolved.map(|r| r.how.describe().to_owned()).ok(),
        state_dir_error: resolved.err().map(ToString::to_string),
        override_dir: facts.override_dir.as_ref().map(|d| d.display().to_string()),
        in_wsl: facts.in_wsl,
        user_config: facts
            .user_config_path
            .as_ref()
            .map(|p| p.display().to_string()),
        project: project.as_ref().map(|p| p.config.id.clone()).ok(),
        project_error: project.as_ref().err().map(|f| f.message.clone()),
        definitions: definitions(&project),
        executors: project.as_ref().map(readiness).ok(),
        shells,
        agent_context,
        outer_job: outer_job(),
        claude,
        store,
    })
}

fn store_facts(
    project: &Project,
    resolved: &ordo_store::statedir::Resolved,
    facts: &ordo_store::statedir::Facts,
) -> StoreFacts {
    let dir = resolved.project_dir(&project.config.id);
    let locks_observable = ordo_store::statedir::locks_observable(facts, resolved);
    let (operator_client_running, lock_error) = match console_lock_free(&dir) {
        _ if !locks_observable => (None, None),
        Ok(free) => (Some(!free), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let mode =
        dir.is_dir().then(
            || match std::fs::metadata(&dir).map(|m| m.permissions().readonly()) {
                Ok(true) => "read-only".to_owned(),
                _ => "read-write (not probed)".to_owned(),
            },
        );
    let store = ProjectStore::new(dir);
    let leftovers = runs::all_leftovers(&store);
    StoreFacts {
        root_error: ctx::root_error(project, &store),
        locks_observable,
        operator_client_running,
        mode,
        sensitive_leftovers: leftovers.files,
        unreadable_runs: leftovers.unreadable,
        unverified_recovery: crate::recovery::unverified(&store),
        obligations: obligations(&store),
        lock_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordo_store::statedir::{Facts, How, Resolved};

    const CONFIG: &str = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n\
        [policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n\
        [policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";

    /// A project and an empty state dir under the temp dir.
    fn fixture(tag: &str) -> (Project, State) {
        let root = std::env::temp_dir().join(format!("ordo-facts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let resolved = Resolved {
            root: root.clone(),
            how: How::Override,
        };
        let dir = resolved.project_dir("p");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let project = Project {
            root,
            config: ordo_config::project_from_toml(CONFIG).unwrap_or_else(|e| panic!("{e}")),
            source: Source::Worktree,
            defs: Default::default(),
        };
        let state = State {
            store: ProjectStore::new(dir),
            resolved,
            facts: Facts::default(),
        };
        (project, state)
    }

    #[test]
    fn an_empty_state_dir_has_no_errors() {
        let (project, state) = fixture("empty");
        let s = status(&project, &state);
        assert_eq!(s.operator_client, OperatorClient::NotRunning);
        assert_eq!((s.queue_error, s.lock_error), (None, None));
        assert!(s.queued.is_empty() && s.active.is_empty() && s.active_unreadable.is_empty());
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn what_cannot_be_read_is_an_error_and_never_an_empty_list() {
        let (project, state) = fixture("broken");
        let dir = state.store.dir().to_path_buf();
        // A file where a directory belongs, and the other way round.
        std::fs::write(dir.join("queue"), "x").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(dir.join("console.lock")).unwrap_or_else(|e| panic!("{e}"));
        let run = dir.join("runs").join("r-1");
        std::fs::create_dir_all(&run).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(run.join("events.jsonl"), "{broken\n{}\n").unwrap_or_else(|e| panic!("{e}"));
        let s = status(&project, &state);
        assert!(s.queue_error.is_some());
        // Linux opens a directory for reading and locks it, so there it reads as a free lock.
        if cfg!(windows) {
            assert!(s.lock_error.is_some(), "a directory opens as a file");
            assert_eq!(s.operator_client, OperatorClient::Running);
        }
        let bad: Vec<_> = s
            .active_unreadable
            .iter()
            .map(|u| u.run.as_deref())
            .collect();
        assert_eq!(bad, [Some("r-1")]);
        let list = runs(&state.store, None, 20).unwrap_or_else(|e| panic!("{}", e.message));
        assert!(list.runs.is_empty());
        assert_eq!(list.unreadable.len(), 1);
        let _ = std::fs::remove_dir_all(&project.root);
    }

    #[test]
    fn output_reports_unreadable_files_and_index_lines_but_not_absent_files() {
        let (project, state) = fixture("output");
        let store = &state.store;
        assert_eq!(output(store, "r-1", 1, Stream::Merged), Output::default());
        let dir = store.run_dir("r-1").join("steps").join("1");
        std::fs::create_dir_all(dir.join("err.raw")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("out.raw"), "one\ntwo\n").unwrap_or_else(|e| panic!("{e}"));
        let index = "{\"stream\":\"out\",\"offset\":4,\"len\":4}\nbad\n\
                     {\"stream\":\"out\",\"offset\":4,\"len\":9}\n";
        std::fs::write(dir.join("index.jsonl"), index).unwrap_or_else(|e| panic!("{e}"));
        let got = output(store, "r-1", 1, Stream::Merged);
        assert_eq!(got.bytes, b"two\n");
        assert_eq!(got.errors.len(), 3, "{:?}", got.errors);
        assert!(got.errors[0].starts_with("err.raw: "));
        assert_eq!(got.errors[1], "index.jsonl: line 2 names no output");
        assert_eq!(output(store, "r-1", 1, Stream::Out).errors, [""; 0]);
        let _ = std::fs::remove_dir_all(&project.root);
    }
}
