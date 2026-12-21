//! Agent commands that submit (spec 13.1): `executors`, `pipelines`, `validate`, `submit block`,
//! `submit pipeline`, `withdraw`.
//! None of them executes or approves anything (hard rule 4).

use crate::out::{note, say};
use ordo_exec::visible::field;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use ordo_config::inputs::{check_given, collect_pairs, discover};
use ordo_model::pipeline::{InputValue, Pipeline, StartKind, StartRequest};

use ordo_config::check::{BlockError, check_block, lints};
use ordo_exec::env::resolve_program;
use ordo_model::Submission;
use ordo_store::QueueState;
use serde_json::{Value, json};

use crate::ctx::{self, Project, var};
use crate::exit::{CmdResult, Exit, Fail};

/// Reads `<file|->`.
fn read_input(file: &str) -> Result<String, Fail> {
    if file == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| Fail::new(Exit::Usage, format!("stdin: {e}")))?;
        return Ok(text);
    }
    std::fs::read_to_string(file).map_err(|e| Fail::new(Exit::NotFound, format!("{file}: {e}")))
}

/// Loads and checks a block against the project; prints the lints.
fn checked_block(project: &Project, text: &str) -> Result<Submission, Fail> {
    let block = ordo_config::submission_from_json(text)
        .map_err(|e| Fail::new(Exit::Invalid, format!("submission: {e}")))?;
    match check_block(&project.config, &block) {
        Ok(()) => {}
        Err(BlockError::Invalid(errors)) => {
            return Err(Fail::new(Exit::Invalid, errors.join("; ")));
        }
        Err(BlockError::Forbidden(hits)) => {
            return Err(Fail::new(
                Exit::Policy,
                format!("forbidden: {}", hits.join("; ")),
            ));
        }
    }
    for lint in lints(&project.config, &block.script) {
        let at = lint
            .line
            .map(|l| format!(" (line {l})"))
            .unwrap_or_default();
        note!("ordo: lint {}: {}{at}", lint.severity, field(&lint.message));
    }
    Ok(block)
}

/// `ordo executors [--json]`.
pub fn executors(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let mut list = Vec::new();
    for (name, e) in &project.config.executors {
        list.push(json!({
            "name": name,
            "dialect": e.dialect,
            "os": e.os,
            "target": e.target,
            "handoff": e.handoff,
            "tty": e.handoff == ordo_model::project::Handoff::File,
            "tree": if e.workdir.is_some() { "git" } else { "none" },
            "locks": e.locks,
            "program_resolves": program_resolves(e),
        }));
    }
    if as_json {
        println!("{}", json!({ "schema": 1, "executors": list }));
        return Ok(Exit::Ok);
    }
    for (name, e) in &project.config.executors {
        let tree = if e.workdir.is_some() {
            "git tree"
        } else {
            "no tree"
        };
        say!(
            "{name}: {:?} on {:?}, {:?}, {:?} hand-off, {tree}",
            e.dialect,
            e.os,
            e.target,
            e.handoff
        );
    }
    Ok(Exit::Ok)
}

/// Whether an executor's program resolves on this host; `None` for one of another OS.
pub fn program_resolves(e: &ordo_model::project::Executor) -> Option<bool> {
    (e.os == ordo_exec::env::host_os()).then(|| {
        resolve_program(
            &e.program,
            var("PATH").as_deref(),
            var("PATHEXT").as_deref(),
        )
        .is_some()
    })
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
}

/// D53: the first non-whitespace character after an optional UTF-8 byte order mark decides:
/// `{` is JSON (a block or a start request by its `kind`), anything else TOML (a pipeline when
/// it has a top-level `kind` key, else a project config).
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

/// `ordo validate <file|-> [--kind ...]` (D53).
pub fn validate(flag: Option<&Path>, file: &str, kind: Option<&str>) -> CmdResult {
    let text = read_input(file)?;
    let kind = match kind {
        Some(k) => Kind::parse(k)?,
        None => detect(&text),
    };
    let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if kind == Kind::Project {
        let config = ordo_config::project_from_toml(body)
            .map_err(|e| Fail::new(Exit::Invalid, format!("project config: {e}")))?;
        let errors = ordo_config::check::check_project(&config);
        if !errors.is_empty() {
            return Err(Fail::new(Exit::Invalid, errors.join("; ")));
        }
        say!("valid project config");
        return Ok(Exit::Ok);
    }
    let project = ctx::load_project(flag)?;
    match kind {
        Kind::Block => {
            checked_block(&project, body)?;
            say!("valid");
        }
        Kind::Start => {
            let request = ordo_config::start_from_json(body)
                .map_err(|e| Fail::new(Exit::Invalid, format!("start request: {e}")))?;
            checked_start(&project, &request.pipeline, &request.inputs)?;
            say!("valid start request");
        }
        Kind::Pipeline | Kind::Project => {
            let pipe = ordo_config::pipeline_from_toml(file, body)
                .map_err(|e| Fail::new(Exit::Invalid, format!("pipeline: {e}")))?;
            let (errors, forbid) = ordo_config::pipeline::check_pipeline(
                &project.config,
                &pipe,
                &project.defs.scripts,
            );
            if !errors.is_empty() {
                return Err(Fail::new(Exit::Invalid, errors.join("; ")));
            }
            if !forbid.is_empty() {
                return Err(Fail::new(
                    Exit::Policy,
                    format!("forbidden: {}", forbid.join("; ")),
                ));
            }
            say!("valid pipeline");
        }
    }
    Ok(Exit::Ok)
}

