//! Agent commands that submit (spec 13.1): `executors`, `pipelines`, `validate`, `submit block`,
//! `submit pipeline`, `withdraw`.
//! None of them executes or approves anything (hard rule 4).

use crate::out::{note, say};
use ordo_exec::visible::field;
use std::io::Read;
use std::path::Path;

use ordo_config::inputs::collect_pairs;
use ordo_model::facts::TreeKind;
use ordo_model::pipeline::{StartKind, StartRequest};
use ordo_model::record::ApprovalLint;
use ordo_operator::facts::{self, Kind};
use ordo_store::QueueState;
use serde_json::json;

use crate::ctx::{self, Project};
use crate::exit::{CmdResult, Exit, Fail};
use crate::read::print_json;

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

/// Prints a block's lints on stderr.
fn print_lints(lints: &[ApprovalLint]) {
    for lint in lints {
        let at = lint
            .line
            .map(|l| format!(" (line {l})"))
            .unwrap_or_default();
        note!("ordo: lint {}: {}{at}", lint.severity, field(&lint.message));
    }
}

/// `ordo executors [--json]`.
pub fn executors(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let facts = facts::executors(&project);
    if as_json {
        return print_json(serde_json::to_value(&facts));
    }
    for e in &facts.executors {
        let tree = match e.tree {
            TreeKind::Git => "git tree",
            TreeKind::None => "no tree",
        };
        say!(
            "{}: {:?} on {:?}, {:?}, {:?} hand-off, {tree}",
            e.name,
            e.dialect,
            e.os,
            e.target,
            e.handoff
        );
    }
    Ok(Exit::Ok)
}

/// `ordo validate <file|-> [--kind ...]` (D53).
pub fn validate(flag: Option<&Path>, file: &str, kind: Option<&str>) -> CmdResult {
    let text = read_input(file)?;
    let kind = match kind {
        Some(k) => Kind::parse(k)?,
        None => Kind::detect(&text),
    };
    let lints = facts::validate(&mut || ctx::load_project(flag), file, &text, kind)?;
    print_lints(&lints);
    say!(
        "{}",
        match kind {
            Kind::Block => "valid",
            Kind::Start => "valid start request",
            Kind::Pipeline => "valid pipeline",
            Kind::Project => "valid project config",
        }
    );
    Ok(Exit::Ok)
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
    facts::checked_start(&project, id, &inputs)?;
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
    let facts = facts::pipelines(&project)?;
    if as_json {
        return print_json(serde_json::to_value(&facts));
    }
    for p in &facts.pipelines {
        let marker = if p.needs_definitions_ref {
            "  (needs definitions ref)"
        } else {
            ""
        };
        say!("{}: {}{marker}", p.id, field(&p.title));
        for i in &p.inputs {
            let choices = i.choices.as_ref().map(|c| {
                let names: Vec<String> = c.iter().map(|v| field(v)).collect();
                format!(" [{}]", names.join(", "))
            });
            say!(
                "  input {}: {}{}",
                i.name,
                i.input_type.as_str(),
                choices.unwrap_or_default()
            );
        }
    }
    Ok(Exit::Ok)
}

/// `ordo submit block <file|->`: checks, then writes the submission into the queue as given.
pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let text = read_input(file)?;
    let (_, lints) = facts::checked_block(&project, &text)?;
    print_lints(&lints);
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
