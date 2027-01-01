//! Pipeline runs before execution (spec 11.1; D28, D29, D31): the approval document of a
//! pipeline with its inputs, the line-mode view of it, and the approve-step document. Everything
//! the run executes is prepared here, in memory, before the human approves: the step texts are
//! templates whose only open lines are the nonce and the `::set` values of earlier steps (D28).

use crate::human::{ScriptText, Sink};
use crate::out::say;
use ordo_exec::visible::field;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ordo_config::check::lints;
use ordo_config::defs::{Loaded, script_files};
use ordo_config::display::{lock_names, obligation_name, render};
use ordo_config::pipeline::script_text;
use ordo_exec::env::resolve_program;
use ordo_exec::normalise::Reading;
use ordo_exec::process::sha256_hex;
use ordo_exec::template::Template;
use ordo_model::pipeline::{ApproveStep, FinallyWhen, Pipeline, PipelineKind, RunStep, Step};
use ordo_model::project::{Executor, ReleaseMode};
use ordo_model::record::{
    ApprovalLint, PolicyOutcome, ProbeRef, RefreshRef, RunKind, StepRecord, TreeRecord,
};
use ordo_store::ProjectStore;
use serde_json::{Value, json};

use crate::ctx::{Project, Source, var};
use crate::driver::internal;
use crate::exit::{Exit, Fail};
use crate::runs;
use crate::trees::{Trees, print_trees, tree_kind};

/// Why a pipeline run is refused before approval: the run ends `rejected` with `reason`.
#[derive(Debug)]
pub struct Refused {
    /// The exit code.
    pub exit: Exit,
    /// The run's reason code (`invalid`, `policy-<kind>`).
    pub reason: String,
    /// What to tell the human.
    pub message: String,
}

impl Refused {
    fn invalid(message: impl Into<String>) -> Refused {
        Refused {
            exit: Exit::Invalid,
            reason: runs::INVALID.to_owned(),
            message: message.into(),
        }
    }

    fn policy(kind: &str, message: impl Into<String>) -> Refused {
        Refused {
            exit: Exit::Policy,
            reason: format!("{}{kind}", runs::POLICY_PREFIX),
            message: message.into(),
        }
    }
}

impl From<Fail> for Refused {
    fn from(f: Fail) -> Refused {
        let reason = match f.exit {
            Exit::Policy => format!("{}refused", runs::POLICY_PREFIX),
            _ => runs::INVALID.to_owned(),
        };
        Refused {
            exit: f.exit,
            reason,
            message: f.message,
        }
    }
}

/// Where the run comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// `ordo start` in the operator's terminal.
    Start,
    /// A start request an agent queued (section 7.4).
    Request {
        /// The queue entry.
        sub: String,
        /// The sha256 of the request as queued.
        sha256: String,
        /// Its context.
        context: Option<String>,
        /// Who submitted it, as claimed.
        submitted_by: Option<String>,
    },
}

/// An executor as the run uses it.
pub struct ExecPrep {
    /// The executor table as loaded.
    pub executor: Executor,
    /// Its program, resolved on PATH.
    pub program: Option<PathBuf>,
    /// The sha256 of the table.
    pub snapshot_sha256: String,
    /// Its executor check's result (D34, D87).
    pub check: crate::echeck::CheckResult,
    table: Value,
}

/// A run step, prepared.
pub struct RunPrep {
    /// The step as defined.
    pub step: RunStep,
    /// The step text with its open lines (D28).
    pub template: Template,
    /// The step text as approved: the template with its placeholder comments.
    pub text: String,
    /// The step's own lock names, rendered (step locks; executor locks are added at run time).
    pub locks: Vec<String>,
    /// Lint findings on the script.
    pub lints: Vec<ApprovalLint>,
    /// The obligation it opens when it passes, rendered (D90).
    pub opens: Option<String>,
    /// The obligation it closes when it passes, rendered (D90).
    pub closes: Option<String>,
    /// Per parser, aligned with `step.parsers`: a parser script's template (D82); `None` for
    /// a scriptless parser.
    pub parsers: Vec<Option<Template>>,
    /// Per parser: a parser script's static text as approved; `None` for a scriptless parser.
    pub parser_texts: Vec<Option<String>>,
}

/// What a prepared step is.
pub enum Kind {
    /// A run step.
    Run(Box<RunPrep>),
    /// An approve step.
    Approve(ApproveStep),
}

/// A step of the run, in run order: main steps, then finally steps.
pub struct PStep {
    /// `steps/<n>/`, 1-based, continuing into finally steps.
    pub n: u32,
    /// The stage, for main steps.
    pub stage: Option<String>,
    /// The step id.
    pub id: String,
    /// Finally steps: when they run.
    pub finally: Option<FinallyWhen>,
    /// The step.
    pub kind: Kind,
}

impl PStep {
    /// The run step, if it is one.
    pub fn run(&self) -> Option<&RunPrep> {
        match &self.kind {
            Kind::Run(r) => Some(r),
            Kind::Approve(_) => None,
        }
    }
}

