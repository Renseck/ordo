//! `ordo approve` in line mode (spec 11, 13.1): crash recovery, the queue, the approval view and
//! its short hash, then the run in this terminal, driven by the engine. Only this command
//! executes, and only after the human typed the hash (hard rule 3); the executed text is the
//! in-memory approved copy.

use crate::out::{note, put, say};
use ordo_exec::visible::field;
use std::time::Instant;

use ordo_config::check::{BlockError, check_block};
use ordo_exec::process::sha256_hex;
use ordo_model::ProjectConfig;
use ordo_model::record::{PolicyOutcome, RunState};
use ordo_store::ProjectStore;
use ordo_store::locks::ConsoleLock;
use serde_json::{Value, json};

use std::collections::{BTreeMap, BTreeSet};

use ordo_config::inputs::{EMPTY_SET, check_given, collect_pairs, discover, validate};
use ordo_model::pipeline::{InputType, InputValue, Pipeline};

use crate::choices::{FormEnd, PreRun};
use crate::ctx::{self, Project, Source};
use crate::driver::{
    Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules,
};
use crate::echeck::Checks;
use crate::exit::{CmdResult, Exit, Fail};
use crate::pipeline::{self, Origin};
use crate::prun;
use crate::runs::{self, event, now};
use crate::term::{self, Line, Term};
use crate::trees::{print_trees, tree_kind};

/// The operator client's session: the project, the store, `console.lock`, the outer job's
/// result (D27) and the terminal, after crash recovery.
struct Session {
    project: Project,
    store: ProjectStore,
    _console: ConsoleLock,
    outer: Result<(), String>,
    term: Term,
    checks: Checks,
}

fn session(flag: Option<&std::path::Path>, what: &str) -> Result<Session, Fail> {
    if term::agent_context() {
        return Err(Fail::new(
            Exit::AgentContext,
            format!(
                "{what} is an operator command: run it in your own terminal (not through an agent)"
            ),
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
    let Some(console) = ConsoleLock::try_acquire(store.dir()).map_err(internal("console.lock"))?
    else {
        return Err(Fail::new(
            Exit::State,
            "another operator client holds console.lock for this project",
        ));
    };
    ordo_exec::install_interrupts();
    // D27: without the outer job, tty steps are refused when taken; pipe steps are safe
    // through the suspended spawn.
    let outer = ordo_exec::contain_self().map_err(|e| e.to_string());
    for line in runs::recover(&store, &project.config).map_err(internal("crash recovery"))? {
        note!("ordo: {line}");
    }
    let mut term = Term::start();
    // D34: every executor with a check, once per operator-client start.
    let mut checks = Checks::at_start(&project, &store);
    // Spec 11.6 step 3: an interrupted run's finally steps are offered, once.
    crate::rrun::offer_all(&project, &store, &mut term, &mut checks)?;
    Ok(Session {
        project,
        store,
        _console: console,
        outer,
        term,
        checks,
    })
}

/// `ordo approve [<sub-id>]`.
pub fn approve(flag: Option<&std::path::Path>, sub: Option<&str>) -> CmdResult {
    let mut s = session(flag, "approve")?;
    let Some(id) = choose(&s.store, sub, &mut s.term)? else {
        return Ok(Exit::Ok);
    };
    ordo_exec::ignore_interrupts(true);
    let bytes = s.store.take(&id).map_err(|_| {
        Fail::new(
            Exit::NotFound,
            format!("{id} was withdrawn or taken meanwhile"),
        )
    })?;
    // A queued entry that is not UTF-8 is invalid; it is never decoded lossily.
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let created = json!({ "submission": id, "submission_sha256": sha256_hex(&bytes) });
        let config = &s.project.config;
        let run = refuse(
            &s.store,
            config,
            Some(&id),
            created,
            RunState::Rejected,
            runs::INVALID,
        )?;
        ordo_exec::ignore_interrupts(false);
        return Err(Fail::new(
            Exit::Invalid,
            format!(
                "{id} ({run}): {}: the submission is not valid UTF-8",
                runs::INVALID
            ),
        ));
    };
    let result = if ordo_config::submission_kind(text).as_deref() == Some("start") {
        take_start(&mut s.op(), &id, &bytes)
    } else {
        take_and_run(&mut s.op(), &id, &bytes)
    };
    ordo_exec::ignore_interrupts(false);
    result
}

/// `ordo start <pipeline> [--input k=v...]` (D35): the operator starts a pipeline; missing
/// inputs are asked for, then the approval document is shown like `approve`.
pub fn start(flag: Option<&std::path::Path>, id: &str, pairs: &[String]) -> CmdResult {
    let mut s = session(flag, "start")?;
    let invalid = |m: String| Fail::new(Exit::Invalid, m);
    let loaded = s
        .project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Fail::new(Exit::NotFound, format!("pipeline {id} is not defined")))?;
    let given = collect_pairs(&loaded.pipeline, pairs).map_err(invalid)?;
    let tree = ctx::definitions_tree(&s.project)?;
    let choices = discover(&loaded.pipeline, tree.as_ref()).map_err(invalid)?;
    let pending = ordo_config::inputs::pending_commands(&loaded.pipeline, &given);
    let fixed: BTreeSet<String> = pending.keys().cloned().collect();
    let given =
        check_given(&loaded.pipeline, &given, &choices).map_err(|e| invalid(e.join("; ")))?;
    ordo_exec::ignore_interrupts(true);
    let result = start_with(
        &mut s.op(),
        id,
        given,
        &pending,
        fixed,
        &choices,
        Origin::Start,
    );
    ordo_exec::ignore_interrupts(false);
    result
}

/// What a taken run needs of the session.
struct Op<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    outer: &'a Result<(), String>,
    term: &'a mut Term,
    checks: &'a mut Checks,
}

