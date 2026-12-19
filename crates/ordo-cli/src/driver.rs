//! The run driver (spec 11): prepares the approval document of a taken block, checks its trees,
//! and drives the engine through the run: locks, the tree re-check, the step, gates, waivers,
//! the record. Only the operator client calls it, after the human approved (hard rule 3); the
//! executed text is the in-memory approved copy.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use ordo_config::check::{lints, parse_duration};
use ordo_engine::{Action, BlockRun, Cause, FailedGate, Input, StepEnd};
use ordo_exec::dirty::{self, CopyPlace, Policy};
use ordo_exec::env::{child_env, os_minimum, resolve_program};
use ordo_exec::git::{Git, Global, Place, native};
use ordo_exec::process::{Control, End, StepRun, StepSpec, run_step, sha256_hex};
use ordo_exec::redact::{Rule, Rules};
use ordo_exec::stream::{StepStreams, Stream};
use ordo_model::project::{Executor, FileHandoff, Handoff, ReleaseMode, Target};
use ordo_model::record::{
    Approval, ApprovalLint, Definition, DefinitionSource, ExecutorRecord, GateRecord, GateResult,
    Io, NameValue, ObligationsRecord, RunKind, RunRecord, RunState, StepOutcome, StepRecord,
    StepType, TreeKind, TreeRecord, Waiver, Warning,
};
use ordo_model::{ProjectConfig, Submission};
use ordo_store::ProjectStore;
use ordo_store::locks::{HeldLocks, LockError, acquire_all};
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, event, exit_for, now};
use crate::term::{self, Line, Passthrough, Term};

/// The step id of a block's single step.
pub const STEP_ID: &str = "block";

/// Maps an I/O error to an internal failure naming `what`.
pub fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
    move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
}

/// A tree to check at approval and again at the actual start.
struct Probe {
    git: Git,
    copy: CopyPlace,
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
    run_id: String,
    /// Lint findings shown at approval.
    pub lints: Vec<ApprovalLint>,
    /// The trees as checked at approval.
    pub trees: Vec<TreeRecord>,
    probe: Option<Probe>,
    snapshot_sha256: String,
    submission_sha256: String,
    /// Whether output needs a release before the agent reads it.
    pub release_required: bool,
    /// The approval document's sha256.
    pub doc_sha256: String,
}

/// The `created` event's fields for a taken block.
pub fn created_fields(p: &Prepared, sub: &str) -> Value {
    json!({
        "submission": sub, "kind": "block", "title": p.block.title,
        "submission_sha256": p.submission_sha256, "submitted_by": p.block.submitted_by,
        "context": p.block.context, "release_required": p.release_required,
    })
}

/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
pub fn tree_kind(tree: &TreeRecord) -> &'static str {
    match &tree.error {
        Some(e) if e.contains("filter driver") => "filter",
        Some(_) => dirty::FAILED,
        None => "dirty",
    }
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