/// Everything the approval view shows and the run uses, in memory.
pub struct PPrepared {
    /// The pipeline as loaded.
    pub pipeline: Pipeline,
    /// The pipeline file, relative to the definitions tree.
    pub path: String,
    /// The run id.
    pub run_id: String,
    /// The title, rendered.
    pub title: String,
    /// The input values, rendered, by name.
    pub inputs: BTreeMap<String, String>,
    /// The inputs the agent fixed in its request (D35).
    pub fixed: BTreeSet<String>,
    /// The pipeline-level locks, rendered.
    pub run_locks: Vec<String>,
    /// Main steps, then finally steps.
    pub steps: Vec<PStep>,
    /// How many of `steps` are main steps.
    pub main: usize,
    /// Executors by name.
    pub executors: BTreeMap<String, ExecPrep>,
    /// Lint findings, every step's, prefixed with the step id.
    pub lints: Vec<ApprovalLint>,
    /// The trees as checked at approval.
    pub trees: Vec<TreeRecord>,
    /// The trees, for the re-checks.
    pub checked: Trees,
    /// The definitions commit, with a ref (D31).
    pub commit: Option<String>,
    /// Whether output needs a release before the agent reads it.
    pub release_required: bool,
    /// Where the run comes from.
    pub origin: Origin,
    /// The approval document's sha256.
    pub doc_sha256: String,
    /// Every artifact the pipeline produces, by name (spec 11.8).
    pub produced: BTreeMap<String, ordo_model::pipeline::Produce>,
    /// For a recovery run, what the interrupted run left (spec 11.6, D47).
    pub recovery: Option<Recovery>,
    /// The run created at take for its choices commands (D36), with what they recorded.
    pub pre: Option<crate::choices::PreRun>,
    /// What a run of a probe probes; `None` for a pipeline and for every recovery run.
    pub probe: Option<ProbeRef>,
    /// For a probe whose values came from a command: where from (D149).
    pub from: Option<FromCommand>,
    /// The refresh it belongs to, once its document is made (D146).
    pub refresh: Option<RefreshRef>,
}

/// The values of a probe that a command gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromCommand {
    /// The run that holds the command's record.
    pub run: String,
    /// The input.
    pub input: String,
    /// All of them.
    pub values: Vec<String>,
}

impl PPrepared {
    /// Notes where the probe's values came from, which is part of the document.
    pub fn values_from(&mut self, from: FromCommand, project: &Project) {
        self.from = Some(from);
        self.doc_sha256 = sha256_hex(document(self, project).to_string().as_bytes());
    }

    /// The run that holds the record of the command that gave the probe its values.
    pub fn choices_run(&self) -> Option<&String> {
        self.from.as_ref().map(|f| &f.run)
    }

    /// What the run is recorded as.
    pub fn kind(&self) -> RunKind {
        match self.probe {
            Some(_) => RunKind::Probe,
            None => RunKind::Pipeline,
        }
    }
}

/// A var as the interrupted run's journal holds it (D92).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveredVar {
    /// The value, as journaled.
    Value(String),
    /// Redaction changed it: not exported.
    Redacted,
}

/// What a recovery run takes from the interrupted run (spec 11.6, D47, D91, D92).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// The interrupted run.
    pub run: String,
    /// Its approval document's sha256, as its `approved` event holds it.
    pub approved_sha256: String,
    /// Its steps that have a `step-ended` event, by id.
    pub ended: BTreeSet<String>,
    /// The vars its journal holds, by (step, name).
    pub vars: BTreeMap<(String, String), RecoveredVar>,
    /// Finally steps that already ran, with their outcome: left out (D91).
    pub already_ran: Vec<(String, String)>,
    /// Finally steps started without `step-ended`: included and highlighted (D91).
    pub in_flight: Vec<String>,
    /// Every declared `sets` of the interrupted run as `(step, name)`, so that a recovery run
    /// interrupted in turn can name its var placeholders.
    pub declared: Vec<(String, String)>,
}

impl Recovery {
    /// What a var slot receives from the interrupted run (D28, D67, D92).
    pub fn fill(&self, step: &str, name: &str) -> ordo_exec::template::Fill {
        use ordo_exec::template::Fill;
        if !self.ended.contains(step) {
            return Fill::NotRun;
        }
        match self.vars.get(&(step.to_owned(), name.to_owned())) {
            Some(RecoveredVar::Value(v)) => Fill::Value(v.clone()),
            Some(RecoveredVar::Redacted) => Fill::Redacted,
            None => Fill::NotSet,
        }
    }
}

/// The `(step, name)` pairs a step receives (D28): the declared `sets` of the main run steps
/// before it, in run order; a finally step receives those of every main run step.
pub fn slots_for(main: &[&Step], before: usize) -> Vec<(String, String)> {
    main.iter()
        .take(before)
        .filter_map(|s| s.as_run())
        .flat_map(|r| r.sets.iter().map(|n| (r.id.clone(), n.clone())))
        .collect()
}

impl ExecPrep {
    /// An executor as an approval document stored it (a recovery run, D47): the table and
    /// its snapshot sha256 as approved; the program resolved now.
    pub fn from_table(
        table: Value,
        snapshot_sha256: String,
        check: crate::echeck::CheckResult,
    ) -> Result<ExecPrep, String> {
        let executor: Executor = serde_json::from_value(table.clone())
            .map_err(|_| "a stored executor table does not parse".to_owned())?;
        let program = resolve_program(
            &executor.program,
            var("PATH").as_deref(),
            var("PATHEXT").as_deref(),
        );
        Ok(ExecPrep {
            executor,
            program,
            snapshot_sha256,
            check,
            table,
        })
    }
}

