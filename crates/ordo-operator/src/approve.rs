//! `ordo approve` in line mode (spec 11, 13.1): crash recovery, the queue, the approval view and
//! its short hash, then the run in this terminal, driven by the engine. Only this command
//! executes, and only after the human typed the hash (hard rule 3); the executed text is the
//! in-memory approved copy.

use crate::admission::Admission;
use crate::human::{
    self, Human, Kind, Line, Note, Phase, ScriptText, Sink, Subject, approve_run, ask, operator,
    yes,
};
use crate::out::{note, say};
use ordo_exec::visible::field;
use std::time::Instant;

use ordo_config::check::{BlockError, check_block};
use ordo_exec::process::sha256_hex;
use ordo_model::ProjectConfig;
use ordo_model::record::{PolicyOutcome, RunRecord, RunState};
use ordo_store::ProjectStore;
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
use crate::failure::OnFailure;
use crate::pipeline::{self, Origin};
use crate::prun;
use crate::requests::{Attended, Cancelled, REQUESTED};
use crate::runs::{self, event, now};
use crate::session::Session;
use crate::trees::{print_trees, tree_kind};

/// Line mode's start: every step of [`Session`] in one go, then the offers, one after another.
pub(crate) fn session<H: Human>(
    flag: Option<&std::path::Path>,
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> Result<(Session, Attended<H>), Fail> {
    let s = Session::open(flag, OnFailure::End, out)?;
    for line in s.recover()? {
        note!(out, "ordo: {line}");
    }
    for line in s.sweep() {
        note!(out, "ordo: {line}");
    }
    let mut human = Attended::new(human(), s.store.clone());
    s.check_executors(&mut human);
    crate::rrun::offer_all(&s, &mut human);
    Ok((s, human))
}

/// `ordo approve [<sub-id>]`.
pub fn approve<H: Human>(
    flag: Option<&std::path::Path>,
    sub: Option<&str>,
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let (s, mut human) = session(flag, out, human)?;
    let Some(id) = choose(&s.store, sub, &mut human)? else {
        return Ok(Exit::Ok);
    };
    s.flow(&mut human, |store, human| take(&s, store, &id, human))
}

/// Takes the queued entry `id` and runs it to its end, as `ordo approve <id>` does.
pub(crate) fn take<H: Human>(
    s: &Session,
    store: &ProjectStore,
    id: &str,
    human: &mut Attended<H>,
) -> CmdResult {
    // D129: read again now; when that fails the entry stays queued.
    let project = s.read_definitions()?;
    human.definitions(&project.config);
    let _held = crate::interrupts::hold();
    let bytes = store.take(id).map_err(|_| {
        Fail::new(
            Exit::NotFound,
            format!("{id} was withdrawn or taken meanwhile"),
        )
    })?;
    human.phase(Phase::Taken);
    human.follow(id);
    // A queued entry that is not UTF-8 is invalid; it is never decoded lossily.
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let created = json!({ "submission": id, "submission_sha256": sha256_hex(&bytes) });
        let config = &project.config;
        let run = refuse(
            store,
            config,
            Some(id),
            created,
            RunState::Rejected,
            runs::INVALID,
        )?;
        return Err(Fail::new(
            Exit::Invalid,
            format!(
                "{id} ({run}): {}: the submission is not valid UTF-8",
                runs::INVALID
            ),
        ));
    };
    if ordo_config::submission_kind(text).as_deref() == Some("start") {
        take_start(&mut s.op(&project, store, human), id, &bytes)
    } else {
        take_and_run(&mut s.op(&project, store, human), id, &bytes)
    }
}

/// `ordo start <pipeline> [--input k=v...]` (D35): the operator starts a pipeline; missing
/// inputs are asked for, then the approval document is shown like `approve`.
pub fn start<H: Human>(
    flag: Option<&std::path::Path>,
    id: &str,
    pairs: &[String],
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let (s, mut human) = session(flag, out, human)?;
    s.flow(&mut human, |store, human| {
        start_run(&s, store, id, pairs, human)
    })
}

/// Starts pipeline `id` with the inputs `pairs` and runs it to its end.
pub(crate) fn start_run<H: Human>(
    s: &Session,
    store: &ProjectStore,
    id: &str,
    pairs: &[String],
    human: &mut Attended<H>,
) -> CmdResult {
    let project = s.read_definitions()?;
    human.definitions(&project.config);
    let invalid = |m: String| Fail::new(Exit::Invalid, m);
    let loaded = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Fail::new(Exit::NotFound, format!("pipeline {id} is not defined")))?;
    crate::facts::no_probe(&loaded.pipeline)?;
    let given = collect_pairs(&loaded.pipeline, pairs).map_err(invalid)?;
    let tree = ctx::definitions_tree(&project)?;
    let choices = discover(&loaded.pipeline, tree.as_ref()).map_err(invalid)?;
    let pending = ordo_config::inputs::pending_commands(&loaded.pipeline, &given);
    let fixed: BTreeSet<String> = pending.keys().cloned().collect();
    let given =
        check_given(&loaded.pipeline, &given, &choices).map_err(|e| invalid(e.join("; ")))?;
    let _held = crate::interrupts::hold();
    start_with(
        &mut s.op(&project, store, human),
        id,
        given,
        &pending,
        fixed,
        &choices,
        Origin::Start,
    )
}

