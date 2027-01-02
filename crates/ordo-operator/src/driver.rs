//! The run driver (spec 11): prepares the approval document of a taken block, checks its trees,
//! and drives the engine through the run: locks, the tree re-check, the step, gates, waivers,
//! the record. Only the operator client calls it, after the human approved (hard rule 3); the
//! executed text is the in-memory approved copy.

use crate::admission::{Admission, Claim};
use crate::human::{
    self, Human, Interrupt, Note, Phase, Sink, Subject, confirm_cancel, operator, wants_cancel,
};
use crate::out::{note, say};
use crate::passthrough::Passthrough;
use ordo_exec::visible::{LiveEcho, RESET, field};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use ordo_config::check::{lints, parse_duration};
use ordo_engine::{Action, BlockRun, Cause, FailedGate, Input, StepEnd};
use ordo_exec::env::{child_env, resolve_program};
use ordo_exec::process::{Control, End, STREAM_LEFT_OPEN, StepRun, StepSpec, run_step, sha256_hex};
use ordo_exec::redact::{Rule, Rules};
use ordo_exec::stream::{StepStreams, Stream};
use ordo_gate::compare::{CURSOR_UNRESOLVED, Resolve};
use ordo_gate::eval::{GateOutcome, ParserRun};
use ordo_gate::parsers::{self, ParserError, Values};
use ordo_gate::refs::WithParsed;
use ordo_model::pipeline::ParserSpec;
use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
use ordo_model::record::{
    Approval, ApprovalLint, Definition, DefinitionSource, GateRecord, GateResult, Io, NameValue,
    ObligationsRecord, ParserOutcome, ParserRecord, RunKind, RunRecord, RunState, StepOutcome,
    StepRecord, StepType, TreeRecord, Waiver, Warning,
};
use ordo_model::{GateSpec, ParsedValue, ProjectConfig, Submission};
use ordo_store::ProjectStore;
use ordo_store::locks::LockError;
use ordo_store::view::LOCK_FAILED;
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::exit::{CmdResult, Exit, Fail};
use crate::locks::Locks;
use crate::runs::{self, event, exit_for, now};
use crate::trees::Trees;

/// The step id of a block's single step.
pub const STEP_ID: &str = "block";

/// Maps an I/O error to an internal failure naming `what`.
pub fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
    move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
}

/// Everything the approval view shows and the run uses, in memory.
pub struct Prepared {
    /// The submission.
    pub block: Submission,
    /// The executor's name.
    pub name: String,
    /// The executor table.
    pub executor: Executor,
    /// The executor's program, resolved on PATH.
    pub program: Option<PathBuf>,
    /// The step text: preamble and script.
    pub text: String,
    nonce: String,
    /// The run id.
    pub run_id: String,
    /// Lint findings shown at approval.
    pub lints: Vec<ApprovalLint>,
    /// The trees as checked at approval.
    pub trees: Vec<TreeRecord>,
    checked: Trees,
    snapshot_sha256: String,
    /// The executor check's result (D34, D87).
    pub check: crate::echeck::CheckResult,
    submission_sha256: String,
    /// Whether output needs a release before the agent reads it.
    pub release_required: bool,
    /// The approval document's sha256.
    pub doc_sha256: String,
    /// The approval document's bytes, stored as `approval.json` at approval (D85).
    pub doc: String,
}

/// The `created` event's fields for a taken block.
pub fn created_fields(p: &Prepared, sub: &str) -> Value {
    json!({
        "submission": sub, "kind": "block", "title": p.block.title,
        "submission_sha256": p.submission_sha256, "submitted_by": p.block.submitted_by,
        "context": p.block.context, "release_required": p.release_required,
    })
}

/// The project's redaction rules, compiled. A rule that does not compile is an error naming it
/// (exit 10), never dropped: redaction must not fail open. The semantic checks at load refuse
/// such a rule already; this is the second line.
pub fn redact_rules(config: &ProjectConfig) -> Result<Rules, Fail> {
    let mut rules = Vec::with_capacity(config.policy.redact.len());
    for r in &config.policy.redact {
        let rule = Rule::new(&r.name, &r.pattern).map_err(|e| {
            Fail::new(
                Exit::Invalid,
                format!("policy.redact.{}: the rule does not compile: {e}", r.name),
            )
        })?;
        rules.push(rule);
    }
    Ok(Rules::new(rules))
}

/// Builds the approval document of a checked block: the step text with its preamble, the tree checks, the lints and the document hash.
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    block: Submission,
    bytes: &[u8],
    checks: &crate::echeck::Checks,
) -> Result<Prepared, Fail> {
    let config = &project.config;
    let name = block.executor.clone();
    let executor = config
        .executors
        .get(&name)
        .cloned()
        .ok_or_else(|| Fail::new(Exit::Invalid, format!("executor {name} is not defined")))?;
    let program = resolve_program(
        &executor.program,
        var("PATH").as_deref(),
        var("PATHEXT").as_deref(),
    );
    let run_id = store.new_run_id().map_err(internal("run id"))?;
    let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
    crate::artifacts::check_roots(std::iter::once(&executor))
        .map_err(|e| Fail::new(Exit::Invalid, format!("executors.{name}: {e}")))?;
    let (artifacts, _) = crate::artifacts::preamble_values(&executor, &run_id, &[]);
    let values = ordo_exec::preamble::Values {
        run_id: run_id.clone(),
        step_id: STEP_ID.into(),
        nonce: nonce.clone(),
        artifacts,
        artifact_paths: Vec::new(),
        inputs: Vec::new(),
        vars: Vec::new(),
    };
    let preamble = ordo_exec::preamble::render(executor.dialect, &values, executor.init.as_deref())
        .map_err(|e| Fail::new(Exit::Invalid, e.to_string()))?;
    let text = ordo_exec::preamble::step_text(&preamble, &block.script);
    let checked = Trees::check(
        std::slice::from_ref(&name),
        config,
        store,
        &config.policy.adhoc,
    )?;
    let trees = checked.records();
    let table =
        serde_json::to_value(&executor).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
    let check = checks.result(project, store, &executor, &snapshot_sha256);
    let lints = lints(config, &block.script);
    let release_required = config.policy.release.default == ReleaseMode::Required;
    let submission_sha256 = sha256_hex(bytes);
    let mut executor_json = json!({ "name": name, "table": table, "snapshot_sha256": snapshot_sha256,
                "program": program });
    crate::pipeline::merge(&mut executor_json, check.json());
    let doc = json!({
        "kind": "block",
        "run": run_id,
        "submission": block,
        "submission_sha256": submission_sha256,
        "executor": executor_json,
        "step_text": text,
        "lints": lints,
        "trees": trees,
        "release_required": release_required,
    });
    let doc = doc.to_string();
    let doc_sha256 = sha256_hex(doc.as_bytes());
    Ok(Prepared {
        block,
        name,
        executor,
        program,
        text,
        nonce,
        run_id,
        lints,
        trees,
        checked,
        snapshot_sha256,
        check,
        submission_sha256,
        release_required,
        doc_sha256,
        doc,
    })
}

