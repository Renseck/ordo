//! Agent commands that submit (spec 13.1): `executors`, `validate`, `submit block`, `withdraw`.
//! None of them executes or approves anything (hard rule 4).

use std::io::Read;
use std::path::Path;

use ordo_config::check::{BlockError, check_block, lints};
use ordo_exec::env::resolve_program;
use ordo_model::Submission;
use ordo_store::QueueState;
use serde_json::json;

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
        eprintln!("ordo: lint {}: {}{at}", lint.severity, lint.message);
    }
    Ok(block)
}

/// `ordo executors [--json]`.
pub fn executors(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let path = var("PATH");
    let ext = var("PATHEXT");
    let mut list = Vec::new();
    for (name, e) in &project.config.executors {
        let native = e.os == ordo_exec::env::host_os();
        let resolves =
            native.then(|| resolve_program(&e.program, path.as_deref(), ext.as_deref()).is_some());
        list.push(json!({
            "name": name,
            "dialect": e.dialect,
            "os": e.os,
            "target": e.target,
            "handoff": e.handoff,
            "tty": e.handoff == ordo_model::project::Handoff::File,
            "tree": if e.workdir.is_some() { "git" } else { "none" },
            "locks": e.locks,
            "program_resolves": resolves,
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
        println!(
            "{name}: {:?} on {:?}, {:?}, {:?} hand-off, {tree}",
            e.dialect, e.os, e.target, e.handoff
        );
    }
    Ok(Exit::Ok)
}

/// `ordo validate <file|->`.
pub fn validate(flag: Option<&Path>, file: &str) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let text = read_input(file)?;
    checked_block(&project, &text)?;
    println!("valid");
    Ok(Exit::Ok)
}

/// `ordo submit block <file|->`: checks, then writes the submission into the queue as given.
pub fn submit_block(flag: Option<&Path>, file: &str, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let text = read_input(file)?;
    checked_block(&project, &text)?;
    let state = ctx::state(&project, true)?;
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
        println!("{id}");
        eprintln!(
            "ordo: queued; the human approves with `ordo approve {id}`; follow with `ordo wait {id}`"
        );
    }
    Ok(Exit::Ok)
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
    let state = ctx::state(&project, true)?;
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
    println!("withdrawn {id}");
    Ok(Exit::Ok)
}