/// Checks a start request's pipeline and given inputs against the definitions (section 7.4):
/// input names, types, string patterns and glob choices; exit 10 otherwise.
fn checked_start<'a>(
    project: &'a Project,
    id: &str,
    given: &BTreeMap<String, InputValue>,
) -> Result<&'a Pipeline, Fail> {
    let loaded = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Fail::new(Exit::Invalid, format!("pipeline {id} is not defined")))?;
    let tree = ctx::definitions_tree(project)?;
    let choices =
        discover(&loaded.pipeline, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
    check_given(&loaded.pipeline, given, &choices)
        .map_err(|e| Fail::new(Exit::Invalid, e.join("; ")))?;
    Ok(&loaded.pipeline)
}

/// `ordo submit pipeline <id> --input k=v... [--context <text>] [--json]`: queues a start
/// request (section 7.4); inputs not given are asked for when the human takes it (D35).
pub fn submit_pipeline(
    flag: Option<&Path>,
    id: &str,
    pairs: &[String],
    context: Option<&str>,
    as_json: bool,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let pipeline = project
        .defs
        .pipelines
        .get(id)
        .ok_or_else(|| Fail::new(Exit::Invalid, format!("pipeline {id} is not defined")))?;
    let inputs =
        collect_pairs(&pipeline.pipeline, pairs).map_err(|e| Fail::new(Exit::Invalid, e))?;
    checked_start(&project, id, &inputs)?;
    let request = StartRequest {
        schema: 1,
        kind: StartKind::Start,
        pipeline: id.to_owned(),
        inputs,
        context: context.map(str::to_owned),
        submitted_by: None,
    };
    let text =
        serde_json::to_string(&request).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    enqueue(&project, &text, as_json)
}

fn enqueue(project: &Project, text: &str, as_json: bool) -> CmdResult {
    let state = ctx::state(project, true, &mut crate::term::Stdio)?;
    let suffix = ordo_store::files::random_hex(2)
        .map_err(|e| Fail::new(Exit::Internal, format!("random: {e}")))?;
    let id = ordo_store::files::new_id('s', jiff::Timestamp::now(), &suffix);
    state
        .store
        .enqueue(&id, text.as_bytes())
        .map_err(|e| Fail::new(Exit::State, format!("queue: {e}")))?;
    if as_json {
        println!("{}", json!({ "schema": 1, "id": id }));
    } else {
        say!("{id}");
        note!(
            "ordo: queued; the human approves with `ordo approve {id}`; follow with `ordo wait {id}`"
        );
    }
    Ok(Exit::Ok)
}

/// `ordo pipelines [--json]`: id, kind, title (untemplated), inputs with types and discovered
/// glob choices, and whether it needs a definitions ref (D33).
pub fn pipelines(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let tree = ctx::definitions_tree(&project)?;
    let from_ref = matches!(project.source, ctx::Source::Ref { .. });
    let mut list = Vec::new();
    for (id, loaded) in &project.defs.pipelines {
        let p = &loaded.pipeline;
        let choices = discover(p, tree.as_ref()).map_err(|e| Fail::new(Exit::Invalid, e))?;
        let inputs: Vec<_> = p
            .inputs
            .iter()
            .map(|(name, spec)| {
                json!({ "name": name, "type": spec.input_type, "multi": spec.multi,
                        "pattern": spec.pattern, "choices": choices.get(name) })
            })
            .collect();
        let command = p
            .inputs
            .values()
            .any(|s| s.choices.as_ref().is_some_and(|c| c.command.is_some()));
        list.push(
            json!({ "id": id, "kind": p.kind, "title": p.title, "path": loaded.path,
                          "inputs": inputs, "needs_definitions_ref": command && !from_ref }),
        );
    }
    if as_json {
        println!("{}", json!({ "schema": 1, "pipelines": list }));
        return Ok(Exit::Ok);
    }
    for p in &list {
        let marker = if p["needs_definitions_ref"] == true {
            "  (needs definitions ref)"
        } else {
            ""
        };
        say!(
            "{}: {}{marker}",
            p["id"].as_str().unwrap_or_default(),
            field(p["title"].as_str().unwrap_or_default())
        );
        for i in p["inputs"].as_array().into_iter().flatten() {
            let choices = i["choices"]
                .as_array()
                .map(|c| {
                    let names: Vec<String> =
                        c.iter().filter_map(Value::as_str).map(field).collect();
                    format!(" [{}]", names.join(", "))
                })
                .unwrap_or_default();
            say!(
                "  input {}: {}{choices}",
                i["name"].as_str().unwrap_or_default(),
                i["type"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(Exit::Ok)
}

/// `ordo submit block <file|->`: checks, then writes the submission into the queue as given.
pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let text = read_input(file)?;
    checked_block(&project, &text)?;
    enqueue(&project, &text, as_json)
}

/// `ordo withdraw <sub-id>`.
pub fn withdraw(flag: Option<&Path>, id: &str) -> CmdResult {
    if !ordo_store::files::is_id('s', id) {
        return Err(Fail::new(
            Exit::Usage,
            format!("{id:?} is not a submission id"),
        ));
    }
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, true, &mut crate::term::Stdio)?;
    match state.store.queue_state(id) {
        QueueState::Queued => {}
        QueueState::Withdrawn => {
            return Err(Fail::new(
                Exit::NotFound,
                format!("{id} is already withdrawn"),
            ));
        }
        QueueState::Taken => {
            return Err(Fail::new(
                Exit::NotFound,
                format!("{id} was taken by the operator client; it can no longer be withdrawn"),
            ));
        }
        QueueState::Absent => {
            return Err(Fail::new(
                Exit::NotFound,
                format!("{id} is not in the queue"),
            ));
        }
    }
    state
        .store
        .withdraw(id)
        .map_err(|_| Fail::new(Exit::NotFound, format!("{id} was taken meanwhile")))?;
    say!("withdrawn {id}");
    Ok(Exit::Ok)
}