impl Session {
    fn op(&mut self) -> Op<'_> {
        Op {
            project: &self.project,
            store: &self.store,
            outer: &self.outer,
            term: &mut self.term,
            checks: &mut self.checks,
        }
    }
}

/// How a run that has not run a step ends: the run created at take when the pipeline has a
/// choices command (D36), or a new run.
struct Ends<'a> {
    store: &'a ProjectStore,
    config: &'a ProjectConfig,
    sub: Option<String>,
    pre: Option<PreRun>,
}

impl Ends<'_> {
    fn end(&self, created: Value, state: RunState, reason: &str) -> Result<String, Fail> {
        let Some(pre) = &self.pre else {
            return refuse(
                self.store,
                self.config,
                self.sub.as_deref(),
                created,
                state,
                reason,
            );
        };
        pre.end(
            self.store,
            &self.config.id,
            self.sub.as_deref(),
            state,
            reason,
        )?;
        Ok(pre.run_id.clone())
    }
}

#[allow(clippy::too_many_arguments)]
fn start_with(
    s: &mut Op,
    id: &str,
    given: BTreeMap<String, String>,
    pending: &BTreeMap<String, InputValue>,
    fixed: BTreeSet<String>,
    choices: &BTreeMap<String, Vec<String>>,
    origin: Origin,
) -> CmdResult {
    let (project, store) = (s.project, s.store);
    let term = &mut *s.term;
    let config = &project.config;
    let sub = match &origin {
        Origin::Request { sub, .. } => Some(sub.clone()),
        Origin::Start => None,
    };
    let created = json!({ "submission": sub, "kind": "pipeline", "pipeline": id });
    let pipeline = &project.defs.pipelines[id].pipeline;
    let mut ends = Ends {
        store,
        config,
        sub: sub.clone(),
        pre: None,
    };
    // D33: a choices command runs only from definitions that passed the policy.
    if let Some(fail) = crate::choices::needs_ref(project, pipeline) {
        let reason = crate::choices::POLICY_DEFINITIONS;
        let run = ends.end(created, RunState::Rejected, reason)?;
        return Err(Fail::new(
            fail.exit,
            format!("{id} ({run}): {reason}: {}", fail.message),
        ));
    }
    // D36: the run exists from the take, so the commands' results are recorded in it.
    let commands = pipeline
        .inputs
        .keys()
        .any(|n| ordo_config::inputs::is_command(pipeline, n));
    if commands {
        ends.pre = Some(PreRun::create(store, created.clone())?);
    }
    let mut form = Form {
        project,
        store,
        pipeline,
        pending,
        choices,
        checks: &mut *s.checks,
    };
    let inputs = match form.ask(given, ends.pre.as_mut(), term) {
        Ok(inputs) => inputs,
        Err(FormEnd::Declined) => {
            let run = ends.end(created, RunState::Rejected, "declined")?;
            say!("declined: {run}");
            return Ok(Exit::Rejected);
        }
        Err(FormEnd::Invalid(message)) => {
            let run = ends.end(created, RunState::Rejected, runs::INVALID)?;
            return Err(Fail::new(
                Exit::Invalid,
                format!("{id} ({run}): {}: {message}", runs::INVALID),
            ));
        }
        Err(FormEnd::Refused {
            state,
            reason,
            exit,
            message,
        }) => {
            let run = ends.end(created, state, &reason)?;
            return Err(Fail::new(
                exit,
                format!("{id} ({run}): {reason}: {message}"),
            ));
        }
    };
    let tty = pipeline
        .stages
        .iter()
        .flat_map(|st| &st.steps)
        .chain(&pipeline.finally)
        .filter_map(|st| st.as_run())
        .any(|r| r.tty);
    if let Some(message) = tty_refusal(tty, s.outer) {
        let run = ends.end(created, RunState::Rejected, runs::NO_OUTER_JOB)?;
        return Err(Fail::new(
            Exit::State,
            format!("{id} ({run}): {}: {message}", runs::NO_OUTER_JOB),
        ));
    }
    if let Err(fail) = redact_rules(config) {
        let run = ends.end(created, RunState::Rejected, runs::INVALID)?;
        return Err(Fail::new(
            fail.exit,
            format!("{id} ({run}): {}", fail.message),
        ));
    }
    let prepared = pipeline::prepare(
        project,
        store,
        id,
        inputs,
        fixed,
        origin,
        s.checks,
        ends.pre.clone(),
    );
    let prepared = match prepared {
        Ok(p) => p,
        Err(r) => {
            let run = ends.end(created, RunState::Rejected, &r.reason)?;
            return Err(Fail::new(
                r.exit,
                format!("{id} ({run}): {}: {}", r.reason, r.message),
            ));
        }
    };
    pipeline::show(&prepared, project);
    if !ask_hash(term, &prepared.doc_sha256) {
        let run = ends.end(
            prun::created_fields(&prepared),
            RunState::Rejected,
            "declined",
        )?;
        say!("declined: {run}");
        return Ok(Exit::Rejected);
    }
    prun::execute(project, store, &prepared, term)
}

