//! `ordo approve` in line mode (spec 11, 13.1): crash recovery, the queue, the approval view and
//! its short hash, then the run in this terminal, driven by the engine. Only this command
//! executes, and only after the human typed the hash (hard rule 3); the executed text is the
//! in-memory approved copy.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use ordo_config::check::{BlockError, check_block, lints, parse_duration};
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
    Io, NameValue, ObligationsRecord, PolicyOutcome, RunKind, RunRecord, RunState, StepOutcome,
    StepRecord, StepType, TreeKind, TreeRecord, Waiver, Warning,
};
use ordo_model::{ProjectConfig, Submission};
use ordo_store::ProjectStore;
use ordo_store::locks::{ConsoleLock, HeldLocks, LockError, acquire_all};
use serde_json::{Value, json};

use crate::ctx::{self, Project, Source, var};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, event, exit_for, now};
use crate::term::{self, Line, Passthrough, Term};

const STEP_ID: &str = "block";

fn internal(what: &str) -> impl Fn(std::io::Error) -> Fail + '_ {
    move |e| Fail::new(Exit::Internal, format!("{what}: {e}"))
}

/// `ordo approve [<sub-id>]`.
pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
    if term::agent_context() {
        return Err(Fail::new(
            Exit::AgentContext,
            "approve is an operator command: run it in your own terminal (not through an agent)",
        ));
    }
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true)?;
    if !ordo_store::statedir::locks_observable(&state.facts, &state.resolved) {
        return Err(Fail::new(
            Exit::State,
            "locks do not cross WSL and Windows (D15): run the operator client where the state dir is local",
        ));
    }
    let store = state.store;
    let Some(_console) = ConsoleLock::try_acquire(store.dir()).map_err(internal("console.lock"))?
    else {
        return Err(Fail::new(
            Exit::State,
            "another operator client holds console.lock for this project",
        ));
    };
    ordo_exec::install_interrupts();
    // D27: without the outer job, tty blocks are refused when taken; pipe steps are safe
    // through the suspended spawn.
    let outer = ordo_exec::contain_self().map_err(|e| e.to_string());
    for line in runs::recover(&store, &project.config).map_err(internal("crash recovery"))? {
        eprintln!("ordo: {line}");
    }
    let mut term = Term::start();
    let Some(id) = choose(&store, sub, &mut term)? else {
        return Ok(Exit::Ok);
    };
    ordo_exec::ignore_interrupts(true);
    let bytes = store.take(&id).map_err(|_| {
        Fail::new(
            Exit::NotFound,
            format!("{id} was withdrawn or taken meanwhile"),
        )
    })?;
    let result = take_and_run(&project, &store, &id, &bytes, &outer, &mut term);
    ordo_exec::ignore_interrupts(false);
    result
}

fn choose(
    store: &ProjectStore,
    sub: Option<&str>,
    term: &mut Term,
) -> Result<Option<String>, Fail> {
    let queued = store.queued().map_err(internal("queue"))?;
    if let Some(id) = sub {
        if !queued.iter().any(|q| q == id) {
            return Err(Fail::new(Exit::NotFound, format!("{id} is not queued")));
        }
        return Ok(Some(id.to_owned()));
    }
    if queued.is_empty() {
        println!("the queue is empty");
        return Ok(None);
    }
    for (i, id) in queued.iter().enumerate() {
        let title = store
            .read_queued(id)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["title"].as_str().map(str::to_owned))
            .unwrap_or_default();
        println!("{:>3}  {id}  {title}", i + 1);
    }
    loop {
        match term.ask("number (empty to quit): ") {
            Line::Text(t) if t.trim().is_empty() => return Ok(None),
            Line::Text(t) => {
                let pick = t
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| queued.get(n.wrapping_sub(1)));
                if let Some(id) = pick {
                    return Ok(Some(id.clone()));
                }
            }
            Line::Interrupt | Line::Eof => return Ok(None),
        }
    }
}

/// A tree to check at approval and again at the actual start.
struct Probe {
    git: Git,
    copy: CopyPlace,
}

/// Everything the approval view shows and the run uses, in memory.
struct Prepared {
    block: Submission,
    name: String,
    executor: Executor,
    program: Option<PathBuf>,
    text: String,
    nonce: String,
    run_id: String,
    lints: Vec<ApprovalLint>,
    trees: Vec<TreeRecord>,
    probe: Option<Probe>,
    snapshot_sha256: String,
    submission_sha256: String,
    release_required: bool,
    doc_sha256: String,
}