fn exec_prep(
    name: &str,
    project: &Project,
    store: &ProjectStore,
    checks: &crate::echeck::Checks,
) -> Result<ExecPrep, Refused> {
    let executor = project
        .config
        .executors
        .get(name)
        .cloned()
        .ok_or_else(|| Refused::invalid(format!("executor {name} is not defined")))?;
    let program = resolve_program(
        &executor.program,
        var("PATH").as_deref(),
        var("PATHEXT").as_deref(),
    );
    let table = serde_json::to_value(&executor).map_err(|e| Refused {
        exit: Exit::Internal,
        reason: runs::INVALID.to_owned(),
        message: e.to_string(),
    })?;
    let snapshot_sha256 = sha256_hex(table.to_string().as_bytes());
    let check = checks.result(project, store, &executor, &snapshot_sha256);
    // D34: a failed check refuses the run when it is taken.
    if check.state == ordo_model::record::CheckState::Failed {
        return Err(Refused {
            exit: Exit::Policy,
            reason: crate::echeck::REFUSED.to_owned(),
            message: check.line(name),
        });
    }
    Ok(ExecPrep {
        executor,
        program,
        snapshot_sha256,
        check,
        table,
    })
}

fn allowed_locks(config: &ordo_model::ProjectConfig) -> &[String] {
    config
        .resources
        .as_ref()
        .map(|r| r.allowed.as_slice())
        .unwrap_or_default()
}

struct Ctx<'a> {
    project: &'a Project,
    run_id: &'a str,
    inputs: &'a BTreeMap<String, String>,
    produced: &'a BTreeMap<String, ordo_model::pipeline::Produce>,
}

fn run_prep(
    c: &Ctx,
    step: &RunStep,
    executor: &Executor,
    slots: &[(String, String)],
) -> Result<RunPrep, Refused> {
    let scripts = &c.project.defs.scripts;
    let parsers: Vec<Option<&str>> = step
        .parsers
        .iter()
        .map(|p| {
            (!ordo_gate::parsers::is_scriptless(p.parser))
                .then(|| ordo_config::pipeline::parser_script_text(p, scripts))
        })
        .collect();
    run_prep_from(
        c,
        step,
        executor,
        slots,
        script_text(step, scripts),
        &parsers,
    )
}

/// A recovery run's step (D47): built like any run step's, for `run_id`, from the scripts its
/// stored texts carry (`parsers[i]` is `None` for a scriptless parser).
#[allow(clippy::too_many_arguments)]
pub fn recovery_prep(
    project: &Project,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    produced: &BTreeMap<String, ordo_model::pipeline::Produce>,
    step: &RunStep,
    executor: &Executor,
    slots: &[(String, String)],
    script: &str,
    parsers: &[Option<&str>],
) -> Result<RunPrep, String> {
    let c = Ctx {
        project,
        run_id,
        inputs,
        produced,
    };
    run_prep_from(&c, step, executor, slots, script, parsers).map_err(|r| r.message)
}

fn run_prep_from(
    c: &Ctx,
    step: &RunStep,
    executor: &Executor,
    slots: &[(String, String)],
    script: &str,
    parser_scripts: &[Option<&str>],
) -> Result<RunPrep, Refused> {
    let (own, used) = crate::artifacts::named_for(&step.produces, &step.consumes, c.produced);
    let named: Vec<_> = own.into_iter().chain(used).collect();
    let (artifacts, artifact_paths) = crate::artifacts::preamble_values(executor, c.run_id, &named);
    let values = ordo_exec::preamble::Values {
        run_id: c.run_id.to_owned(),
        step_id: step.id.clone(),
        nonce: String::new(),
        artifacts,
        artifact_paths,
        inputs: c
            .inputs
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        vars: Vec::new(),
    };
    let template = Template::new(
        executor.dialect,
        &values,
        slots,
        executor.init.as_deref(),
        script,
    )
    .map_err(|e| Refused::invalid(format!("step {}: {e}", step.id)))?;
    let text = template.static_text();
    let mut parsers = Vec::with_capacity(step.parsers.len());
    for (i, p) in step.parsers.iter().enumerate() {
        let Some(script) = parser_scripts.get(i).copied().flatten() else {
            parsers.push(None);
            continue;
        };
        // D82: the step's static assignments plus the artifact the parser names; the step's
        // var slots; no nonce.
        let mut with_own = named.clone();
        let own = p
            .artifact
            .as_ref()
            .and_then(|a| c.produced.get(a))
            .filter(|a| !named.iter().any(|n| n.name == a.name));
        with_own.extend(own.map(|a| crate::artifacts::Named {
            name: a.name.clone(),
            path: a.path.clone(),
            sensitive: a.sensitive,
        }));
        let (artifacts, artifact_paths) =
            crate::artifacts::preamble_values(executor, c.run_id, &with_own);
        let pvalues = ordo_exec::preamble::Values {
            artifacts,
            artifact_paths,
            ..values.clone()
        };
        let t = Template::parser(
            executor.dialect,
            &pvalues,
            slots,
            executor.init.as_deref(),
            script,
        )
        .map_err(|e| Refused::invalid(format!("step {} parser {}: {e}", step.id, i + 1)))?;
        parsers.push(Some(t));
    }
    let parser_texts = parsers
        .iter()
        .map(|t| t.as_ref().map(Template::static_text))
        .collect();
    let allowed = allowed_locks(&c.project.config);
    let locks = lock_names(&step.locks, c.inputs, c.run_id, allowed)
        .map_err(|e| Refused::invalid(format!("step {}: {e}", step.id)))?;
    let obligation = |t: &Option<String>| {
        t.as_deref()
            .map(|t| obligation_name(t, c.inputs, c.run_id))
            .transpose()
            .map_err(|e| Refused::invalid(format!("step {}: {e}", step.id)))
    };
    let opens = obligation(&step.opens)?;
    let closes = obligation(&step.closes)?;
    let lints = lints(&c.project.config, script)
        .into_iter()
        .map(|mut l| {
            l.message = format!("{}: {}", step.id, l.message);
            l
        })
        .collect();
    Ok(RunPrep {
        step: step.clone(),
        template,
        text,
        locks,
        lints,
        opens,
        closes,
        parsers,
        parser_texts,
    })
}