/// What a running step or choices command asks the human: a cancel (and, for a step, shows its
/// output).
pub(crate) struct StepControl<'a> {
    human: &'a mut dyn Human,
    run: &'a str,
    echo: bool,
    out: LiveEcho,
    err: LiveEcho,
}

impl<'a> StepControl<'a> {
    pub(crate) fn new(human: &'a mut dyn Human, run: &'a str, echo: bool) -> StepControl<'a> {
        StepControl {
            human,
            run,
            echo,
            out: LiveEcho::default(),
            err: LiveEcho::default(),
        }
    }

    /// Resets the style when the step's output may have set one (D110): before a prompt and at
    /// the end of the step.
    fn reset_style(&mut self) {
        if self.out.take_styled() | self.err.take_styled() {
            self.human.live(Stream::Out, RESET);
        }
    }
}

/// The step ended: what the filters still held is shown, and the style is reset.
impl Drop for StepControl<'_> {
    fn drop(&mut self) {
        // A client that panicked is not called again: a second panic would end ordo.
        if std::thread::panicking() {
            return;
        }
        let (out, err) = (self.out.finish(), self.err.finish());
        self.human.live(Stream::Out, &out);
        self.human.live(Stream::Err, &err);
        self.reset_style();
    }
}

impl Control for StepControl<'_> {
    fn cancel_requested(&mut self) -> bool {
        if self.human.cancel_request(self.run) {
            return true;
        }
        match self.human.interrupted() {
            Interrupt::No => false,
            Interrupt::Pressed => {
                self.reset_style();
                confirm_cancel(&mut *self.human, self.run, "\r\ncancel the run? [y/N] ")
            }
            Interrupt::Confirmed => {
                self.human.cancelled(self.run);
                true
            }
        }
    }

    fn now(&self) -> String {
        now()
    }

    fn output(&mut self, stream: Stream, bytes: &[u8]) {
        if !self.echo {
            return;
        }
        let echo = match stream {
            Stream::Err => &mut self.err,
            _ => &mut self.out,
        };
        let text = echo.push(bytes);
        self.human.live(stream, &text);
    }
}

/// No references (blocks).
pub struct NoRefs;

impl ordo_gate::compare::Resolve for NoRefs {
    fn resolve(&self, _path: &str) -> Option<String> {
        None
    }
}

/// The step's record as it ran, gates evaluated.
pub struct Ran {
    /// The step's record (outcome and reason are set by the caller from the engine).
    pub record: StepRecord,
    /// How it ended, for the engine.
    pub end: StepEnd,
    /// The `::set` values exported to later steps.
    pub exported: Vec<(String, String)>,
    /// The gates' actual values as the step reported them, before redaction, by gate name:
    /// later references resolve from these, never from the redacted record (section 10.4).
    pub actuals: BTreeMap<String, String>,
    /// The values its parsers exposed, before redaction (references, section 10.4).
    pub parsed: Values,
}

/// One run step to execute: everything comes from the in-memory approved copy.
pub struct Job<'a> {
    /// 1-based step number (`steps/<n>/`).
    pub n: u32,
    /// The stage (pipelines).
    pub stage: Option<String>,
    /// The step id.
    pub id: String,
    /// The executor's name.
    pub name: &'a str,
    /// The executor table.
    pub executor: &'a Executor,
    /// The executor's program, resolved.
    pub program: Option<PathBuf>,
    /// The run id.
    pub run_id: &'a str,
    /// The final step text.
    pub text: String,
    /// The step's nonce.
    pub nonce: String,
    /// Whether it runs in a PTY.
    pub tty: bool,
    /// Its timeout.
    pub timeout: Option<std::time::Duration>,
    /// The expected rc.
    pub rc_expected: i32,
    /// Contract gates.
    pub gates: &'a [GateSpec],
    /// Parsers, in declaration order.
    pub parsers: &'a [ParserSpec],
    /// Whether a gate or reference names `ansible.changed_tasks` of this step (spec 10.7).
    pub changed_tasks: bool,
    /// Per parser, aligned with `parsers`: `None` for a scriptless parser; for a parser
    /// script its final text, or the error that filling its preamble gave (D82).
    pub parser_texts: Vec<Option<Result<String, String>>>,
    /// Declared `sets` (pipelines); `None` for a block.
    pub sets: Option<&'a [String]>,
    /// The no-gates reason.
    pub no_gates: Option<String>,
    /// References over the run.
    pub refs: &'a dyn Resolve,
    /// The locks it holds.
    pub locks: Vec<String>,
    /// Its artifacts, when its executor has `[artifacts]` (spec 11.8).
    pub artifacts: Option<crate::artifacts::StepArtifacts>,
}

fn spec_for(job: &Job) -> StepSpec {
    spec_with(job, job.text.clone(), job.timeout, None)
}

/// The spec of the step's process, or of its `k`-th parser script (D45).
fn spec_with(
    job: &Job,
    text: String,
    timeout: Option<std::time::Duration>,
    parser: Option<u32>,
) -> StepSpec {
    let lookup = |k: &str| var(k);
    let e = job.executor;
    StepSpec {
        program: job
            .program
            .clone()
            .unwrap_or_else(|| PathBuf::from(&e.program)),
        args: e.args.clone(),
        handoff: e.handoff,
        file: e.file.clone(),
        run_id: job.run_id.to_owned(),
        step_n: job.n,
        parser,
        env: child_env(e.env.as_ref(), &lookup),
        cwd: e
            .workdir
            .clone()
            .filter(|_| e.argv_prefix.is_none())
            .map(PathBuf::from),
        text,
        timeout,
    }
}

/// Runs one step and evaluates it (spec 9, 10.2): streams redacted to `steps/<n>/`, gates with
/// references resolved, `::set` per the step's declared `sets`.
pub fn run_job(
    job: &Job,
    config: &ProjectConfig,
    store: &ProjectStore,
    human: &mut dyn Human,
) -> Result<Ran, Fail> {
    human.phase(Phase::Step {
        id: job.id.clone(),
        remote: job.executor.target == Target::Remote,
    });
    let ran = run_in(job, config, store, human);
    human.phase(Phase::Run);
    ran
}