fn created_fields(p: &Prepared, sub: &str) -> Value {
    json!({
        "submission": sub, "kind": "block", "title": p.block.title,
        "submission_sha256": p.submission_sha256, "submitted_by": p.block.submitted_by,
        "context": p.block.context, "release_required": p.release_required,
    })
}

fn refuse(
    store: &ProjectStore,
    config: &ProjectConfig,
    sub: &str,
    created: Value,
    state: RunState,
    reason: &str,
) -> Result<String, Fail> {
    let suffix = ordo_store::files::random_hex(2).map_err(internal("random"))?;
    let run = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
    store.create_run(&run).map_err(internal("run"))?;
    let start = Instant::now();
    let created = event("created", start, created);
    store
        .append_event(&run, &created)
        .map_err(internal("journal"))?;
    let _ = store.finish_take(sub);
    let ended = json!({ "state": runs::state_name(state), "reason": reason });
    store
        .append_event(&run, &event("ended", start, ended))
        .map_err(internal("journal"))?;
    let record = runs::bare_record(&config.id, &run, &created, state, reason);
    store.write_record(&record).map_err(internal("record"))?;
    Ok(run)
}

fn take_and_run(
    project: &Project,
    store: &ProjectStore,
    sub: &str,
    bytes: &[u8],
    outer: &Result<(), String>,
    term: &mut Term,
) -> CmdResult {
    let config = &project.config;
    let text = String::from_utf8_lossy(bytes).into_owned();
    let checked = ordo_config::submission_from_json(&text)
        .map_err(|e| (Exit::Invalid, runs::INVALID.to_owned(), e.to_string()))
        .and_then(|b| check_block(config, &b).map(|()| b).map_err(take_refusal));
    let block = match checked {
        Ok(b) => b,
        Err((exit, reason, message)) => {
            let created = json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
            let run = refuse(store, config, sub, created, RunState::Rejected, &reason)?;
            return Err(Fail::new(
                exit,
                format!("{sub} ({run}): {reason}: {message}"),
            ));
        }
    };
    if let Err(fail) = redact_rules(config) {
        let created =
            json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
        let run = refuse(
            store,
            config,
            sub,
            created,
            RunState::Rejected,
            runs::INVALID,
        )?;
        return Err(Fail::new(
            fail.exit,
            format!("{sub} ({run}): {}", fail.message),
        ));
    }
    if let Some(message) = tty_refusal(block.tty, outer) {
        let created =
            json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
        let run = refuse(
            store,
            config,
            sub,
            created,
            RunState::Rejected,
            runs::NO_OUTER_JOB,
        )?;
        return Err(Fail::new(
            Exit::State,
            format!("{sub} ({run}): {}: {message}", runs::NO_OUTER_JOB),
        ));
    }
    let prepared = prepare(project, store, block, bytes)?;
    show(&prepared, sub, project);
    let refusal = prepared
        .trees
        .iter()
        .find(|t| t.policy == Some(PolicyOutcome::Refuse));
    if let Some(tree) = refusal {
        let reason = format!("{}{}", runs::POLICY_PREFIX, tree_kind(tree));
        let run = refuse(
            store,
            config,
            sub,
            created_fields(&prepared, sub),
            RunState::Rejected,
            &reason,
        )?;
        return Err(Fail::new(
            Exit::Policy,
            format!("{sub} ({run}): refused by the ad-hoc policy: {reason}"),
        ));
    }
    let prompt = "approve: type the first 8 hex digits of the document sha256, or n to decline: ";
    loop {
        match term.ask(prompt) {
            Line::Text(t) if t.trim() == &prepared.doc_sha256[..8] => break,
            Line::Text(t) if !matches!(t.trim(), "n" | "N" | "no") => {
                println!("that is not the document's hash");
            }
            _ => {
                let created = created_fields(&prepared, sub);
                let run = refuse(store, config, sub, created, RunState::Rejected, "declined")?;
                println!("declined: {run}");
                return Ok(Exit::Rejected);
            }
        }
    }
    execute(project, store, sub, prepared, term)
}

/// Why a block cannot run without the operator client's own job (D27): a tty block needs it,
/// because its PTY child cannot start suspended; `None` when it may run.
fn tty_refusal(tty: bool, outer: &Result<(), String>) -> Option<String> {
    let Err(e) = outer else {
        return None;
    };
    tty.then(|| format!("a tty step needs the operator client's own job object, which failed: {e}"))
}