/// Asks for the first 8 hex digits of `sha`; `false` when the human declines.
pub fn ask_hash(term: &mut Term, sha: &str) -> bool {
    let prompt = "approve: type the first 8 hex digits of the document sha256, or n to decline: ";
    loop {
        match term.ask(prompt) {
            Line::Text(t) if t.trim() == &sha[..8] => return true,
            Line::Text(t) if !matches!(t.trim(), "n" | "N" | "no") => {
                say!("that is not the document's hash");
            }
            _ => return false,
        }
    }
}

/// The input form (D35): asks for each input not given, in name order, until the value is
/// valid; `None` when the human quits (empty line at a choice, Ctrl-C or end of input).
/// The input form (D35, D36): what it needs of the session and the request.
struct Form<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    pipeline: &'a Pipeline,
    pending: &'a BTreeMap<String, InputValue>,
    choices: &'a BTreeMap<String, Vec<String>>,
    checks: &'a mut Checks,
}

impl Form<'_> {
    /// Asks for each input not given, in name order, until the value is valid. A choices
    /// command runs first, after its own `y`; a value the agent gave for it is checked against
    /// its output (D35).
    fn ask(
        &mut self,
        mut values: BTreeMap<String, String>,
        mut pre: Option<&mut PreRun>,
        term: &mut Term,
    ) -> Result<BTreeMap<String, String>, FormEnd> {
        for (name, spec) in &self.pipeline.inputs {
            if values.contains_key(name) {
                continue;
            }
            let command = spec.choices.as_ref().and_then(|c| c.command.as_ref());
            let known: Option<Vec<String>> = match (command, pre.as_deref_mut()) {
                (Some(cmd), Some(p)) => {
                    let found = crate::choices::run(
                        self.project,
                        self.store,
                        p,
                        name,
                        cmd,
                        term,
                        self.checks,
                    )?;
                    let found = ordo_config::inputs::checked_choices(name, spec, found)
                        .map_err(FormEnd::Invalid)?;
                    Some(found)
                }
                (Some(_), None) => {
                    return Err(FormEnd::Invalid(format!(
                        "inputs.{name}: no run for its choices command"
                    )));
                }
                (None, _) => self.choices.get(name).cloned(),
            };
            let value = match self.pending.get(name) {
                Some(given) => {
                    validate(name, spec, given, known.as_deref()).map_err(FormEnd::Invalid)?
                }
                None => ask_input(name, spec, known.as_deref(), term).ok_or(FormEnd::Declined)?,
            };
            values.insert(name.clone(), value);
        }
        Ok(values)
    }
}