fn probe_for(name: &str, e: &Executor, store: &ProjectStore) -> Result<Option<Probe>, Fail> {
    let (Some(workdir), Some(git)) = (&e.workdir, &e.git) else {
        return Ok(None);
    };
    let lookup = |k: &str| var(k);
    let minimum: Vec<(String, String)> = os_minimum(ordo_exec::env::host_os())
        .iter()
        .filter_map(|k| var(k).map(|v| ((*k).to_owned(), v)))
        .collect();
    let probe = match &e.argv_prefix {
        None => {
            let path = var("PATH");
            let ext = var("PATHEXT");
            let program =
                resolve_program(git, path.as_deref(), ext.as_deref()).ok_or_else(|| {
                    Fail::new(
                        Exit::State,
                        format!("executors.{name}: git {git:?} does not resolve"),
                    )
                })?;
            let place = native(&program, child_env(None, &lookup), &store.tmp().join("git"))
                .map_err(internal("git"))?;
            Probe {
                git: Git {
                    place,
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Native(store.tmp()),
            }
        }
        Some(prefix) => {
            let prefix = prefix
                .iter()
                .map(|a| a.replace("{workdir}", workdir))
                .collect();
            Probe {
                git: Git {
                    place: Place::Namespace {
                        prefix,
                        git: git.clone(),
                        env: minimum,
                        user: Vec::new(),
                    },
                    workdir: workdir.clone(),
                    global: Global::Excluded,
                },
                copy: CopyPlace::Namespace,
            }
        }
    };
    Ok(Some(probe))
}

fn check_tree(name: &str, e: &Executor, probe: &Probe, config: &ProjectConfig) -> TreeRecord {
    let policy = Policy {
        mode: config.policy.adhoc.dirty,
        ignore: &config.policy.adhoc.dirty_ignore,
        allowed_filters: &config.policy.git.allowed_filters,
    };
    let c = dirty::check(&probe.git, &policy, &probe.copy);
    TreeRecord {
        executor: name.into(),
        tree: TreeKind::Git,
        workdir: e.workdir.clone(),
        head: c.head,
        dirty: c.error.is_none().then_some(!c.dirty.is_empty()),
        dirty_ignore: config.policy.adhoc.dirty_ignore.clone(),
        filters_ran: c.filters_ran,
        filters_undefined: c.filters_undefined,
        global_config: c.global_config,
        policy: Some(c.outcome),
        error: c
            .error
            .or_else(|| (!c.dirty.is_empty()).then(|| format!("dirty: {}", c.dirty.join(", ")))),
    }
}

/// Builds the approval document of a checked block: the step text with its preamble, the tree checks, the lints and the document hash.
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    block: Submission,
    bytes: &[u8],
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
    let suffix = ordo_store::files::random_hex(2).map_err(internal("random"))?;
    let run_id = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
    let nonce = ordo_store::files::random_hex(16).map_err(internal("random"))?;
    let values = ordo_exec::preamble::Values {
        run_id: run_id.clone(),
        step_id: STEP_ID.into(),
        nonce: nonce.clone(),
        artifacts: None,
        artifact_paths: Vec::new(),
        inputs: Vec::new(),
        vars: Vec::new(),
    };
    let preamble = ordo_exec::preamble::render(executor.dialect, &values, executor.init.as_deref())
        .map_err(|e| Fail::new(Exit::Invalid, e.to_string()))?;
    let text = ordo_exec::preamble::step_text(&preamble, &block.script);
    let probe = probe_for(&name, &executor, store)?;
    let trees = match &probe {
        Some(p) => vec![check_tree(&name, &executor, p, config)],
        None => vec![TreeRecord {
            executor: name.clone(),
            tree: TreeKind::None,
            workdir: None,
            head: None,
            dirty: None,
            dirty_ignore: Vec::new(),
            filters_ran: Vec::new(),
            filters_undefined: Vec::new(),
            global_config: false,
            policy: None,
            error: None,
        }],
    };
    let table =
        serde_json::to_value(&executor).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
    let lints = lints(config, &block.script);
    let release_required = config.policy.release.default == ReleaseMode::Required;
    let submission_sha256 = sha256_hex(bytes);
    let doc = json!({
        "kind": "block",
        "run": run_id,
        "submission": block,
        "submission_sha256": submission_sha256,
        "executor": { "name": name, "table": table, "snapshot_sha256": snapshot_sha256,
                      "verified": false, "program": program },
        "step_text": text,
        "lints": lints,
        "trees": trees,
        "release_required": release_required,
    });
    let doc_sha256 = sha256_hex(doc.to_string().as_bytes());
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
        probe,
        snapshot_sha256,
        submission_sha256,
        release_required,
        doc_sha256,
    })
}

struct StepControl<'a> {
    term: &'a mut Term,
    echo: bool,
}

impl Control for StepControl<'_> {
    fn cancel_requested(&mut self) -> bool {
        if !self.term.interrupted() {
            return false;
        }
        self.term.yes("\r\ncancel the run? [y/N] ")
    }

    fn now(&self) -> String {
        now()
    }

    fn output(&mut self, stream: Stream, bytes: &[u8]) {
        use std::io::Write;
        if !self.echo {
            return;
        }
        let _ = match stream {
            Stream::Err => std::io::stderr().write_all(bytes),
            _ => std::io::stdout().write_all(bytes),
        };
    }
}