/// Builds the approval document of a pipeline run with every input given: the step texts,
/// the tree checks with HEAD equality (D31), the lints and the document hash. A refusal says
/// how the run ends (`invalid`, exit 10; `policy-<kind>`, exit 11).
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    project: &Project,
    store: &ProjectStore,
    id: &str,
    inputs: BTreeMap<String, String>,
    fixed: BTreeSet<String>,
    origin: Origin,
    checks: &crate::echeck::Checks,
    pre: Option<crate::choices::PreRun>,
) -> Result<PPrepared, Refused> {
    let loaded = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Refused::invalid(format!("pipeline {id} is not defined")))?;
    let pipeline = loaded.pipeline.clone();
    let missing = ordo_config::inputs::missing(&pipeline, &inputs);
    if !missing.is_empty() {
        return Err(Refused::invalid(format!(
            "no value for input(s): {}",
            missing.join(", ")
        )));
    }
    let run_id = match &pre {
        Some(r) => r.run_id.clone(),
        None => store
            .new_run_id()
            .map_err(|e| Refused::from(internal("run id")(e)))?,
    };
    let produced: BTreeMap<String, ordo_model::pipeline::Produce> =
        ordo_config::pipeline::main_steps(&pipeline)
            .map(|(_, s)| s)
            .chain(pipeline.finally.iter())
            .filter_map(Step::as_run)
            .flat_map(|r| r.produces.iter())
            .map(|p| (p.name.clone(), p.clone()))
            .collect();
    let c = Ctx {
        project,
        run_id: &run_id,
        inputs: &inputs,
        produced: &produced,
    };
    let title = render(&pipeline.title, &inputs, &run_id).map_err(Refused::invalid)?;
    let allowed = allowed_locks(&project.config);
    let run_locks = lock_names(&pipeline.locks, &inputs, &run_id, allowed)
        .map_err(|e| Refused::invalid(format!("locks: {e}")))?;
    let main: Vec<(&str, &Step)> = pipeline
        .stages
        .iter()
        .flat_map(|s| s.steps.iter().map(move |st| (s.id.as_str(), st)))
        .collect();
    let main_steps: Vec<&Step> = main.iter().map(|(_, s)| *s).collect();
    let main_count = main.len();
    let mut executors = BTreeMap::new();
    let mut order = Vec::new();
    let mut steps = Vec::new();
    let all = main
        .iter()
        .map(|(stage, s)| (Some(*stage), *s))
        .chain(pipeline.finally.iter().map(|s| (None, s)));
    for (i, (stage, step)) in all.enumerate() {
        let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let before = if stage.is_some() { i } else { main.len() };
        let (kind, finally) = match step {
            Step::Approve(a) => (Kind::Approve(a.clone()), None),
            Step::Run(r) => {
                if !executors.contains_key(&r.executor) {
                    executors.insert(
                        r.executor.clone(),
                        exec_prep(&r.executor, project, store, checks)?,
                    );
                    order.push(r.executor.clone());
                }
                let e = &executors[&r.executor].executor;
                let prep = run_prep(&c, r, e, &slots_for(&main_steps, before))?;
                (Kind::Run(Box::new(prep)), r.when)
            }
        };
        steps.push(PStep {
            n,
            stage: stage.map(str::to_owned),
            id: step.id().to_owned(),
            finally,
            kind,
        });
    }
    let config = &project.config;
    crate::artifacts::check_roots(executors.values().map(|e| &e.executor))
        .map_err(Refused::invalid)?;
    let commit = definitions_commit(project);
    let checked = checked_trees(&order, config, store, commit.as_deref())?;
    let trees = checked.records();
    let lints = steps
        .iter()
        .filter_map(PStep::run)
        .flat_map(|r| r.lints.iter().cloned())
        .collect();
    let probe = (pipeline.kind == PipelineKind::Probe).then(|| ProbeRef {
        id: pipeline.id.clone(),
        value: pipeline
            .for_each
            .as_ref()
            .and_then(|n| inputs.get(n))
            .cloned(),
        definition_sha256: definition_sha256(project, loaded),
    });
    let release_required =
        pipeline.release.unwrap_or(config.policy.release.default) == ReleaseMode::Required;
    let mut p = PPrepared {
        pipeline,
        path: loaded.path.clone(),
        run_id,
        title,
        inputs,
        fixed,
        run_locks,
        steps,
        main: main_count,
        executors,
        lints,
        trees,
        checked,
        commit,
        release_required,
        origin,
        doc_sha256: String::new(),
        produced,
        recovery: None,
        pre,
        probe,
        from: None,
        refresh: None,
    };
    p.doc_sha256 = sha256_hex(document(&p, project).to_string().as_bytes());
    Ok(p)
}