fn ask_input(
    name: &str,
    spec: &ordo_model::pipeline::InputSpec,
    known: Option<&[String]>,
    term: &mut Term,
) -> Option<String> {
    for (i, c) in known.unwrap_or_default().iter().enumerate() {
        say!("{:>3}  {}", i + 1, field(c));
    }
    let hint = match spec.input_type {
        InputType::Choice if spec.multi => {
            format!("numbers or values, space-separated; {EMPTY_SET} for none")
        }
        InputType::Choice => "number".to_owned(),
        InputType::Bool => "true or false".to_owned(),
        InputType::Int => "an integer".to_owned(),
        InputType::String => format!("matching {}", spec.pattern.as_deref().unwrap_or_default()),
    };
    loop {
        let Line::Text(t) = term.ask(&format!("input {name} ({hint}; empty to quit): ")) else {
            return None;
        };
        let t = t.trim();
        if t.is_empty() {
            return None;
        }
        let pick = |t: &str| match (spec.input_type, known) {
            (InputType::Choice, Some(k)) => t
                .parse::<usize>()
                .ok()
                .and_then(|n| k.get(n.wrapping_sub(1)))
                .cloned()
                .unwrap_or_else(|| t.to_owned()),
            _ => t.to_owned(),
        };
        // D89: a multi answer is a space-separated list; a line holding only `-` is the empty
        // set.
        let value = match (spec.multi, t) {
            (true, EMPTY_SET) => InputValue::List(Vec::new()),
            (true, _) => InputValue::List(t.split_whitespace().map(pick).collect()),
            (false, _) => InputValue::Text(pick(t)),
        };
        match validate(name, spec, &value, known) {
            Ok(v) => return Some(v),
            Err(e) => say!("{e}"),
        }
    }
}