struct NoRefs;

impl ordo_gate::compare::Resolve for NoRefs {
    fn resolve(&self, _path: &str) -> Option<String> {
        None
    }
}

/// The step's record as it ran, gates evaluated.
struct Ran {
    record: StepRecord,
    end: StepEnd,
}

fn spec_for(p: &Prepared) -> StepSpec {
    let lookup = |k: &str| var(k);
    let e = &p.executor;
    StepSpec {
        program: p
            .program
            .clone()
            .unwrap_or_else(|| PathBuf::from(&e.program)),
        args: e.args.clone(),
        handoff: e.handoff,
        file: e.file.clone(),
        run_id: p.run_id.clone(),
        step_n: 1,
        env: child_env(e.env.as_ref(), &lookup),
        cwd: e
            .workdir
            .clone()
            .filter(|_| e.argv_prefix.is_none())
            .map(PathBuf::from),
        text: p.text.clone(),
        timeout: p
            .block
            .timeout
            .as_deref()
            .and_then(|t| parse_duration(t).ok()),
    }
}

fn run_the_step(
    p: &Prepared,
    config: &ProjectConfig,
    store: &ProjectStore,
    locks: Vec<String>,
    term: &mut Term,
) -> Result<Ran, Fail> {
    let dir = store.run_dir(&p.run_id).join("steps").join("1");
    let mut streams =
        StepStreams::create(&dir, redact_rules(config)?).map_err(internal("streams"))?;
    let spec = spec_for(p);
    let started = now();
    let (run, io): (StepRun, Io) = if p.block.tty {
        let io = if cfg!(windows) {
            Io::Conpty
        } else {
            Io::UnixPty
        };
        let mut screen = Passthrough::enter(term);
        let run =
            ordo_exec::pty::run_pty_step(&spec, &mut streams, &mut NoCancel, Some(&mut screen));
        drop(screen);
        (run, io)
    } else {
        let mut control = StepControl { term, echo: true };
        (run_step(&spec, &mut streams, &mut control), Io::Pipe)
    };
    let ended = now();
    let normalised = ordo_exec::normalise::normalise(streams.stdout());
    let parsed = ordo_gate::contract::parse(&normalised.lines, &p.nonce);
    let eval = ordo_gate::eval::evaluate(&p.block.gates, p.block.rc, run.rc, &parsed, &NoRefs);
    let mut failed = Vec::new();
    let mut gates = Vec::new();
    for (o, spec) in eval.gates.iter().zip(&p.block.gates) {
        let pass = o.passed();
        if !pass {
            failed.push(FailedGate {
                name: spec.name.clone(),
                waivable: spec.is_waivable(),
            });
        }
        gates.push(GateRecord {
            name: spec.name.clone(),
            source: "contract".into(),
            declared: o.declared.clone(),
            resolved: o.resolved.clone(),
            actual: o.actual.as_deref().map(|a| streams.rules_mut().value(a)),
            result: if pass {
                GateResult::Pass
            } else {
                GateResult::Fail
            },
            reason: o.reason.map(|r| r.code().to_owned()),
            line: o.line,
            input_waived: false,
            waiver: None,
        });
    }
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
        eprintln!("ordo: {m}");
    }
    if let Some((code, name)) = &eval.bad_value {
        warnings.push(Warning {
            code: (*code).into(),
            detail: format!("::set {name}"),
        });
    }
    let text = streams.rules_mut().value(&p.text);
    let record = StepRecord {
        n: 1,
        stage: None,
        id: STEP_ID.into(),
        step_type: StepType::Run,
        executor: p.name.clone(),
        handoff: p.executor.handoff,
        handoff_sha256: run.handoff_sha256.clone(),
        handoff_encoding: match p.executor.handoff {
            Handoff::File => p.executor.file.as_ref().map(FileHandoff::encoding),
            Handoff::Stdin => None,
        },
        io,
        text,
        started: Some(started),
        ended: Some(ended),
        rc_expected: p.block.rc,
        rc: run.rc,
        killed: run.killed,
        outcome: None,
        reason: None,
        locks,
        normaliser: ordo_exec::normalise::VERSION,
        no_gates: p.block.no_gates.clone(),
        gates,
        parsed: BTreeMap::new(),
        infos,
        vars,
        warnings,
        redactions: streams.rules_mut().counts().clone(),
        lossy_chars: normalised.lossy,
        artifacts: Vec::new(),
        output: streams.outputs(),
    };
    let end = StepEnd {
        cause,
        remote: p.executor.target == Target::Remote,
        rc_ok: eval.rc_ok,
        failed,
        bad_value: eval.bad_value.as_ref().map(|(code, _)| *code),
    };
    Ok(Ran { record, end })
}