/// What a taken run needs of the session.
struct Op<'a> {
    project: &'a Project,
    store: &'a ProjectStore,
    outer: &'a Result<(), String>,
    table: &'a Admission,
    human: &'a mut dyn Human,
    checks: &'a Checks,
}

impl Session {
    fn op<'a>(
        &'a self,
        project: &'a Project,
        store: &'a ProjectStore,
        human: &'a mut dyn Human,
    ) -> Op<'a> {
        Op {
            project,
            store,
            outer: &self.outer,
            table: &self.table,
            human,
            checks: &self.checks,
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
        self.end_with(created, state, reason, None)
    }

    /// Ends a run the human declined, or a request cancelled before it was approved (D107).
    fn decline(&self, created: Value, cancel: Option<Cancelled>) -> Result<String, Fail> {
        self.end_with(created, RunState::Rejected, "declined", cancel)
    }

    fn end_with(
        &self,
        created: Value,
        state: RunState,
        reason: &str,
        cancel: Option<Cancelled>,
    ) -> Result<String, Fail> {
        let sub = self.sub.as_deref();
        let Some(pre) = &self.pre else {
            return refuse_new(self.store, self.config, sub, created, state, reason, cancel);
        };
        pre.end(self.store, &self.config.id, sub, state, reason, cancel)?;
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
    let human = &mut *s.human;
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
        checks: s.checks,
    };
    human.phase(Phase::Form);
    let inputs = match form.ask(given, ends.pre.as_mut(), human) {
        Ok(inputs) => inputs,
        Err(FormEnd::Declined) => {
            let id = ends.pre.as_ref().map(|p| p.run_id.clone()).or(sub);
            let cancel = id.and_then(|id| human.cancel_of(&id));
            let run = ends.decline(created, cancel)?;
            say!(human, "declined: {run}");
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
    human.phase(Phase::Approval);
    human.view(true);
    pipeline::show(&prepared, project, human);
    human.view(false);
    if !approve_run(human, &prepared.run_id, &prepared.doc_sha256) {
        let cancel = human.cancel_of(&prepared.run_id);
        let run = ends.decline(prun::created_fields(&prepared), cancel)?;
        say!(human, "declined: {run}");
        return Ok(Exit::Rejected);
    }
    prun::execute(project, store, &prepared, s.table, human)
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
    checks: &'a Checks,
}

impl Form<'_> {
    /// Asks for each input not given, in name order, until the value is valid. A choices
    /// command runs first, after its own `y`; a value the agent gave for it is checked against
    /// its output (D35).
    fn ask(
        &mut self,
        mut values: BTreeMap<String, String>,
        mut pre: Option<&mut PreRun>,
        human: &mut dyn Human,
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
                        human,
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
                None => {
                    let subject = Subject {
                        run: pre.as_ref().map(|p| p.run_id.clone()),
                        sha256: None,
                    };
                    ask_input(name, spec, known.as_deref(), &subject, human)
                        .ok_or(FormEnd::Declined)?
                }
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
    subject: &Subject,
    human: &mut dyn Human,
) -> Option<String> {
    for (i, c) in known.unwrap_or_default().iter().enumerate() {
        say!(human, "{:>3}  {}", i + 1, field(c));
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
        let prompt = format!("input {name} ({hint}; empty to quit): ");
        let Line::Text(t) = ask(human, Kind::Input, subject, &prompt) else {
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
            Err(e) => say!(human, "{e}"),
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
            crate::facts::no_probe(&loaded.pipeline).map_err(|f| f.message)?;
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
    human: &mut dyn Human,
) -> Result<Option<String>, Fail> {
    let queued = store.queued().map_err(internal("queue"))?;
    if let Some(id) = sub {
        if !queued.iter().any(|q| q == id) {
            return Err(Fail::new(Exit::NotFound, format!("{id} is not queued")));
        }
        return Ok(Some(id.to_owned()));
    }
    if queued.is_empty() {
        say!(human, "the queue is empty");
        return Ok(None);
    }
    for (i, id) in queued.iter().enumerate() {
        let title = store
            .read_queued(id)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["title"].as_str().map(str::to_owned))
            .unwrap_or_default();
        say!(human, "{:>3}  {id}  {}", i + 1, field(&title));
    }
    loop {
        match ask(
            human,
            Kind::Pick,
            &Subject::none(),
            "number (empty to quit): ",
        ) {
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
            Line::Interrupt | Line::Eof | Line::Requested | Line::Left => return Ok(None),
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
    refuse_new(store, config, sub, created, state, reason, None)
}

fn refuse_new(
    store: &ProjectStore,
    config: &ProjectConfig,
    sub: Option<&str>,
    created: Value,
    state: RunState,
    reason: &str,
    cancel: Option<Cancelled>,
) -> Result<String, Fail> {
    let run = store.new_run_id().map_err(internal("run id"))?;
    refuse_as(store, config, &run, sub, created, state, reason, cancel)?;
    Ok(run)
}

/// Ends run `run` before it ran: `created`, then `ended` with `state` and `reason`, and its
/// bare record. A request that cancelled it is journaled in between (D107).
#[allow(clippy::too_many_arguments)]
pub fn refuse_as(
    store: &ProjectStore,
    config: &ProjectConfig,
    run: &str,
    sub: Option<&str>,
    created: Value,
    state: RunState,
    reason: &str,
    cancel: Option<Cancelled>,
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
    if let Some(fields) = cancel.as_ref().and_then(|c| c.event.clone()) {
        store
            .append_event(&run, &event(REQUESTED, start, fields))
            .map_err(internal("journal"))?;
    }
    let ended = json!({ "state": runs::state_name(state), "reason": reason });
    store
        .append_event(&run, &event("ended", start, ended))
        .map_err(internal("journal"))?;
    let mut record = runs::bare_record(&config.id, &run, &created, state, reason);
    record.cancel = cancel.map(|c| c.record);
    store.write_record(&record).map_err(internal("record"))?;
    Ok(())
}

fn take_and_run(s: &mut Op, sub: &str, bytes: &[u8]) -> CmdResult {
    let (project, store, outer) = (s.project, s.store, s.outer);
    let human = &mut *s.human;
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
    // D134: a block that cannot be prepared ends rejected, as a pipeline does.
    let prepared = match prepare(project, store, block, bytes, s.checks) {
        Ok(p) => p,
        Err(fail) => {
            let r = pipeline::Refused::from(fail);
            let created = json!({ "submission": sub, "kind": "block", "submission_sha256": sha256_hex(bytes) });
            let run = refuse(
                store,
                config,
                Some(sub),
                created,
                RunState::Rejected,
                &r.reason,
            )?;
            return Err(Fail::new(
                r.exit,
                format!("{sub} ({run}): {}: {}", r.reason, r.message),
            ));
        }
    };
    human.phase(Phase::Approval);
    human.view(true);
    show(&prepared, sub, project, human);
    human.view(false);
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
    if !approve_run(human, &prepared.run_id, &prepared.doc_sha256) {
        let created = created_fields(&prepared, sub);
        let run = refuse_new(
            store,
            config,
            Some(sub),
            created,
            RunState::Rejected,
            "declined",
            human.cancel_of(&prepared.run_id),
        )?;
        say!(human, "declined: {run}");
        return Ok(Exit::Rejected);
    }
    execute(project, store, sub, prepared, s.table, human)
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

fn show(p: &Prepared, sub: &str, project: &Project, human: &mut dyn Sink) {
    let b = &p.block;
    let rule = "-".repeat(72);
    say!(human, "{rule}\n{sub}: {}", field(&b.title));
    if let Some(c) = &b.context {
        say!(human, "context: {}", field(c));
    }
    if let Some(by) = &b.submitted_by {
        say!(human, "submitted by: {}", field(by));
    }
    let e = &p.executor;
    let program = p.program.as_ref().map_or_else(
        || "DOES NOT RESOLVE".to_owned(),
        |x| field(&x.display().to_string()),
    );
    say!(
        human,
        "executor: {} ({:?}, {:?}, {:?}, {:?} hand-off{}) program {program}",
        p.name,
        e.dialect,
        e.os,
        e.target,
        e.handoff,
        if b.tty { ", tty" } else { "" }
    );
    if let Source::Ref { name, commit, .. } = &project.source {
        say!(human, "definitions: {name} at {commit}");
    }
    print_trees(&p.trees, human);
    let mut locks = b.locks.clone();
    locks.extend(e.locks.iter().cloned());
    say!(
        human,
        "locks: {}",
        if locks.is_empty() {
            "none".into()
        } else {
            locks.join(", ")
        }
    );
    say!(
        human,
        "timeout: {}  rc expected: {}",
        b.timeout.as_deref().unwrap_or("none"),
        b.rc
    );
    for g in &b.gates {
        let spec = serde_json::to_string(g).unwrap_or_default();
        say!(
            human,
            "gate: {spec}{}",
            if g.is_waivable() { "  (waivable)" } else { "" }
        );
    }
    for (i, parser) in b.parsers.iter().enumerate() {
        say!(human, "parser {} {}", i + 1, parser.parser.as_str());
        for g in &parser.gates {
            let spec = serde_json::to_string(g).unwrap_or_default();
            say!(
                human,
                "parser gate: {spec}{}",
                if g.is_waivable() { "  (waivable)" } else { "" }
            );
        }
    }
    if let Some(n) = &b.no_gates {
        say!(human, "no gates: {}", field(n));
    }
    for o in &b.outcomes {
        say!(
            human,
            "outcome: when {} -> {}",
            field(&o.when),
            field(&o.action)
        );
    }
    for l in &p.lints {
        let at = l
            .line
            .map(|n| format!(" (script line {n})"))
            .unwrap_or_default();
        say!(
            human,
            "LINT {}: {}{at}",
            l.severity.to_uppercase(),
            field(&l.message)
        );
    }
    say!(
        human,
        "release: {}",
        if p.release_required {
            "required before the agent reads output"
        } else {
            "none"
        }
    );
    say!(human, "{rule}\nstep text:\n{rule}");
    human.script(&ScriptText::step(p.executor.dialect, &p.text));
    say!(human, "{rule}");
    human.document_hash("document sha256", &p.doc_sha256);
}

/// `ordo release <run>`: the human releases a record to the agent (spec 12.4).
pub fn release<H: Human>(
    flag: Option<&std::path::Path>,
    run: &str,
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true, out)?;
    let Some(record) = show_release(&state.store, run, out)? else {
        return Ok(Exit::Ok);
    };
    ask_release(&state.store, record, &mut human())
}

/// Shows what a release of `run` would give the agent; `None` when it is released already. An
/// output that no longer matches its hash refuses the release (D54).
pub(crate) fn show_release(
    store: &ProjectStore,
    run: &str,
    out: &mut dyn Sink,
) -> Result<Option<RunRecord>, Fail> {
    let record = store
        .read_record(run)
        .map_err(internal("record"))?
        .ok_or_else(|| Fail::new(Exit::NotFound, format!("{run} has no record yet")))?;
    if record.release.is_some() {
        say!(out, "{run} is already released");
        return Ok(None);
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
        out,
        "{run}: {} — {}",
        field(&record.title),
        runs::state_name(record.state)
    );
    for s in record.steps.iter().chain(&record.finally) {
        print_gates(s, out);
    }
    Ok(Some(record))
}

/// Releases the record that was shown, after a yes.
pub(crate) fn ask_release(
    store: &ProjectStore,
    mut record: RunRecord,
    human: &mut dyn Human,
) -> CmdResult {
    let run = &record.run.clone();
    if !yes(
        human,
        &Subject::run(run),
        "release the full record (output, gate values, infos) to the agent? [y/N] ",
    ) {
        return Ok(Exit::Ok);
    }
    let sha256 =
        runs::release_hash(&record).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let by = operator();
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
    say!(human, "released {run}");
    Ok(Exit::Ok)
}

/// `ordo dismiss <name>` (D50, D90): dismisses an open obligation after asking for a note,
/// recorded in `obligations/dismissed.jsonl`. Not open: exit 12; an empty note, Ctrl-C or end
/// of input dismisses nothing: exit 5.
pub fn dismiss<H: Human>(
    flag: Option<&std::path::Path>,
    name: &str,
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true, out)?;
    show_obligation(&state.store, name, out)?;
    ask_dismissal(&state.store, name, &mut human())
}

fn not_open(name: &str) -> Fail {
    Fail::new(Exit::NotFound, format!("obligation {name} is not open"))
}

/// Shows the open obligation `name`; not open: exit 12.
pub(crate) fn show_obligation(
    store: &ProjectStore,
    name: &str,
    out: &mut dyn Sink,
) -> Result<(), Fail> {
    let open = store
        .obligation(name)
        .map_err(internal("obligation"))?
        .ok_or_else(|| not_open(name))?;
    say!(
        out,
        "obligation {name}: opened by run {} step {} at {}",
        open["run"].as_str().unwrap_or(""),
        open["step"].as_str().unwrap_or(""),
        open["opened_at"].as_str().unwrap_or("")
    );
    Ok(())
}

/// Dismisses it with a note.
pub(crate) fn ask_dismissal(store: &ProjectStore, name: &str, human: &mut dyn Human) -> CmdResult {
    let prompt = "dismissal note (empty: dismiss nothing): ";
    let note = match human::note(human, &Subject::none(), prompt) {
        Note::Text(n) => n,
        _ => {
            say!(human, "nothing dismissed");
            return Ok(Exit::Rejected);
        }
    };
    let dismissed = store
        .dismiss_obligation(name, &operator(), &now(), &note)
        .map_err(internal("obligation"))?;
    if !dismissed {
        return Err(not_open(name));
    }
    say!(human, "dismissed {name}");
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