/// A queued start request, taken (section 7.4): checked again against the definitions as they
/// are now; a request that no longer fits ends `rejected`, reason `invalid`, exit 10.
fn take_start(s: &mut Op, sub: &str, bytes: &[u8]) -> CmdResult {
    let (project, store) = (s.project, s.store);
    let config = &project.config;
    let sha256 = sha256_hex(bytes);
    let checked = std::str::from_utf8(bytes)
        .map_err(|_| "the request is not valid UTF-8".to_owned())
        .and_then(|t| ordo_config::start_from_json(t).map_err(|e| e.to_string()))
        .and_then(|r| {
            let loaded = project
                .defs
                .pipelines
                .get(&r.pipeline)
                .ok_or_else(|| format!("pipeline {} is not defined", r.pipeline))?;
            let tree = ctx::definitions_tree(project).map_err(|f| f.message)?;
            let choices = discover(&loaded.pipeline, tree.as_ref())?;
            let given =
                check_given(&loaded.pipeline, &r.inputs, &choices).map_err(|e| e.join("; "))?;
            let pending = ordo_config::inputs::pending_commands(&loaded.pipeline, &r.inputs);
            Ok((r, choices, given, pending))
        });
    let (request, choices, given, pending) = match checked {
        Ok(c) => c,
        Err(message) => {
            let created =
                json!({ "submission": sub, "kind": "pipeline", "submission_sha256": sha256 });
            let run = refuse(
                store,
                config,
                Some(sub),
                created,
                RunState::Rejected,
                runs::INVALID,
            )?;
            return Err(Fail::new(
                Exit::Invalid,
                format!("{sub} ({run}): {}: {message}", runs::INVALID),
            ));
        }
    };
    let fixed = given.keys().chain(pending.keys()).cloned().collect();
    let origin = Origin::Request {
        sub: sub.to_owned(),
        sha256,
        context: request.context.clone(),
        submitted_by: request.submitted_by.clone(),
    };
    start_with(
        s,
        &request.pipeline,
        given,
        &pending,
        fixed,
        &choices,
        origin,
    )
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
        say!("the queue is empty");
        return Ok(None);
    }
    for (i, id) in queued.iter().enumerate() {
        let title = store
            .read_queued(id)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["title"].as_str().map(str::to_owned))
            .unwrap_or_default();
        say!("{:>3}  {id}  {}", i + 1, field(&title));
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

fn refuse(
    store: &ProjectStore,
    config: &ProjectConfig,
    sub: Option<&str>,
    created: Value,
    state: RunState,
    reason: &str,
) -> Result<String, Fail> {
    let suffix = ordo_store::files::random_hex(2).map_err(internal("random"))?;
    let run = ordo_store::files::new_id('r', jiff::Timestamp::now(), &suffix);
    refuse_as(store, config, &run, sub, created, state, reason)?;
    Ok(run)
}

/// Ends run `run` before it ran: `created`, then `ended` with `state` and `reason`, and its
/// bare record.
pub fn refuse_as(
    store: &ProjectStore,
    config: &ProjectConfig,
    run: &str,
    sub: Option<&str>,
    created: Value,
    state: RunState,
    reason: &str,
) -> Result<(), Fail> {
    let run = run.to_owned();
    store.create_run(&run).map_err(internal("run"))?;
    let start = Instant::now();
    let created = event("created", start, created);
    store
        .append_event(&run, &created)
        .map_err(internal("journal"))?;
    if let Some(sub) = sub {
        let _ = store.finish_take(sub);
    }
    let ended = json!({ "state": runs::state_name(state), "reason": reason });
    store
        .append_event(&run, &event("ended", start, ended))
        .map_err(internal("journal"))?;
    let record = runs::bare_record(&config.id, &run, &created, state, reason);
    store.write_record(&record).map_err(internal("record"))?;
    Ok(())
}