/// A block the checks refused when it was taken: invalid (exit 10, reason `invalid`) or
/// forbidden (exit 11, reason `policy-forbid`).
fn take_refusal(e: BlockError) -> (Exit, String, String) {
    let message = e.to_string();
    match e {
        BlockError::Invalid(_) => (Exit::Invalid, runs::INVALID.to_owned(), message),
        BlockError::Forbidden(_) => (
            Exit::Policy,
            format!("{}forbid", runs::POLICY_PREFIX),
            message,
        ),
    }
}

/// The kind of a tree's policy refusal: `dirty`, `filter` (a filter driver not allowed) or
/// `dirty-check-failed`; the run's reason is `policy-<kind>`.
fn tree_kind(tree: &TreeRecord) -> &'static str {
    match &tree.error {
        Some(e) if e.contains("filter driver") => "filter",
        Some(_) => dirty::FAILED,
        None => "dirty",
    }
}

/// The project's redaction rules, compiled. A rule that does not compile is an error naming it
/// (exit 10), never dropped: redaction must not fail open. The semantic checks at load refuse
/// such a rule already; this is the second line.
fn redact_rules(config: &ProjectConfig) -> Result<Rules, Fail> {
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

fn prepare(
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

fn show(p: &Prepared, sub: &str, project: &Project) {
    let b = &p.block;
    let rule = "-".repeat(72);
    println!("{rule}\n{sub}: {}", b.title);
    if let Some(c) = &b.context {
        println!("context: {c}");
    }
    if let Some(by) = &b.submitted_by {
        println!("submitted by: {by}");
    }
    let e = &p.executor;
    let program = p.program.as_ref().map_or_else(
        || "DOES NOT RESOLVE".to_owned(),
        |x| x.display().to_string(),
    );
    println!(
        "executor: {} ({:?}, {:?}, {:?}, {:?} hand-off{}) program {program}; unverified (no check in P0)",
        p.name,
        e.dialect,
        e.os,
        e.target,
        e.handoff,
        if b.tty { ", tty" } else { "" }
    );
    if let Source::Ref { name, commit, .. } = &project.source {
        println!("definitions: {name} at {commit}");
    }
    for t in &p.trees {
        match t.tree {
            TreeKind::None => println!("tree: none; only the step text is pinned"),
            TreeKind::Git => println!(
                "tree: {} HEAD {} policy {:?}{}{}",
                t.workdir.as_deref().unwrap_or("?"),
                t.head.as_deref().unwrap_or("?"),
                t.policy.unwrap_or(PolicyOutcome::Refuse),
                t.error
                    .as_deref()
                    .map(|e| format!("; {e}"))
                    .unwrap_or_default(),
                if t.dirty_ignore.is_empty() {
                    String::new()
                } else {
                    format!("; ignoring {:?}", t.dirty_ignore)
                },
            ),
        }
    }
    let mut locks = b.locks.clone();
    locks.extend(e.locks.iter().cloned());
    println!(
        "locks: {}",
        if locks.is_empty() {
            "none".into()
        } else {
            locks.join(", ")
        }
    );
    println!(
        "timeout: {}  rc expected: {}",
        b.timeout.as_deref().unwrap_or("none"),
        b.rc
    );
    for g in &b.gates {
        let spec = serde_json::to_string(g).unwrap_or_default();
        println!(
            "gate: {spec}{}",
            if g.is_waivable() { "  (waivable)" } else { "" }
        );
    }
    if let Some(n) = &b.no_gates {
        println!("no gates: {n}");
    }
    for o in &b.outcomes {
        println!("outcome: when {} -> {}", o.when, o.action);
    }
    for l in &p.lints {
        let at = l
            .line
            .map(|n| format!(" (script line {n})"))
            .unwrap_or_default();
        println!("LINT {}: {}{at}", l.severity.to_uppercase(), l.message);
    }
    println!(
        "release: {}",
        if p.release_required {
            "required before the agent reads output"
        } else {
            "none"
        }
    );
    println!("{rule}\nstep text:\n{rule}");
    print!("{}", p.text);
    println!("{rule}\ndocument sha256: {}", p.doc_sha256);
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

fn print_gates(record: &StepRecord) {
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

fn execute(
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
            Action::AskWaiver { gates } => Some(ask_waivers(
                &gates,
                &mut ran,
                &mut approvals,
                &by,
                &journal,
                term,
            )),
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

fn ask_waivers(
    gates: &[String],
    ran: &mut Option<Ran>,
    approvals: &mut Vec<Approval>,
    by: &str,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    term: &mut Term,
) -> Input {
    let Some(gate) = gates.first() else {
        return Input::WaiverDeclined;
    };
    let prompt =
        format!("gate {gate} failed and is waivable; note to waive it (empty: do not waive): ");
    let note = match term.ask(&prompt) {
        Line::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
        Line::Interrupt => return Input::Cancel,
        _ => return Input::WaiverDeclined,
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
    Input::Waived { gate: gate.clone() }
}

/// `ordo release <run>`: the human releases a record to the agent (spec 12.4).
pub fn release(flag: Option<&std::path::Path>, run: &str) -> CmdResult {
    if term::agent_context() {
        return Err(Fail::new(
            Exit::AgentContext,
            "release is an operator command: run it in your own terminal",
        ));
    }
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true)?;
    let store = state.store;
    let mut record = store
        .read_record(run)
        .map_err(internal("record"))?
        .ok_or_else(|| Fail::new(Exit::NotFound, format!("{run} has no record yet")))?;
    if record.release.is_some() {
        println!("{run} is already released");
        return Ok(Exit::Ok);
    }
    println!(
        "{run}: {} — {}",
        record.title,
        runs::state_name(record.state)
    );
    for s in &record.steps {
        print_gates(s);
    }
    let mut term = Term::start();
    if !term.yes("release the full record (output, gate values, infos) to the agent? [y/N] ") {
        return Ok(Exit::Ok);
    }
    let sha256 =
        runs::release_hash(&record).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let by = term::operator();
    record.release = Some(ordo_model::record::Release {
        by: by.clone(),
        at: now(),
        sha256: sha256.clone(),
    });
    store.write_record(&record).map_err(internal("record"))?;
    let start = Instant::now();
    store
        .append_event(
            run,
            &event("released", start, json!({ "sha256": sha256, "by": by })),
        )
        .map_err(internal("journal"))?;
    println!("released {run}");
    Ok(Exit::Ok)
}

/// `ordo prune`: offers runs past `[retention]` for deletion (spec 12.5); without
/// `[retention]` nothing is offered.
pub fn prune(flag: Option<&std::path::Path>) -> CmdResult {
    if term::agent_context() {
        return Err(Fail::new(
            Exit::AgentContext,
            "prune is an operator command: run it in your own terminal",
        ));
    }
    let project = ctx::load_project(flag)?;
    let Some(retention) = project.config.retention.clone() else {
        println!("no [retention] in the project config: nothing is offered for pruning");
        return Ok(Exit::Ok);
    };
    let state = ctx::state(&project, true)?;
    let store = state.store;
    let runs = store.runs().map_err(internal("runs"))?;
    let now = jiff::Timestamp::now();
    let mut offer = Vec::new();
    let keep_from = runs.len().saturating_sub(retention.keep_min_runs as usize);
    for (i, run) in runs.iter().enumerate() {
        if i >= keep_from {
            continue;
        }
        let Ok(Some(record)) = store.read_record(run) else {
            continue;
        };
        let Ok(ended) = record
            .ended
            .as_deref()
            .unwrap_or_default()
            .parse::<jiff::Timestamp>()
        else {
            continue;
        };
        let days = if record.state == RunState::Failed {
            retention.keep_failed_days
        } else {
            retention.keep_days
        };
        let age = now.duration_since(ended).as_secs() / 86_400;
        if age >= i64::from(days) {
            offer.push(run.clone());
        }
    }
    if offer.is_empty() {
        println!("nothing to prune");
        return Ok(Exit::Ok);
    }
    for r in &offer {
        println!("{r}");
    }
    let mut term = Term::start();
    if !term.yes(&format!("delete these {} runs? [y/N] ", offer.len())) {
        return Ok(Exit::Ok);
    }
    for r in &offer {
        std::fs::remove_dir_all(store.run_dir(r)).map_err(internal(r))?;
    }
    println!("pruned {}", offer.len());
    Ok(Exit::Ok)
}

#[cfg(test)]
mod tests {
    use ordo_model::project::Redact;

    use super::{redact_rules, tty_refusal};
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

    #[test]
    fn without_the_outer_job_only_tty_blocks_are_refused() {
        let failed: Result<(), String> = Err("Access is denied. (os error 5)".into());
        let refused = tty_refusal(true, &failed).unwrap_or_default();
        assert!(refused.contains("os error 5"), "{refused}");
        assert_eq!(tty_refusal(false, &failed), None);
        assert_eq!(tty_refusal(true, &Ok(())), None);
    }
}