/// The sha256 over a pipeline as defined (spec 16.7): the text of its file and of every script it
/// names, and the tables of its executors.
pub fn definition_sha256(project: &Project, loaded: &Loaded) -> String {
    let scripts: BTreeMap<&str, Option<&String>> = script_files(&loaded.pipeline)
        .into_iter()
        .map(|f| (f, project.defs.scripts.get(f)))
        .collect();
    let commands = loaded.pipeline.inputs.values();
    let commands = commands.filter_map(|i| i.choices.as_ref()?.command.as_ref());
    let executors: BTreeMap<&str, Option<&Executor>> =
        ordo_config::pipeline::main_steps(&loaded.pipeline)
            .map(|(_, s)| s)
            .chain(&loaded.pipeline.finally)
            .filter_map(Step::as_run)
            .map(|r| r.executor.as_str())
            .chain(commands.map(|c| c.executor.as_str()))
            .map(|name| (name, project.config.executors.get(name)))
            .collect();
    let all = json!({ "file": loaded.text, "scripts": scripts, "executors": executors });
    sha256_hex(all.to_string().as_bytes())
}

/// The definitions commit when the definitions come from a ref (D31).
pub fn definitions_commit(project: &Project) -> Option<String> {
    match &project.source {
        Source::Ref { commit, .. } => Some(commit.clone()),
        Source::Worktree => None,
    }
}

/// D30, D31: checks the trees of the executors `names` under `policy.definitions`. A tree the
/// dirty policy refuses (`policy-<kind>`), or, with a definitions commit, a HEAD that is not
/// that commit (`policy-head`), refuses the run (exit 11).
pub fn checked_trees(
    names: &[String],
    config: &ordo_model::ProjectConfig,
    store: &ProjectStore,
    commit: Option<&str>,
) -> Result<Trees, Refused> {
    let checked = Trees::check(names, config, store, &config.policy.definitions)?;
    let records = checked.records();
    if let Some(tree) = records
        .iter()
        .find(|t| t.policy == Some(PolicyOutcome::Refuse))
    {
        let kind = tree_kind(tree);
        return Err(Refused::policy(
            kind,
            format!(
                "executor {}: refused by policy.definitions: {kind}{}",
                tree.executor,
                tree.error
                    .as_deref()
                    .map(|e| format!(": {}", e.strip_prefix("dirty: ").unwrap_or(e)))
                    .unwrap_or_default()
            ),
        ));
    }
    if let Some(message) = commit.and_then(|c| checked.head_mismatch(c)) {
        return Err(Refused::policy("head", message));
    }
    Ok(checked)
}

/// Adds `extra`'s members to the object `v`.
pub fn merge(v: &mut Value, extra: Value) {
    if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
        o.extend(e);
    }
}

/// The approval document (spec 11.1): canonical JSON; its sha256 is what the human types.
pub fn document(p: &PPrepared, project: &Project) -> Value {
    let definitions = match &project.source {
        Source::Worktree => json!({ "source": "worktree" }),
        Source::Ref {
            name,
            commit,
            blobs,
        } => json!({ "source": "ref", "ref": name, "commit": commit, "blobs": blobs }),
    };
    let request = match &p.origin {
        Origin::Start => Value::Null,
        Origin::Request {
            sub,
            sha256,
            context,
            submitted_by,
        } => json!({ "submission": sub, "sha256": sha256, "context": context,
                     "submitted_by": submitted_by }),
    };
    let executors: BTreeMap<&String, Value> = p
        .executors
        .iter()
        .map(|(name, e)| {
            (name, {
                let mut v = json!({ "table": e.table, "snapshot_sha256": e.snapshot_sha256,
                                        "program": e.program });
                merge(&mut v, e.check.json());
                v
            })
        })
        .collect();
    let steps: Vec<Value> = p.steps.iter().map(step_json).collect();
    // D47: a recovery document carries what it recovers and the vars the steps receive; they
    // are part of the hashed document.
    let recovery = p.recovery.as_ref().map(|r| {
        let vars: Vec<Value> = r
            .vars
            .iter()
            .map(|((step, name), v)| match v {
                RecoveredVar::Value(v) => json!({ "step": step, "name": name, "value": v }),
                RecoveredVar::Redacted => json!({ "step": step, "name": name, "redacted": true }),
            })
            .collect();
        let declared: Vec<Value> = r
            .declared
            .iter()
            .map(|(step, name)| json!({ "step": step, "name": name }))
            .collect();
        json!({ "recovers": r.run, "approved_sha256": r.approved_sha256,
                "steps_ended": r.ended, "vars": vars, "already_ran": r.already_ran,
                "in_flight": r.in_flight, "declared": declared, "produced": p.produced })
    });
    // D36: the choices commands' values are part of the document.
    let choices: Option<Vec<Value>> = p.pre.as_ref().map(|r| {
        r.records
            .iter()
            .map(|c| json!({ "input": c.input, "values": c.values }))
            .collect()
    });
    // D149: every run of the probe has them, also one that does not hold the command's record.
    let from = p.from.as_ref();
    let from = from.map(|f| vec![json!({ "input": f.input, "values": f.values })]);
    let choices = from.or(choices);
    let mut doc = json!({
        "kind": p.kind(),
        "recovery": recovery,
        "choices": choices,
        "run": p.run_id,
        "pipeline": p.pipeline.id,
        "path": p.path,
        "definitions": definitions,
        "title": p.title,
        "inputs": p.inputs,
        "fixed": p.fixed,
        "request": request,
        "locks": p.run_locks,
        "executors": executors,
        "steps": steps,
        "lints": p.lints,
        "trees": p.trees,
        "release_required": p.release_required,
    });
    // Only a probe's document has it, so a pipeline's is what it was.
    if let Some(probe) = &p.probe {
        merge(&mut doc, json!({ "probe": probe }));
    }
    if let Some(run) = p.choices_run() {
        merge(&mut doc, json!({ "choices_run": run }));
    }
    doc
}