fn run_in(
    job: &Job,
    config: &ProjectConfig,
    store: &ProjectStore,
    human: &mut dyn Human,
) -> Result<Ran, Fail> {
    let dir = store
        .run_dir(job.run_id)
        .join("steps")
        .join(job.n.to_string());
    let mut streams =
        StepStreams::create(&dir, redact_rules(config)?).map_err(internal("streams"))?;
    let spec = spec_for(job);
    let started = now();
    let (run, io): (StepRun, Io) = if job.tty {
        let io = if cfg!(windows) {
            Io::Conpty
        } else {
            Io::UnixPty
        };
        let step = format!("{} {}", job.n, job.id);
        let mut screen = Passthrough::enter(human, job.run_id, &step);
        let run =
            ordo_exec::pty::run_pty_step(&spec, &mut streams, &mut NoCancel, Some(&mut screen));
        screen.ended(run.rc);
        (run, io)
    } else {
        let mut control = StepControl::new(human, job.run_id, true);
        (run_step(&spec, &mut streams, &mut control), Io::Pipe)
    };
    let ended = now();
    let reading = ordo_exec::normalise::Reading::of(io);
    let normalised = ordo_exec::normalise::read(streams.stdout(), reading);
    let mut parsed = ordo_gate::contract::parse(&normalised.lines, &job.nonce);
    parsed.unresolved = normalised.unresolved.is_some();
    // D42: produced artifacts are hashed only when the process exited with the expected rc,
    // before the parsers.
    let rc_ok = matches!(run.end, End::Exited) && run.rc == Some(job.rc_expected);
    let (produced, artifact_warnings) = match &job.artifacts {
        Some(a) if rc_ok => a.hash_produced(),
        _ => (Vec::new(), Vec::new()),
    };
    let artifact_failed = !artifact_warnings.is_empty();
    // Parsers in declaration order (D42): scriptless ones read the output in memory whether
    // or not rc matched; a parser script runs only after rc matched and the artifacts hashed.
    let mut runs: Vec<ParserDone> = Vec::with_capacity(job.parsers.len());
    let mut parser_cancelled = false;
    for (i, p) in job.parsers.iter().enumerate() {
        let k = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let text = job.parser_texts.get(i).cloned().flatten();
        let done = match text {
            None if parsed.unresolved => ParserDone::unresolved(),
            None => ParserDone::ran(parsers::run_scriptless(
                p.parser,
                &normalised.lines,
                job.changed_tasks,
            )),
            Some(_) if !rc_ok || artifact_failed || parser_cancelled => ParserDone::not_run(),
            Some(Err(e)) => ParserDone::ran(Err(ParserError(format!("preamble-failed: {e}")))),
            Some(Ok(text)) => {
                let rules = std::mem::replace(streams.rules_mut(), Rules::new(Vec::new()));
                let (done, rules) = run_parser_script(job, p, k, text, &dir, rules, human)?;
                *streams.rules_mut() = rules;
                done
            }
        };
        parser_cancelled |= done.cancelled;
        runs.push(done);
    }
    let mut values = Values::new();
    for v in runs.iter().filter_map(|d| d.result.as_ref()?.as_ref().ok()) {
        values.extend(v.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    let scope = WithParsed {
        parsed: &values,
        outer: job.refs,
    };
    let eval = ordo_gate::eval::evaluate_step(
        job.gates,
        job.rc_expected,
        run.rc,
        &parsed,
        &scope,
        job.sets,
    );
    let mut failed = Vec::new();
    let mut gates = Vec::new();
    for (o, spec) in eval.gates.iter().zip(job.gates) {
        gates.push(gate_record(
            o,
            spec,
            "contract",
            streams.rules_mut(),
            &mut failed,
        ));
    }
    let mut parser_records = Vec::new();
    for (p, done) in job.parsers.iter().zip(&runs) {
        let run = match &done.result {
            Some(Ok(v)) => ParserRun::Values(v),
            Some(Err(e)) => ParserRun::Failed(e),
            None if done.unresolved => ParserRun::Unresolved,
            None => ParserRun::NotRun,
        };
        let outcomes = ordo_gate::eval::evaluate_parser_gates(&p.gates, run, &parsed, &scope);
        let source = format!("parser:{}", p.parser.as_str());
        for (o, spec) in outcomes.iter().zip(&p.gates) {
            gates.push(gate_record(
                o,
                spec,
                &source,
                streams.rules_mut(),
                &mut failed,
            ));
        }
        parser_records.push(ParserRecord {
            parser: p.parser,
            outcome: match &done.result {
                Some(Ok(_)) => ParserOutcome::Parsed,
                Some(Err(_)) => ParserOutcome::ParserError,
                None => ParserOutcome::ParserNotRun,
            },
            error: done
                .result
                .as_ref()
                .and_then(|r| r.as_ref().err())
                .map(|e| streams.rules_mut().value(&e.0))
                .or(done.unresolved.then(|| CURSOR_UNRESOLVED.into())),
            text: done.text.as_ref().map(|t| streams.rules_mut().value(t)),
            rc: done.rc,
            stderr: done.stderr.clone(),
        });
    }
    let parsed_record = values
        .iter()
        .map(|(k, v)| (k.clone(), redact_value(v, streams.rules_mut())))
        .collect();
    let infos = eval
        .infos
        .iter()
        .map(|(n, v)| NameValue {
            name: n.clone(),
            value: streams.rules_mut().value(v),
        })
        .collect();
    let vars = eval
        .vars
        .iter()
        .map(|(n, v)| NameValue {
            name: n.clone(),
            value: streams.rules_mut().value(v),
        })
        .collect();
    let cause = match run.end {
        // A cancel confirmed while a parser script ran cancels the step (spec 9.5).
        End::Exited if parser_cancelled => Cause::Cancelled,
        End::Exited => Cause::Exited,
        End::Timeout => Cause::Timeout,
        End::Cancelled => Cause::Cancelled,
        End::Handoff(_) => Cause::Handoff,
        End::Spawn(_) => Cause::Spawn,
    };
    let mut warnings: Vec<Warning> = eval
        .warnings
        .iter()
        .map(|(c, d)| Warning {
            code: c.clone(),
            detail: d.clone(),
        })
        .collect();
    if let End::Handoff(m) | End::Spawn(m) = &run.end {
        warnings.push(Warning {
            code: cause_code(cause).into(),
            detail: m.clone(),
        });
        note!(human, "ordo: {m}");
    }
    if let Some(what) = &run.left_open {
        warnings.push(Warning {
            code: STREAM_LEFT_OPEN.into(),
            detail: what.clone(),
        });
        note!(human, "ordo: {STREAM_LEFT_OPEN}: {what}");
    }
    if let Some(what) = &normalised.unresolved {
        warnings.push(Warning {
            code: CURSOR_UNRESOLVED.into(),
            detail: what.to_string(),
        });
        note!(human, "ordo: {CURSOR_UNRESOLVED}: {what}");
    }
    for (code, name) in eval.bad_value.iter().chain(&eval.set_failure) {
        warnings.push(Warning {
            code: (*code).into(),
            detail: format!("::set {name}"),
        });
    }
    warnings.extend(artifact_warnings);
    let text = streams.rules_mut().value(&job.text);
    let exported = eval.exported.clone();
    let actuals = eval
        .gates
        .iter()
        .zip(job.gates)
        .filter_map(|(o, spec)| Some((spec.name.clone(), o.actual.as_ref()?.to_string())))
        .collect();
    let record = StepRecord {
        n: job.n,
        stage: job.stage.clone(),
        id: job.id.clone(),
        step_type: StepType::Run,
        executor: Some(job.name.to_owned()),
        handoff: Some(job.executor.handoff),
        handoff_sha256: run.handoff_sha256.clone(),
        handoff_encoding: match job.executor.handoff {
            Handoff::File => job.executor.file.as_ref().map(FileHandoff::encoding),
            Handoff::Stdin => None,
        },
        io: Some(io),
        text,
        started: Some(started),
        ended: Some(ended),
        rc_expected: job.rc_expected,
        rc: run.rc,
        killed: Some(run.killed),
        outcome: None,
        reason: None,
        locks: job.locks.clone(),
        normaliser: Some(ordo_exec::normalise::VERSION),
        no_gates: job.no_gates.clone(),
        gates,
        parsed: parsed_record,
        parsers: parser_records,
        infos,
        vars,
        warnings,
        redactions: streams.rules_mut().counts().clone(),
        lossy_chars: Some(normalised.lossy),
        artifacts: produced,
        output: Some(streams.outputs()),
    };
    let end = StepEnd {
        cause,
        remote: job.executor.target == Target::Remote,
        rc_ok: eval.rc_ok,
        failed,
        failure: eval
            .bad_value
            .as_ref()
            .or(eval.set_failure.as_ref())
            .map(|(code, _)| *code)
            .or(artifact_failed.then_some(crate::artifacts::MISSING)),
    };
    Ok(Ran {
        record,
        end,
        exported,
        actuals,
        parsed: values,
    })
}

/// How one parser of a step ended.
struct ParserDone {
    /// Its values or error; `None` when it did not run (D42).
    result: Option<Result<Values, ParserError>>,
    /// A parser script's final text (unredacted, redacted when recorded).
    text: Option<String>,
    /// A parser script's rc.
    rc: Option<i32>,
    /// A parser script's stored stderr.
    stderr: Option<ordo_model::record::OutputSummary>,
    /// Whether the human cancelled while it ran.
    cancelled: bool,
    /// It did not run, for the terminal that it reads was not followed (D193).
    unresolved: bool,
}

impl ParserDone {
    fn ran(result: Result<Values, ParserError>) -> ParserDone {
        ParserDone {
            result: Some(result),
            text: None,
            rc: None,
            stderr: None,
            cancelled: false,
            unresolved: false,
        }
    }

    fn unresolved() -> ParserDone {
        ParserDone {
            unresolved: true,
            ..ParserDone::not_run()
        }
    }

    fn not_run() -> ParserDone {
        ParserDone {
            result: None,
            text: None,
            rc: None,
            stderr: None,
            cancelled: false,
            unresolved: false,
        }
    }
}

/// Runs the `k`-th parser script of a step through the step's executor, on pipes, never in a
/// PTY (spec 10.7, D45): stdout is held in memory only and parsed; stderr is stored, redacted,
/// in `parser-<k>.err.raw`; a non-zero rc, a timeout, a failed hand-off or spawn is a parser
/// error, and so is a stream that stays open: its gates decide on all of its stdout (D147). Returns
/// the rules, with this script's redaction counts added.
fn run_parser_script(
    job: &Job,
    p: &ParserSpec,
    k: u32,
    text: String,
    dir: &std::path::Path,
    rules: Rules,
    human: &mut dyn Human,
) -> Result<(ParserDone, Rules), Fail> {
    let timeout = step_timeout(p.timeout.as_deref())?;
    let spec = spec_with(job, text.clone(), timeout, Some(k));
    let mut streams = StepStreams::parser(dir, k, rules).map_err(internal("parser streams"))?;
    let mut control = StepControl::new(human, job.run_id, false);
    let run = run_step(&spec, &mut streams, &mut control);
    let result = match (&run.end, &run.left_open) {
        (End::Exited, Some(what)) if run.rc == Some(0) => Err(ParserError(format!(
            "{STREAM_LEFT_OPEN}: {}: {what}",
            p.parser.as_str()
        ))),
        (End::Exited, None) if run.rc == Some(0) => {
            parsers::run_script_parser(p.parser, streams.stdout())
        }
        (End::Exited, _) => Err(ParserError(format!(
            "the parser script exited with {}",
            run.rc.map_or("no code".into(), |c| c.to_string())
        ))),
        (End::Timeout, _) => Err(ParserError("the parser script timed out".into())),
        (End::Cancelled, _) => Err(ParserError("the parser script was cancelled".into())),
        (End::Handoff(m), _) => Err(ParserError(format!("hand-off: {m}"))),
        (End::Spawn(m), _) => Err(ParserError(format!("spawn: {m}"))),
    };
    let stderr = streams.outputs().err;
    let done = ParserDone {
        result: Some(result),
        text: Some(text),
        rc: run.rc,
        stderr: Some(stderr),
        cancelled: run.end == End::Cancelled,
        unresolved: false,
    };
    Ok((done, streams.into_rules()))
}

/// A gate's record (redacted actual and resolved operand); a failed gate is added to `failed`
/// with whether the human may waive it (D41).
fn gate_record(
    o: &GateOutcome,
    spec: &GateSpec,
    source: &str,
    rules: &mut Rules,
    failed: &mut Vec<FailedGate>,
) -> GateRecord {
    let pass = o.passed();
    if !pass {
        failed.push(FailedGate {
            name: spec.name.clone(),
            waivable: spec.is_waivable() && waivable_reason(o.reason),
        });
    }
    GateRecord {
        name: spec.name.clone(),
        source: source.to_owned(),
        declared: o.declared.clone(),
        resolved: o.resolved.as_ref().and_then(|r| redact_spec(r, rules)),
        actual: o.actual.as_ref().map(|a| redact_value(a, rules)),
        result: if pass {
            GateResult::Pass
        } else {
            GateResult::Fail
        },
        reason: o.reason.map(|r| r.code().to_owned()),
        line: o.line,
        input_waived: false,
        waiver: None,
    }
}

/// A parser value as the record keeps it: text through the redaction rules, a set element by
/// element (D78).
pub fn redact_value(v: &ParsedValue, rules: &mut Rules) -> ParsedValue {
    match v {
        ParsedValue::Text(t) => ParsedValue::Text(rules.value(t)),
        ParsedValue::Set(s) => ParsedValue::Set(s.iter().map(|e| rules.value(e)).collect()),
    }
}

/// A resolved operand as the record keeps it: every string operand through the redaction
/// rules, like the actual value (section 10.4). `None` when it cannot be rebuilt.
fn redact_spec(spec: &GateSpec, rules: &mut Rules) -> Option<GateSpec> {
    fn walk(v: &mut Value, rules: &mut Rules) {
        match v {
            Value::String(s) => *s = rules.value(s),
            Value::Array(items) => items.iter_mut().for_each(|i| walk(i, rules)),
            Value::Object(map) => map.values_mut().for_each(|i| walk(i, rules)),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(spec).ok()?;
    if let Some(map) = value.as_object_mut() {
        for (_, operand) in map.iter_mut().filter(|(k, _)| k.as_str() != "name") {
            walk(operand, rules);
        }
    }
    serde_json::from_value(value).ok()
}

/// The record of a step that ended before anything was spawned (`cause`: the step-started
/// event could not be written, or the text could not be filled): its text redacted, no
/// process fields filled in.
pub fn unspawned(
    job: &Job,
    config: &ProjectConfig,
    cause: Cause,
    detail: &str,
    human: &mut dyn Sink,
) -> Result<Ran, Fail> {
    let mut rules = redact_rules(config)?;
    // The record and the screen get the same text (D139).
    let detail = rules.value(detail);
    let record = StepRecord {
        n: job.n,
        stage: job.stage.clone(),
        id: job.id.clone(),
        step_type: StepType::Run,
        executor: None,
        handoff: None,
        handoff_sha256: None,
        handoff_encoding: None,
        io: None,
        text: rules.value(&job.text),
        started: None,
        ended: None,
        rc_expected: job.rc_expected,
        rc: None,
        killed: None,
        outcome: None,
        reason: None,
        locks: Vec::new(),
        normaliser: None,
        no_gates: job.no_gates.clone(),
        gates: Vec::new(),
        parsed: BTreeMap::new(),
        parsers: Vec::new(),
        infos: Vec::new(),
        vars: Vec::new(),
        warnings: vec![Warning {
            code: cause_code(cause).into(),
            detail: detail.clone(),
        }],
        redactions: rules.counts().clone(),
        lossy_chars: None,
        artifacts: Vec::new(),
        output: None,
    };
    note!(
        human,
        "ordo: step {}: {}: {detail}",
        job.id,
        cause_code(cause)
    );
    Ok(Ran {
        record,
        end: StepEnd {
            cause,
            remote: job.executor.target == Target::Remote,
            rc_ok: false,
            failed: Vec::new(),
            failure: None,
        },
        exported: Vec::new(),
        actuals: BTreeMap::new(),
        parsed: Values::new(),
    })
}

/// D41: only failures where a value was present are offered for a waiver.
fn waivable_reason(reason: Option<ordo_gate::compare::Reason>) -> bool {
    use ordo_gate::compare::Reason;
    matches!(
        reason,
        Some(Reason::Mismatch | Reason::NotAnInt | Reason::NotATime)
    )
}

fn block_job<'a>(
    p: &'a Prepared,
    locks: Vec<String>,
    refs: &'a dyn Resolve,
) -> Result<Job<'a>, Fail> {
    Ok(Job {
        n: 1,
        stage: None,
        id: STEP_ID.into(),
        name: &p.name,
        executor: &p.executor,
        program: p.program.clone(),
        run_id: &p.run_id,
        text: p.text.clone(),
        nonce: p.nonce.clone(),
        tty: p.block.tty,
        timeout: step_timeout(p.block.timeout.as_deref())?,
        rc_expected: p.block.rc,
        gates: &p.block.gates,
        parsers: &p.block.parsers,
        parser_texts: vec![None; p.block.parsers.len()],
        changed_tasks: p
            .block
            .parsers
            .iter()
            .flat_map(|x| &x.gates)
            .chain(&p.block.gates)
            .any(names_changed_tasks),
        sets: None,
        no_gates: p.block.no_gates.clone(),
        refs,
        locks,
        artifacts: None,
    })
}

/// Whether a gate is on, or references, `ansible.changed_tasks` of its own step.
fn names_changed_tasks(g: &GateSpec) -> bool {
    g.name == "ansible.changed_tasks"
        || ordo_gate::refs::paths(g)
            .iter()
            .any(|p| p == "self.parsed.ansible.changed_tasks")
}

/// A step's timeout. One that does not parse is an internal error, never "no timeout" (the
/// load checks refuse it first).
pub fn step_timeout(text: Option<&str>) -> Result<Option<std::time::Duration>, Fail> {
    text.map(|t| {
        parse_duration(t).map_err(|e| {
            Fail::new(
                Exit::Internal,
                format!("timeout {t:?} does not parse at run time: {e}"),
            )
        })
    })
    .transpose()
}

fn cause_code(c: Cause) -> &'static str {
    match c {
        Cause::Handoff => "handoff",
        Cause::Spawn => "spawn",
        Cause::Preamble => "preamble-failed",
        Cause::Journal => "journal-failed",
        Cause::Artifact => "artifact-missing",
        _ => "step",
    }
}

/// tty steps: the program owns Ctrl-C (raw mode sends it to the PTY); the operator cancels with
/// Ctrl-] through the passthrough (D24); the timeout stays.
struct NoCancel;

impl Control for NoCancel {
    fn cancel_requested(&mut self) -> bool {
        false
    }
    fn now(&self) -> String {
        now()
    }
}

/// Prints a step's gate table.
pub fn print_gates(record: &StepRecord, human: &mut dyn Sink) {
    if record.gates.is_empty() {
        return;
    }
    say!(
        human,
        "{:<24} {:<28} {:<24} result",
        "gate",
        "expected",
        "actual"
    );
    for g in &record.gates {
        let expected = serde_json::to_value(&g.declared)
            .ok()
            .and_then(|mut v| {
                let o = v.as_object_mut()?;
                o.remove("name");
                o.remove("waivable");
                Some(Value::Object(o.clone()).to_string())
            })
            .unwrap_or_default();
        let result = match g.result {
            GateResult::Pass => "pass".to_owned(),
            GateResult::Fail => format!("FAIL ({})", g.reason.as_deref().unwrap_or("?")),
            GateResult::Waived => "waived".to_owned(),
        };
        say!(
            human,
            "{:<24} {:<28} {:<24} {result}",
            g.name,
            expected,
            g.actual
                .as_ref()
                .map_or("-".to_owned(), |a| field(&a.to_string()))
        );
    }
}

/// Runs an approved block: journal, locks, tree re-check, the step, gates and waivers, then the record.
pub fn execute(
    project: &Project,
    store: &ProjectStore,
    sub: &str,
    p: Prepared,
    table: &Admission,
    human: &mut dyn Human,
) -> CmdResult {
    human.phase(Phase::Run);
    let config = &project.config;
    let start = Instant::now();
    let created_at = now();
    store.create_run(&p.run_id).map_err(internal("run"))?;
    let journal =
        |ev: &str, fields: Value| store.append_event(&p.run_id, &event(ev, start, fields));
    journal("created", created_fields(&p, sub)).map_err(internal("journal"))?;
    // D85: the approved document is history for crash recovery, for every run kind.
    store
        .write_approval(&p.run_id, p.doc.as_bytes())
        .map_err(internal("approval.json"))?;
    let by = operator();
    journal("approved", json!({ "sha256": p.doc_sha256, "by": by }))
        .map_err(internal("journal"))?;
    let _ = store.finish_take(sub);
    let mut approvals = vec![Approval {
        what: "run".into(),
        by: by.clone(),
        at: now(),
        sha256: p.doc_sha256.clone(),
        lints: p.lints.clone(),
        note: None,
    }];
    let mut locks: Vec<String> = p.block.locks.clone();
    locks.extend(p.executor.locks.iter().cloned());
    locks.sort();
    locks.dedup();
    let mut engine = if p.block.tty && human.shares_terminal() {
        BlockRun::sharing_terminal()
    } else {
        BlockRun::new()
    };
    let mut held: Option<Locks> = None;
    let mut blocked = None;
    // A block has no pipeline locks, so it is never refused by the lock order (D103).
    let entered = table.enter(Claim::new(&p.run_id, &[], []));
    let mut ran: Option<Ran> = None;
    let mut started_at = None;
    let mut blackout = None;
    let mut overridden = crate::blackout::Overridden::default();
    let mut actions: VecDeque<Action> = engine.input(Input::Approved).map_err(engine_fail)?.into();
    let mut ended: Option<(RunState, Option<&'static str>)> = None;
    // D84: the run directory is created after approval, before the step; without it the run
    // fails and nothing runs.
    if let Err((reason, message)) =
        crate::artifacts::create_dirs(std::iter::once(&p.executor), &p.run_id)
    {
        note!(human, "ordo: {message}");
        actions.clear();
        ended = Some((RunState::Failed, Some(reason)));
    }
    while let Some(action) = actions.pop_front() {
        let input = match action {
            Action::AcquireLocks => match Locks::acquire(store.dir(), &locks) {
                Ok(h) => {
                    held = Some(h);
                    table.took(&p.run_id, &locks);
                    let _ = journal("lock-acquired", json!({ "locks": locks }));
                    Some(Input::LocksAcquired)
                }
                Err(LockError::Busy(lock)) => {
                    let why = Blocked::lock(store, table, lock);
                    let holder = why.name();
                    blocked = Some(why);
                    Some(Input::LocksBusy { holder })
                }
                Err(e) => Some(lock_failed(&e, &journal, human)),
            },
            Action::WaitForLocks { holder } => {
                let why = blocked
                    .take()
                    .unwrap_or_else(|| Blocked::lock(store, table, holder));
                let mut attempt = || match Locks::acquire(store.dir(), &locks) {
                    Ok(h) => {
                        held = Some(h);
                        table.took(&p.run_id, &locks);
                        let _ = journal("lock-acquired", json!({ "locks": locks }));
                        Ok(None)
                    }
                    Err(LockError::Busy(lock)) => Ok(Some(Blocked::lock(store, table, lock))),
                    Err(e) => Err(e),
                };
                Some(wait_for_locks(
                    &p.run_id,
                    why,
                    &journal,
                    &mut attempt,
                    human,
                ))
            }
            Action::CheckBlackout => {
                // D88: blocks are checked like any run step.
                let hit = crate::blackout::check(config, &locks, None)
                    .filter(|h| !overridden.covers(0, h));
                let until = hit.as_ref().map(|h| h.until.to_string());
                blackout = hit;
                Some(match until {
                    Some(until) => Input::BlackoutBlocked { until },
                    None => Input::BlackoutClear,
                })
            }
            Action::WaitForBlackout { .. } => {
                let w = crate::blackout::Waiting {
                    what: format!("override:{STEP_ID}"),
                    locks: &locks,
                    expected: None,
                    by: &by,
                };
                match blackout.take() {
                    Some(mut hit) => {
                        let given = approvals.len();
                        let input = crate::blackout::wait(
                            config,
                            &w,
                            &mut hit,
                            &p.run_id,
                            &mut approvals,
                            &journal,
                            human,
                        );
                        if approvals.len() > given {
                            overridden.note(0, hit);
                        }
                        Some(input)
                    }
                    None => Some(Input::BlackoutClear),
                }
            }
            Action::CheckTrees => {
                started_at = Some(now());
                let changed = p.checked.recheck(config, &config.policy.adhoc, None).0;
                let _ = journal("tree-checked", json!({ "changed": changed }));
                Some(Input::TreesChecked { changed })
            }
            Action::AwaitTerminal => Some(wait_for_terminal(&p.run_id, STEP_ID, &journal, human)),
            Action::ReleaseTerminal => {
                human.release_terminal();
                None
            }
            Action::StartStep => {
                let job = block_job(&p, locks.clone(), &NoRefs)?;
                // The event is written before the spawn; without it nothing is spawned (12.1).
                let r = match journal("step-started", json!({ "n": 1 })) {
                    Ok(()) => run_job(&job, config, store, human)?,
                    Err(e) => unspawned(&job, config, Cause::Journal, &e.to_string(), human)?,
                };
                let end = r.end.clone();
                print_gates(&r.record, human);
                ran = Some(r);
                Some(Input::StepEnded(end))
            }
            Action::KillStep => None,
            Action::AskWaiver { gates } => {
                let mut answers = ask_waivers(
                    &gates,
                    &p.run_id,
                    STEP_ID,
                    ran.as_mut(),
                    &mut approvals,
                    &by,
                    &journal,
                    human,
                );
                let last = answers.pop();
                for answer in answers {
                    actions.extend(engine.input(answer).map_err(engine_fail)?);
                }
                last
            }
            Action::AcquireStepLocks
            | Action::ReleaseStepLocks
            | Action::AskApproval
            | Action::CheckTreesSinceOffer
            | Action::AskFinally { .. } => {
                return Err(Fail::new(
                    Exit::Internal,
                    format!("engine-unexpected: {action:?} in a block run"),
                ));
            }
            Action::ReleaseLocks => {
                if let Some(held) = held.take() {
                    held.release();
                }
                table.released(&p.run_id, &locks);
                let _ = journal("lock-released", json!({ "locks": locks }));
                None
            }
            Action::End { state, reason } => {
                ended = Some((state, reason));
                None
            }
        };
        if let Some(input) = input {
            actions.extend(engine.input(input).map_err(engine_fail)?);
        }
    }
    if let Some(held) = held {
        held.release();
    }
    entered.leave();
    let (state, reason) = ended.unwrap_or((RunState::Failed, Some("engine")));
    let outcome = engine.step_outcome();
    let mut steps = Vec::new();
    if let Some(mut r) = ran {
        r.record.outcome = outcome;
        r.record.reason = engine.step_reason().map(str::to_owned);
        if outcome == Some(StepOutcome::Waived) {
            for g in &mut r.record.gates {
                if g.waiver.is_some() {
                    g.result = GateResult::Waived;
                }
            }
        }
        // D91: a failed write is a recorded warning, never dropped; the step counts as in flight.
        let ended = journal(
            "step-ended",
            json!({ "n": 1, "id": STEP_ID, "outcome": outcome.map(StepOutcome::as_str), "rc": r.record.rc, "reason": r.record.reason, "vars": [] }),
        );
        if let Err(e) = ended {
            r.record.warnings.push(Warning {
                code: "journal-failed".into(),
                detail: format!("step-ended: {e}"),
            });
        }
        steps.push(r.record);
    }
    let record = RunRecord {
        record_schema: runs::RECORD_SCHEMA,
        ordo_version: env!("CARGO_PKG_VERSION").into(),
        run: p.run_id.clone(),
        project: config.id.clone(),
        kind: RunKind::Block,
        title: p.block.title.clone(),
        state,
        reason: reason.map(str::to_owned),
        release_required: p.release_required,
        created: created_at,
        started: started_at,
        ended: Some(now()),
        duration_ms: u64::try_from(start.elapsed().as_millis()).ok(),
        definition: definition(project, &p),
        trees: p.trees.clone(),
        approvals,
        inputs: BTreeMap::new(),
        executors: BTreeMap::from([(p.name.clone(), p.check.record(&p.snapshot_sha256))]),
        steps,
        finally: Vec::new(),
        tzdb: Some(crate::blackout::tzdb()),
        choices: Vec::new(),
        obligations: ObligationsRecord::default(),
        cancel: human.cancel_of(&p.run_id).map(|c| c.record),
        refresh: None,
        probe: None,
        choices_run: None,
        release: None,
    };
    store.write_record(&record).map_err(internal("record"))?;
    journal(
        "ended",
        json!({ "state": runs::state_name(state), "reason": reason, "outcome": outcome.map(StepOutcome::as_str) }),
    )
    .map_err(internal("journal"))?;
    say!(
        human,
        "{}: {}{}",
        p.run_id,
        runs::state_name(state),
        reason.map(|r| format!(" ({r})")).unwrap_or_default()
    );
    if p.release_required {
        say!(
            human,
            "the agent sees output after `ordo release {}`",
            p.run_id
        );
    }
    Ok(exit_for(state, outcome.map(StepOutcome::as_str), reason))
}

fn definition(project: &Project, p: &Prepared) -> Definition {
    let (git_ref, commit, blobs) = match &project.source {
        Source::Worktree => (None, None, BTreeMap::new()),
        Source::Ref {
            name,
            commit,
            blobs,
        } => (Some(name.clone()), Some(commit.clone()), blobs.clone()),
    };
    Definition {
        source: DefinitionSource::Submission,
        git_ref,
        commit,
        blobs,
        submission_sha256: Some(p.submission_sha256.clone()),
        submitted_by: p.block.submitted_by.clone(),
        context: p.block.context.clone(),
        recovers: None,
    }
}

pub fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
    Fail::new(Exit::Internal, e.to_string())
}

/// Why a run waits for locks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// A lock is busy; the run that holds it, when one is known (O13).
    Lock {
        /// The lock.
        lock: String,
        /// Its holder.
        holder: Holder,
    },
    /// Starting could deadlock with these runs (D103).
    Order(Vec<String>),
}