fn take_and_run(s: &mut Op, sub: &str, bytes: &[u8]) -> CmdResult {
    let (project, store, outer) = (s.project, s.store, s.outer);
    let term = &mut *s.term;
    let config = &project.config;
    let checked = std::str::from_utf8(bytes)
        .map_err(|_| "the submission is not valid UTF-8".to_owned())
        .and_then(|t| ordo_config::submission_from_json(t).map_err(|e| e.to_string()))
        .map_err(|e| (Exit::Invalid, runs::INVALID.to_owned(), e))
        .and_then(|b| check_block(config, &b).map(|()| b).map_err(take_refusal));
    let block = match checked {
        Ok(b) => b,
        Err((exit, reason, message)) => {
            let created = json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
            let run = refuse(
                store,
                config,
                Some(sub),
                created,
                RunState::Rejected,
                &reason,
            )?;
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
            Some(sub),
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
            Some(sub),
            created,
            RunState::Rejected,
            runs::NO_OUTER_JOB,
        )?;
        return Err(Fail::new(
            Exit::State,
            format!("{sub} ({run}): {}: {message}", runs::NO_OUTER_JOB),
        ));
    }
    let prepared = prepare(project, store, block, bytes, s.checks)?;
    show(&prepared, sub, project);
    // D34: a failed executor check refuses the run when it is taken, blocks included.
    if prepared.check.state == ordo_model::record::CheckState::Failed {
        let run = refuse(
            store,
            config,
            Some(sub),
            created_fields(&prepared, sub),
            RunState::Rejected,
            crate::echeck::REFUSED,
        )?;
        return Err(Fail::new(
            Exit::Policy,
            format!(
                "{sub} ({run}): {}: {}",
                crate::echeck::REFUSED,
                prepared.check.line(&prepared.name)
            ),
        ));
    }
    let refusal = prepared
        .trees
        .iter()
        .find(|t| t.policy == Some(PolicyOutcome::Refuse));
    if let Some(tree) = refusal {
        let reason = format!("{}{}", runs::POLICY_PREFIX, tree_kind(tree));
        let run = refuse(
            store,
            config,
            Some(sub),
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
                say!("that is not the document's hash");
            }
            _ => {
                let created = created_fields(&prepared, sub);
                let run = refuse(
                    store,
                    config,
                    Some(sub),
                    created,
                    RunState::Rejected,
                    "declined",
                )?;
                say!("declined: {run}");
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

fn show(p: &Prepared, sub: &str, project: &Project) {
    let b = &p.block;
    let rule = "-".repeat(72);
    say!("{rule}\n{sub}: {}", field(&b.title));
    if let Some(c) = &b.context {
        say!("context: {}", field(c));
    }
    if let Some(by) = &b.submitted_by {
        say!("submitted by: {}", field(by));
    }
    let e = &p.executor;
    let program = p.program.as_ref().map_or_else(
        || "DOES NOT RESOLVE".to_owned(),
        |x| field(&x.display().to_string()),
    );
    say!(
        "executor: {} ({:?}, {:?}, {:?}, {:?} hand-off{}) program {program}",
        p.name,
        e.dialect,
        e.os,
        e.target,
        e.handoff,
        if b.tty { ", tty" } else { "" }
    );
    if let Source::Ref { name, commit, .. } = &project.source {
        say!("definitions: {name} at {commit}");
    }
    print_trees(&p.trees);
    let mut locks = b.locks.clone();
    locks.extend(e.locks.iter().cloned());
    say!(
        "locks: {}",
        if locks.is_empty() {
            "none".into()
        } else {
            locks.join(", ")
        }
    );
    say!(
        "timeout: {}  rc expected: {}",
        b.timeout.as_deref().unwrap_or("none"),
        b.rc
    );
    for g in &b.gates {
        let spec = serde_json::to_string(g).unwrap_or_default();
        say!(
            "gate: {spec}{}",
            if g.is_waivable() { "  (waivable)" } else { "" }
        );
    }
    for (i, parser) in b.parsers.iter().enumerate() {
        say!("parser {} {}", i + 1, parser.parser.as_str());
        for g in &parser.gates {
            let spec = serde_json::to_string(g).unwrap_or_default();
            say!(
                "parser gate: {spec}{}",
                if g.is_waivable() { "  (waivable)" } else { "" }
            );
        }
    }
    if let Some(n) = &b.no_gates {
        say!("no gates: {}", field(n));
    }
    for o in &b.outcomes {
        say!("outcome: when {} -> {}", field(&o.when), field(&o.action));
    }
    for l in &p.lints {
        let at = l
            .line
            .map(|n| format!(" (script line {n})"))
            .unwrap_or_default();
        say!(
            "LINT {}: {}{at}",
            l.severity.to_uppercase(),
            field(&l.message)
        );
    }
    say!(
        "release: {}",
        if p.release_required {
            "required before the agent reads output"
        } else {
            "none"
        }
    );
    say!("{rule}\nstep text:\n{rule}");
    put!("{}", p.text);
    say!("{rule}\ndocument sha256: {}", p.doc_sha256);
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
        say!("{run} is already released");
        return Ok(Exit::Ok);
    }
    let bad = runs::raw_mismatches(&record, &store.run_dir(run));
    if !bad.is_empty() {
        return Err(Fail::new(
            Exit::State,
            format!(
                "{run}: output hash mismatch ({}); not released (D54)",
                bad.join(", ")
            ),
        ));
    }
    say!(
        "{run}: {} — {}",
        field(&record.title),
        runs::state_name(record.state)
    );
    for s in record.steps.iter().chain(&record.finally) {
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
    say!("released {run}");
    Ok(Exit::Ok)
}

/// `ordo dismiss <name>` (D50, D90): dismisses an open obligation after asking for a note,
/// recorded in `obligations/dismissed.jsonl`. Not open: exit 12; an empty note, Ctrl-C or end
/// of input dismisses nothing: exit 5.
pub fn dismiss(flag: Option<&std::path::Path>, name: &str) -> CmdResult {
    if term::agent_context() {
        return Err(Fail::new(
            Exit::AgentContext,
            "dismiss is an operator command: run it in your own terminal",
        ));
    }
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true)?;
    let store = state.store;
    let not_open = || Fail::new(Exit::NotFound, format!("obligation {name} is not open"));
    let open = store
        .obligation(name)
        .map_err(internal("obligation"))?
        .ok_or_else(not_open)?;
    say!(
        "obligation {name}: opened by run {} step {} at {}",
        open["run"].as_str().unwrap_or(""),
        open["step"].as_str().unwrap_or(""),
        open["opened_at"].as_str().unwrap_or("")
    );
    let mut term = Term::start();
    let note = match term.ask("dismissal note (empty: dismiss nothing): ") {
        Line::Text(n) if !n.trim().is_empty() => n.trim().to_owned(),
        _ => {
            say!("nothing dismissed");
            return Ok(Exit::Rejected);
        }
    };
    let dismissed = store
        .dismiss_obligation(name, &term::operator(), &now(), &note)
        .map_err(internal("obligation"))?;
    if !dismissed {
        return Err(not_open());
    }
    say!("dismissed {name}");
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
        say!("no [retention] in the project config: nothing is offered for pruning");
        return Ok(Exit::Ok);
    };
    let state = ctx::state(&project, true)?;
    let store = state.store;
    let runs = store.runs().map_err(internal("runs"))?;
    let kept = store.obligation_runs().map_err(internal("obligations"))?;
    let now = jiff::Timestamp::now();
    let mut offer = Vec::new();
    let keep_from = runs.len().saturating_sub(retention.keep_min_runs as usize);
    for (i, run) in runs.iter().enumerate() {
        if i >= keep_from || kept.contains(run) {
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
        say!("nothing to prune");
        return Ok(Exit::Ok);
    }
    for r in &offer {
        say!("{r}");
    }
    let mut term = Term::start();
    if !term.yes(&format!("delete these {} runs? [y/N] ", offer.len())) {
        return Ok(Exit::Ok);
    }
    for r in &offer {
        std::fs::remove_dir_all(store.run_dir(r)).map_err(internal(r))?;
    }
    say!("pruned {}", offer.len());
    Ok(Exit::Ok)
}

#[cfg(test)]
mod tests {
    use super::tty_refusal;

    #[test]
    fn without_the_outer_job_only_tty_blocks_are_refused() {
        let failed: Result<(), String> = Err("Access is denied. (os error 5)".into());
        let refused = tty_refusal(true, &failed).unwrap_or_default();
        assert!(refused.contains("os error 5"), "{refused}");
        assert_eq!(tty_refusal(false, &failed), None);
        assert_eq!(tty_refusal(true, &Ok(())), None);
    }
}