fn step_json(s: &PStep) -> Value {
    match &s.kind {
        Kind::Approve(a) => json!({ "n": s.n, "stage": s.stage, "id": s.id, "type": "approve",
                                    "show": a.show }),
        Kind::Run(r) => json!({ "n": s.n, "stage": s.stage, "id": s.id, "type": "run",
                                "finally": s.finally, "step": r.step, "step_text": r.text,
                                "parser_texts": r.parser_texts, "locks": r.locks }),
    }
}

/// Prints the approval view of a pipeline run (spec 11.1): everything the document holds, in
/// readable form, ending with the document sha256.
pub fn show(p: &PPrepared, project: &Project, human: &mut dyn Sink) {
    let rule = "-".repeat(72);
    say!(human, "{rule}\n{}: {}", p.pipeline.id, field(&p.title));
    if let Some(r) = &p.recovery {
        show_recovery(r, p, human);
    }
    say!(human, "pipeline file: {}", field(&p.path));
    match &project.source {
        Source::Ref { name, commit, .. } => say!(human, "definitions: {name} at {commit}"),
        Source::Worktree => say!(human, "definitions: the working tree (no ref)"),
    }
    if let Origin::Request {
        sub,
        context,
        submitted_by,
        ..
    } = &p.origin
    {
        say!(human, "request: {sub}");
        if let Some(c) = context {
            say!(human, "context: {}", field(c));
        }
        if let Some(by) = submitted_by {
            say!(human, "submitted by: {}", field(by));
        }
    }
    for (name, value) in &p.inputs {
        let fixed = if p.fixed.contains(name) {
            "  (fixed by the request)"
        } else {
            ""
        };
        say!(human, "input {name} = {value:?}{fixed}");
    }
    if let Some(f) = &p.from {
        let all: Vec<String> = f.values.iter().map(|v| field(v)).collect();
        let (input, run, all) = (&f.input, &f.run, all.join(", "));
        say!(human, "values of {input}, from its command in {run}: {all}");
    }
    for (name, e) in &p.executors {
        let program = e.program.as_ref().map_or_else(
            || "DOES NOT RESOLVE".to_owned(),
            |x| field(&x.display().to_string()),
        );
        let x = &e.executor;
        say!(
            human,
            "executor: {name} ({:?}, {:?}, {:?}, {:?} hand-off) program {program}",
            x.dialect,
            x.os,
            x.target,
            x.handoff
        );
        say!(human, "{}", e.check.line(name));
    }
    print_trees(&p.trees, human);
    say!(
        human,
        "run locks: {}",
        if p.run_locks.is_empty() {
            "none".into()
        } else {
            p.run_locks.join(", ")
        }
    );
    for s in &p.steps {
        show_step(s, p, &rule, human);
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
    say!(human, "{rule}");
    human.document_hash("document sha256", &p.doc_sha256);
}

/// What a recovery document adds to the view (spec 11.6, D47, D91, D92).
fn show_recovery(r: &Recovery, p: &PPrepared, human: &mut dyn Sink) {
    say!(
        human,
        "RECOVERY of interrupted run {}: its finally steps, from its stored approval document",
        r.run
    );
    if let (Some(commit), Some(head)) = (&p.commit, p.trees.iter().find_map(|t| t.head.as_ref()))
        && commit != head
    {
        say!(
            human,
            "!!! HEAD {head} differs from the original definitions commit {commit}"
        );
    }
    for (id, outcome) in &r.already_ran {
        say!(human, "already ran: {id}: {outcome} (left out)");
    }
    for id in &r.in_flight {
        say!(
            human,
            "!!! IN FLIGHT when the operator client died: {id} (included)"
        );
    }
    for ((step, name), v) in &r.vars {
        match v {
            RecoveredVar::Value(v) => say!(human, "var {step}.{name} = {v:?}"),
            RecoveredVar::Redacted => {
                say!(
                    human,
                    "var {step}.{name}: value redacted in the journal; not exported"
                );
            }
        }
    }
}

/// A script of a step, in the dialect of the step's executor.
fn show_script(p: &PPrepared, executor: &str, text: &str, human: &mut dyn Sink) {
    match p.executors.get(executor) {
        Some(e) => human.script(&ScriptText::step(e.executor.dialect, text)),
        // No step is prepared without its executor. Were one, its text is plain.
        None => human.out(&ordo_exec::visible::text(text)),
    }
}

fn show_step(s: &PStep, p: &PPrepared, rule: &str, human: &mut dyn Sink) {
    let place = match (&s.stage, s.finally) {
        (Some(stage), _) => format!("stage {stage}"),
        (None, Some(FinallyWhen::Always)) => "finally, always".to_owned(),
        (None, _) => "finally, offered after a failure or cancel".to_owned(),
    };
    let r = match &s.kind {
        Kind::Approve(a) => {
            say!(
                human,
                "{rule}\nstep {} {} ({place}): approve; shows {:?}",
                s.n,
                s.id,
                a.show
            );
            return;
        }
        Kind::Run(r) => r,
    };
    let st = &r.step;
    let mut locks = r.locks.clone();
    if let Some(e) = p.executors.get(&st.executor) {
        locks.extend(e.executor.locks.iter().cloned());
    }
    say!(
        human,
        "{rule}\nstep {} {} ({place}): run on {}{}; timeout {}; rc expected {}",
        s.n,
        s.id,
        st.executor,
        if st.tty { ", tty" } else { "" },
        st.timeout.as_deref().unwrap_or("none"),
        st.rc
    );
    if !locks.is_empty() {
        say!(human, "step locks: {}", locks.join(", "));
    }
    if !st.sets.is_empty() {
        say!(human, "sets: {}", st.sets.join(", "));
    }
    for g in &st.gates {
        let spec = serde_json::to_string(g).unwrap_or_default();
        let waivable = if g.is_waivable() { "  (waivable)" } else { "" };
        say!(human, "gate: {spec}{waivable}");
    }
    if let Some(n) = &st.no_gates {
        say!(human, "no gates: {}", field(n));
    }
    say!(human, "step text:\n{rule}");
    let prepared = p;
    show_script(prepared, &st.executor, &r.text, human);
    for (i, (p, text)) in st.parsers.iter().zip(&r.parser_texts).enumerate() {
        let artifact = p
            .artifact
            .as_deref()
            .map(|a| format!(" on artifact {a}"))
            .unwrap_or_default();
        say!(
            human,
            "{rule}\nparser {} {}{artifact}; timeout {}",
            i + 1,
            p.parser.as_str(),
            p.timeout.as_deref().unwrap_or("none")
        );
        for g in &p.gates {
            let spec = serde_json::to_string(g).unwrap_or_default();
            let waivable = if g.is_waivable() { "  (waivable)" } else { "" };
            say!(human, "parser gate: {spec}{waivable}");
        }
        if let Some(text) = text {
            say!(human, "parser script text:\n{rule}");
            show_script(prepared, &st.executor, text, human);
        }
    }
}

/// The approve-step document (D29): canonical JSON of the run id, the step id, the run's
/// approval-document sha256 and the items `show` names, from the records of earlier steps.
/// `output(n)` gives a step's stored `out.raw`; it is re-hashed first, and when it no longer
/// matches the record or cannot be read the item carries `changed` instead of text.
pub fn step_document(
    run_id: &str,
    step: &ApproveStep,
    doc_sha256: &str,
    records: &[StepRecord],
    output: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Value {
    let mut items = Vec::new();
    for item in &step.show {
        let Some((id, what)) = item.rsplit_once('.') else {
            continue;
        };
        let Some(r) = records.iter().find(|r| r.id == id) else {
            items.push(json!({ "item": item, "missing": "the step did not run" }));
            continue;
        };
        let value = match what {
            "gates" => json!(
                r.gates
                    .iter()
                    .map(|g| json!({ "name": g.name, "resolved": g.resolved,
                                     "actual": g.actual, "result": g.result }))
                    .collect::<Vec<_>>()
            ),
            "infos" => json!(r.infos),
            "output" => {
                let stored = r.output.as_ref().map(|o| o.out.sha256.clone());
                let bytes = output(r.n).filter(|b| Some(sha256_hex(b)) == stored);
                let (Some(bytes), Some(sha256)) = (bytes, stored) else {
                    items.push(json!({ "item": item, "changed": OUTPUT_CHANGED }));
                    continue;
                };
                let reading = Reading::stored(r.normaliser, r.io, false);
                let normalised = ordo_exec::normalise::read(&bytes, reading);
                let mut value = json!({ "text": normalised.lines.join("\n"), "sha256": sha256 });
                if let Some(what) = crate::facts::unresolved(r) {
                    value["note"] = json!(crate::facts::unresolved_note(&what));
                }
                value
            }
            _ => Value::Null,
        };
        items.push(json!({ "item": item, "value": value }));
    }
    json!({ "run": run_id, "step": step.id, "run_sha256": doc_sha256, "show": items })
}

/// What an approve-step document says of an output that no longer matches its record (D29).
pub const OUTPUT_CHANGED: &str = "output changed or unreadable since the step ran";

/// Whether an approve-step document has an item whose stored output changed: then there is no
/// hash to type, only decline or cancel.
pub fn output_changed(doc: &Value) -> bool {
    doc["show"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i.get("changed").is_some())
}

/// Prints an approve-step document for the operator (who sees everything, D29) and returns
/// its sha256.
pub fn show_step_document(doc: &Value, human: &mut dyn Sink) -> String {
    let rule = "-".repeat(72);
    say!(
        human,
        "{rule}\napprove step {}",
        doc["step"].as_str().unwrap_or_default()
    );
    for item in doc["show"].as_array().into_iter().flatten() {
        let name = item["item"].as_str().unwrap_or_default();
        if let Some(m) = item["missing"].as_str().or(item["changed"].as_str()) {
            say!(human, "{name}: {m}");
            continue;
        }
        let value = &item["value"];
        if let Some(note) = value["note"].as_str() {
            say!(human, "{name}: {note}");
        }
        if let Some(text) = value["text"].as_str() {
            say!(
                human,
                "{name} (sha256 {}):\n{text}",
                value["sha256"].as_str().unwrap_or_default()
            );
            continue;
        }
        say!(human, "{name}: {value}");
    }
    let sha = sha256_hex(doc.to_string().as_bytes());
    say!(human, "{rule}");
    let label = "step document sha256";
    if output_changed(doc) {
        // Nothing approves it, so there are no digits to mark.
        say!(human, "{label}: {sha}");
    } else {
        human.document_hash(label, &sha);
    }
    sha
}

/// The stored `out.raw` of step `n` of `run`.
pub fn stored_output(store: &ProjectStore, run: &str) -> impl Fn(u32) -> Option<Vec<u8>> {
    let dir = store.run_dir(run).join("steps");
    move |n| std::fs::read(dir.join(n.to_string()).join("out.raw")).ok()
}

#[cfg(test)]
mod tests {
    use ordo_model::pipeline::{ApproveStep, Step};
    use ordo_model::record::StepRecord;

    use super::{slots_for, step_document};

    fn run_step(id: &str, sets: &[&str]) -> Step {
        let value = serde_json::json!({
            "id": id, "executor": "x", "script": "true", "no_gates": "n", "sets": sets,
        });
        let step: ordo_model::pipeline::RunStep =
            serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"));
        Step::Run(Box::new(step))
    }

    #[test]
    fn a_step_receives_the_sets_of_earlier_main_steps_only() {
        let a = run_step("a", &["x", "y"]);
        let gate = Step::Approve(ApproveStep {
            id: "ok".into(),
            show: Vec::new(),
        });
        let b = run_step("b", &["z"]);
        let main = vec![&a, &gate, &b];
        assert!(slots_for(&main, 0).is_empty());
        let pair = |s: &str, n: &str| (s.to_owned(), n.to_owned());
        assert_eq!(slots_for(&main, 2), vec![pair("a", "x"), pair("a", "y")]);
        assert_eq!(
            slots_for(&main, 3),
            vec![pair("a", "x"), pair("a", "y"), pair("b", "z")]
        );
    }

    const OUT: &[u8] = b"one\r\ntwo\n";

    fn record(id: &str, n: u32) -> StepRecord {
        let out = ordo_exec::process::sha256_hex(OUT);
        let text = format!(
            r#"{{"n":{n},"stage":null,"id":"{id}","type":"run","executor":"x","handoff":"stdin","handoff_sha256":null,"handoff_encoding":null,"io":"pipe","text":"","started":null,"ended":null,"rc_expected":0,"rc":0,"killed":false,"outcome":"passed","reason":null,"locks":[],"normaliser":1,"no_gates":null,"gates":[],"parsed":{{}},"infos":[{{"name":"count","value":"3"}}],"vars":[],"warnings":[],"redactions":{{}},"lossy_chars":0,"artifacts":[],"output":{{"out":{{"bytes":9,"lines":2,"sha256":"{out}"}},"err":{{"bytes":0,"lines":0,"sha256":""}}}}}}"#
        );
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_approve_step_document_holds_what_show_names_d29() {
        let step = ApproveStep {
            id: "ok".into(),
            show: vec![
                "plan.output".into(),
                "plan.infos".into(),
                "gone.gates".into(),
            ],
        };
        let records = vec![record("plan", 1)];
        let output = |n: u32| {
            assert_eq!(n, 1);
            Some(OUT.to_vec())
        };
        let doc = step_document("r-1", &step, "f00d", &records, &output);
        assert!(!super::output_changed(&doc));
        assert_eq!(doc["run"], "r-1");
        assert_eq!(doc["step"], "ok");
        assert_eq!(doc["run_sha256"], "f00d");
        assert_eq!(doc["show"][0]["value"]["text"], "one\ntwo");
        assert_eq!(
            doc["show"][0]["value"]["sha256"],
            ordo_exec::process::sha256_hex(OUT)
        );
        assert_eq!(doc["show"][1]["value"][0]["value"], "3");
        assert_eq!(doc["show"][2]["missing"], "the step did not run");
        assert!(doc["show"][0]["value"].get("note").is_none());
        let mut unfollowed = record("plan", 1);
        unfollowed.warnings.push(ordo_model::record::Warning {
            code: "cursor-unresolved".into(),
            detail: "line 2: a scroll".into(),
        });
        let noted = step_document("r-1", &step, "f00d", &[unfollowed], &output);
        let note = noted["show"][0]["value"]["note"].as_str();
        assert!(note.is_some_and(|n| n.starts_with("cursor-unresolved: line 2: a scroll")));
        let again = step_document("r-1", &step, "f00d", &records, &output);
        assert_eq!(doc.to_string(), again.to_string());
        for changed in [Some(b"one\n".to_vec()), None] {
            let doc = step_document("r-1", &step, "f00d", &records, &|_| changed.clone());
            assert_eq!(doc["show"][0]["changed"], super::OUTPUT_CHANGED);
            assert!(doc["show"][0].get("value").is_none());
            assert!(super::output_changed(&doc));
        }
    }
}