/// Who holds a busy lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    /// A run of this operator client.
    Run(String),
    /// Nobody this client knows, but this run's journal took the lock and never released it.
    Journal(String),
    /// Nobody known.
    Unknown,
}

impl Blocked {
    /// The wait for `lock`, with its holder from the client's table, else from the journals.
    pub fn lock(store: &ProjectStore, table: &Admission, lock: String) -> Blocked {
        let holder = match table.holder(&lock) {
            Some(run) => Holder::Run(run),
            None => {
                ordo_store::view::last_taker(store, &lock).map_or(Holder::Unknown, Holder::Journal)
            }
        };
        Blocked::Lock { lock, holder }
    }

    /// The name the engine passes on.
    pub fn name(&self) -> String {
        match self {
            Blocked::Lock { lock, .. } => lock.clone(),
            Blocked::Order(runs) => runs.join(", "),
        }
    }

    /// What the engine gets.
    pub fn input(&self) -> Input {
        match self {
            Blocked::Lock { .. } => Input::LocksBusy {
                holder: self.name(),
            },
            Blocked::Order(_) => Input::LockOrder { runs: self.name() },
        }
    }

    /// What the journal says.
    pub fn fields(&self) -> Value {
        match self {
            Blocked::Lock { lock, holder } => {
                let holder = match holder {
                    Holder::Run(run) | Holder::Journal(run) => Some(run),
                    Holder::Unknown => None,
                };
                json!({ "lock": lock, "holder": holder })
            }
            Blocked::Order(runs) => json!({ "reason": "lock-order", "runs": runs }),
        }
    }

