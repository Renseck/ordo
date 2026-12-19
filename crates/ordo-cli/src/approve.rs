//! `ordo approve` in line mode (spec 11, 13.1): crash recovery, the queue, the approval view and
//! its short hash, then the run in this terminal, driven by the engine. Only this command
//! executes, and only after the human typed the hash (hard rule 3); the executed text is the
//! in-memory approved copy.

use std::time::Instant;

use ordo_config::check::{BlockError, check_block};
use ordo_exec::process::sha256_hex;
use ordo_model::ProjectConfig;
use ordo_model::record::{PolicyOutcome, RunState, TreeKind};
use ordo_store::ProjectStore;
use ordo_store::locks::ConsoleLock;
use serde_json::{Value, json};

use crate::ctx::{self, Project, Source};
use crate::driver::{
    Prepared, created_fields, execute, internal, prepare, print_gates, redact_rules,
};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, event, now};
use crate::term::{self, Line, Term};
use crate::trees::tree_kind;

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
    for t in p.trees.iter().filter(|t| !t.gitlinks.is_empty()) {
        println!(
            "gitlinks of {} (submodules are not pinned, D61): {}",
            t.executor,
            t.gitlinks.join(", ")
        );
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