fn cause_code(c: Cause) -> &'static str {
    match c {
        Cause::Handoff => "handoff",
        Cause::Spawn => "spawn",
        Cause::Preamble => "preamble-failed",
        Cause::Journal => "journal-failed",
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
pub fn print_gates(record: &StepRecord) {
    if record.gates.is_empty() {
        return;
    }
    println!("{:<24} {:<28} {:<24} result", "gate", "expected", "actual");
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
        println!(
            "{:<24} {:<28} {:<24} {result}",
            g.name,
            expected,
            g.actual.as_deref().unwrap_or("-")
        );
    }
}

/// Runs an approved block: journal, locks, tree re-check, the step, gates and waivers, then the record.
pub fn execute(
    project: &Project,
    store: &ProjectStore,
    sub: &str,
    p: Prepared,
    term: &mut Term,
) -> CmdResult {
    let config = &project.config;
    let start = Instant::now();
    let created_at = now();
    store.create_run(&p.run_id).map_err(internal("run"))?;
    let journal =
        |ev: &str, fields: Value| store.append_event(&p.run_id, &event(ev, start, fields));
    journal("created", created_fields(&p, sub)).map_err(internal("journal"))?;
    let by = term::operator();
    journal("approved", json!({ "sha256": p.doc_sha256, "by": by }))
        .map_err(internal("journal"))?;
    let _ = store.finish_take(sub);
    let mut approvals = vec![Approval {
        what: "run".into(),
        by: by.clone(),
        at: now(),
        sha256: p.doc_sha256.clone(),
        lints: p.lints.clone(),
    }];
    let mut locks: Vec<String> = p.block.locks.clone();
    locks.extend(p.executor.locks.iter().cloned());
    locks.sort();
    locks.dedup();
    let mut engine = BlockRun::new();
    let mut held: Option<HeldLocks> = None;
    let mut ran: Option<Ran> = None;
    let mut started_at = None;
    let mut actions: VecDeque<Action> = engine.input(Input::Approved).map_err(engine_fail)?.into();
    let mut ended: Option<(RunState, Option<&'static str>)> = None;
    while let Some(action) = actions.pop_front() {
        let input = match action {
            Action::AcquireLocks => match acquire_all(store.dir(), &locks) {
                Ok(h) => {
                    held = Some(h);
                    let _ = journal("lock-acquired", json!({ "locks": locks }));
                    Some(Input::LocksAcquired)
                }
                Err(LockError::Busy(holder)) => Some(Input::LocksBusy { holder }),
                Err(e) => return Err(Fail::new(Exit::State, e.to_string())),
            },
            Action::WaitForLocks { holder } => {
                let _ = journal("blocked", json!({ "lock": holder }));
                println!(
                    "blocked: lock {holder} is held by another run; waiting (Ctrl-C to cancel)"
                );
                Some(wait_for_locks(store, &locks, &mut held, term))
            }
            Action::CheckTrees => {
                started_at = Some(now());
                let changed = trees_changed(&p, config);
                let _ = journal("tree-checked", json!({ "changed": changed }));
                Some(Input::TreesChecked { changed })
            }
            Action::StartStep => {
                let _ = journal("step-started", json!({ "n": 1 }));
                let r = run_the_step(&p, config, store, locks.clone(), term)?;
                let end = r.end.clone();
                print_gates(&r.record);
                ran = Some(r);
                Some(Input::StepEnded(end))
            }
            Action::KillStep => None,
            Action::AskWaiver { gates } => {
                let mut answers =
                    ask_waivers(&gates, &mut ran, &mut approvals, &by, &journal, term);
                let last = answers.pop();
                for answer in answers {
                    actions.extend(engine.input(answer).map_err(engine_fail)?);
                }
                last
            }
            Action::AcquireStepLocks
            | Action::ReleaseStepLocks
            | Action::AskApproval
            | Action::AskFinally { .. } => {
                return Err(Fail::new(
                    Exit::Internal,
                    format!("engine-unexpected: {action:?} in a block run"),
                ));
            }
            Action::ReleaseLocks => {
                held = None;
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
    drop(held);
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
        let _ = journal(
            "step-ended",
            json!({ "n": 1, "outcome": outcome.map(StepOutcome::as_str), "rc": r.record.rc, "reason": r.record.reason }),
        );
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
        executors: BTreeMap::from([(
            p.name.clone(),
            ExecutorRecord {
                snapshot_sha256: p.snapshot_sha256.clone(),
                verified: false,
            },
        )]),
        steps,
        finally: Vec::new(),
        obligations: ObligationsRecord::default(),
        release: None,
    };
    store.write_record(&record).map_err(internal("record"))?;
    journal(
        "ended",
        json!({ "state": runs::state_name(state), "reason": reason, "outcome": outcome.map(StepOutcome::as_str) }),
    )
    .map_err(internal("journal"))?;
    println!(
        "{}: {}{}",
        p.run_id,
        runs::state_name(state),
        reason.map(|r| format!(" ({r})")).unwrap_or_default()
    );
    if p.release_required {
        println!("the agent sees output after `ordo release {}`", p.run_id);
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
    }
}

fn engine_fail(e: ordo_engine::Unexpected) -> Fail {
    Fail::new(Exit::Internal, e.to_string())
}

fn trees_changed(p: &Prepared, config: &ProjectConfig) -> bool {
    let Some(probe) = &p.probe else {
        return false;
    };
    let now = check_tree(&p.name, &p.executor, probe, config);
    let before = &p.trees[0];
    now.head != before.head || now.dirty != before.dirty || now.error != before.error
}

fn wait_for_locks(
    store: &ProjectStore,
    locks: &[String],
    held: &mut Option<HeldLocks>,
    term: &mut Term,
) -> Input {
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if term.interrupted() && term.yes("cancel the run? [y/N] ") {
            return Input::Cancel;
        }
        match acquire_all(store.dir(), locks) {
            Ok(h) => {
                *held = Some(h);
                return Input::LocksAcquired;
            }
            Err(LockError::Busy(_)) => {}
            Err(_) => return Input::Cancel,
        }
    }
}

/// Asks for a note per failed waivable gate, in order, until one is not waived: the answers
/// are `Waived` for each gate waived, then `WaiverDeclined` or `Cancel` when the human stops.
fn ask_waivers(
    gates: &[String],
    ran: &mut Option<Ran>,
    approvals: &mut Vec<Approval>,
    by: &str,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    term: &mut Term,
) -> Vec<Input> {
    let mut answers = Vec::new();
    for gate in gates {
        let prompt =
            format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
        let note = match term.ask(&prompt) {
            Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
            Line::Interrupt => {
                answers.push(Input::Cancel);
                return answers;
            }
            _ => {
                answers.push(Input::WaiverDeclined);
                return answers;
            }
        };
        let at = now();
        if let Some(r) = ran.as_mut()
            && let Some(g) = r.record.gates.iter_mut().find(|g| &g.name == gate)
        {
            g.waiver = Some(Waiver {
                note: note.clone(),
                by: by.into(),
                at: at.clone(),
            });
        }
        approvals.push(Approval {
            what: format!("waiver:{STEP_ID}/{gate}"),
            by: by.into(),
            at,
            sha256: String::new(),
            lints: Vec::new(),
        });
        let _ = journal("waived", json!({ "gate": gate }));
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

    use super::redact_rules;
    use crate::exit::Exit;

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
}