    /// Why, for a human.
    pub fn why(&self) -> String {
        match self {
            Blocked::Lock { lock, holder } => match holder {
                Holder::Run(run) => format!("lock {lock} is held by run {run}"),
                Holder::Journal(run) => {
                    format!("lock {lock} is held; run {run} took it last and never released it")
                }
                Holder::Unknown => format!("lock {lock} is held, by no run ordo knows of"),
            },
            Blocked::Order(runs) => format!(
                "starting now could deadlock with {} (lock order)",
                runs.join(", ")
            ),
        }
    }

    fn line(&self) -> String {
        format!("blocked: {}; waiting (Ctrl-C to cancel)", self.why())
    }
}

/// One try to take locks: taken, or why not.
pub type Attempt = Result<Option<Blocked>, LockError>;

/// A lock could not be tried: shown and journaled; the run fails with a reason of its own
/// (`lock-failed`), never as a cancel nobody asked for.
pub fn lock_failed(
    e: &LockError,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    human: &mut dyn Human,
) -> Input {
    let _ = journal(LOCK_FAILED, json!({ "error": e.to_string() }));
    note!(human, "ordo: {}", field(&e.to_string()));
    Input::LocksFailed
}

/// Waits until the human gives the run the terminal for tty step `step`, or cancels (D104).
/// Nothing of the step exists meanwhile. A cancel wins over a terminal given at the same time.
pub fn wait_for_terminal(
    run: &str,
    step: &str,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    human: &mut dyn Human,
) -> Input {
    let _ = journal("waiting", json!({ "next": format!("terminal {step}") }));
    say!(human, "step {step} waits for the terminal");
    human.phase(Phase::Terminal { id: step.into() });
    let input = loop {
        if human.cancel_request(run) || wants_cancel(human, run, "cancel the run? [y/N] ") {
            human.release_terminal();
            break Input::Cancel;
        }
        if human.has_terminal() {
            let _ = journal("terminal-granted", json!({ "id": step }));
            break Input::TerminalGranted;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    human.phase(Phase::Run);
    input
}

/// Waits until `attempt` takes the locks, or the human cancels. Why it waits is shown and
/// journaled at first and whenever it changes.
pub fn wait_for_locks(
    run: &str,
    first: Blocked,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    attempt: &mut dyn FnMut() -> Attempt,
    human: &mut dyn Human,
) -> Input {
    let mut why = first;
    loop {
        let _ = journal("blocked", why.fields());
        say!(human, "{}", why.line());
        why = loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if human.cancel_request(run) {
                return Input::Cancel;
            }
            if wants_cancel(human, run, "cancel the run? [y/N] ") {
                return Input::Cancel;
            }
            match attempt() {
                Ok(None) => return Input::LocksAcquired,
                Ok(Some(now)) if now == why => {}
                Ok(Some(now)) => break now,
                Err(e) => return lock_failed(&e, journal, human),
            }
        };
    }
}

/// Asks for a note per failed waivable gate, in order, until one is not waived: the answers
/// are `Waived` for each gate waived, then `WaiverDeclined` or `Cancel` when the human stops.
#[allow(clippy::too_many_arguments)]
pub fn ask_waivers(
    gates: &[String],
    run: &str,
    step: &str,
    mut ran: Option<&mut Ran>,
    approvals: &mut Vec<Approval>,
    by: &str,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    human: &mut dyn Human,
) -> Vec<Input> {
    let mut answers = Vec::new();
    for gate in gates {
        let _ = journal("waiting", json!({ "next": format!("waiver {step}") }));
        let at_step = if step == STEP_ID {
            String::new()
        } else {
            format!("{step}: ")
        };
        let prompt = format!(
            "{at_step}gate {gate} failed and is waivable; note to waive it (empty: do not waive): "
        );
        let note = match human::note(human, &Subject::run(run), &prompt) {
            Note::Text(note) => note,
            Note::Interrupt => {
                human.cancelled(run);
                answers.push(Input::Cancel);
                return answers;
            }
            _ => {
                answers.push(Input::WaiverDeclined);
                return answers;
            }
        };
        let at = now();
        if let Some(r) = ran.as_deref_mut()
            && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
        {
            g.waiver = Some(Waiver {
                note: note.clone(),
                by: by.into(),
                at: at.clone(),
            });
        }
        approvals.push(Approval {
            what: format!("waiver:{step}/{gate}"),
            by: by.into(),
            at,
            sha256: String::new(),
            lints: Vec::new(),
            note: None,
        });
        let _ = journal("waived", json!({ "step": step, "gate": gate }));
        answers.push(Input::Waived { gate: gate.clone() });
    }
    if answers.is_empty() {
        answers.push(Input::WaiverDeclined);
    }
    answers
}

#[cfg(test)]
mod tests {
    use ordo_model::project::Redact;

    use super::*;

    #[test]
    fn a_redaction_rule_that_does_not_compile_is_an_error_naming_it() {
        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
        let mut config = ordo_config::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
        config.policy.redact.push(Redact {
            name: "token".into(),
            pattern: "tok-[a-z]+".into(),
        });
        assert!(redact_rules(&config).is_ok());
        config.policy.redact.push(Redact {
            name: "broken".into(),
            pattern: "(unclosed".into(),
        });
        let Err(fail) = redact_rules(&config) else {
            panic!("a broken rule compiled");
        };
        assert_eq!(fail.exit, Exit::Invalid);
        assert!(
            fail.message.contains("policy.redact.broken"),
            "{}",
            fail.message
        );
    }

    /// Notes what it is shown.
    #[derive(Default)]
    struct Shown(String);

    impl Sink for Shown {
        fn script(&mut self, script: &crate::human::ScriptText<'_>) {
            self.out(&script.shown());
        }

        fn out(&mut self, text: &str) {
            self.0.push_str(text);
        }
        fn err(&mut self, text: &str) {
            self.0.push_str(text);
        }
    }

    impl Human for Shown {
        fn ask(&mut self, q: &human::Question, _: &mut dyn FnMut() -> bool) -> human::Answer {
            q.answer(human::Line::Eof)
        }
        fn interrupted(&mut self) -> Interrupt {
            Interrupt::No
        }
        fn live(&mut self, _: Stream, _: &str) {}
        fn enter_passthrough(&mut self, _: &str) {}
        fn leave_passthrough(&mut self, _: Option<i32>) {}
        fn write_passthrough(&mut self, _: &[u8]) {}
        fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn a_lock_wait_names_the_holder_and_tells_every_change_once_o13() {
        let lock = |holder| Blocked::Lock {
            lock: "host:a".into(),
            holder,
        };
        let mut later = vec![
            Ok(None),
            Ok(Some(lock(Holder::Run("r-2".into())))),
            Ok(Some(Blocked::Order(vec!["r-1".into(), "r-3".into()]))),
            Ok(Some(Blocked::Order(vec!["r-1".into(), "r-3".into()]))),
        ];
        let events = std::cell::RefCell::new(Vec::new());
        let journal = |ev: &str, fields: Value| {
            events.borrow_mut().push((ev.to_owned(), fields));
            Ok(())
        };
        let mut human = Shown::default();
        let input = wait_for_locks(
            "r-9",
            Blocked::Order(vec!["r-1".into()]),
            &journal,
            &mut || later.pop().unwrap_or(Ok(None)),
            &mut human,
        );
        assert_eq!(input, Input::LocksAcquired);
        let lines: Vec<&str> = human.0.lines().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].contains("could deadlock with r-1 (lock order)"));
        assert!(lines[1].contains("could deadlock with r-1, r-3"));
        assert!(lines[2].contains("lock host:a is held by run r-2"));
        let events = events.into_inner();
        assert_eq!(events[1].1["reason"], "lock-order");
        assert_eq!(events[2].1, json!({ "lock": "host:a", "holder": "r-2" }));
    }

    #[test]
    fn a_lock_error_during_the_wait_is_shown_and_journaled_and_no_cancel() {
        let events = std::cell::RefCell::new(Vec::new());
        let journal = |ev: &str, fields: Value| {
            events.borrow_mut().push((ev.to_owned(), fields));
            Ok(())
        };
        let mut human = Shown::default();
        let input = wait_for_locks(
            "r-9",
            Blocked::Order(vec!["r-1".into()]),
            &journal,
            &mut || {
                Err(LockError::Io {
                    name: "host:a".into(),
                    source: std::io::Error::other("the disk is gone"),
                })
            },
            &mut human,
        );
        assert_eq!(input, Input::LocksFailed);
        assert!(
            human.0.contains("lock host:a: the disk is gone"),
            "{}",
            human.0
        );
        let events = events.into_inner();
        assert_eq!(events[1].0, "lock-failed");
        assert_eq!(events[1].1["error"], "lock host:a: the disk is gone");
    }

    #[test]
    fn a_timeout_that_does_not_parse_is_an_internal_error_never_none() {
        assert_eq!(
            super::step_timeout(Some("90s")).ok().flatten(),
            Some(std::time::Duration::from_secs(90))
        );
        assert_eq!(super::step_timeout(None).ok().flatten(), None);
        let Err(fail) = super::step_timeout(Some("soon")) else {
            panic!("an unparsable timeout became a duration or none");
        };
        assert_eq!(fail.exit, Exit::Internal);
    }

    #[test]
    fn a_resolved_operand_is_redacted_but_the_gate_name_is_not() {
        let rule =
            ordo_exec::redact::Rule::new("tok", "tok-[a-z]+").unwrap_or_else(|e| panic!("{e}"));
        let mut rules = ordo_exec::redact::Rules::new(vec![rule]);
        let spec: ordo_model::gate::GateSpec =
            serde_json::from_str(r#"{"name":"tok-name","eq":"tok-abc","ne":"tok-x"}"#)
                .unwrap_or_else(|e| panic!("{e}"));
        let Some(out) = super::redact_spec(&spec, &mut rules) else {
            panic!("the spec was not rebuilt");
        };
        assert_eq!(out.name, "tok-name");
        assert_eq!(out.eq.as_deref(), Some("[REDACTED:tok]"));
        assert!(
            !serde_json::to_string(&out)
                .unwrap_or_default()
                .contains("tok-abc")
        );
        assert!(
            !serde_json::to_string(&out)
                .unwrap_or_default()
                .contains("tok-x")
        );
    }
}
