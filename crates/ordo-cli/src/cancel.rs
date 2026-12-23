//! `ordo cancel <id>` (spec 11.5, D107): asks the operator client that runs `<id>` to cancel it,
//! and waits for the run to end. It kills nothing itself.

use std::io::IsTerminal;
use std::path::Path;
use std::time::{Duration, Instant};

use ordo_operator::human::{self, Human};
use ordo_store::cancel::{FinallyStep, Request, SCHEMA};
use ordo_store::locks::console_lock_free;
use ordo_store::view::{
    CANCEL_REQUESTED, Observed, cancelled_before, ended, finally_step, observe,
};
use ordo_store::{Event, ProjectStore, QueueState};
use serde_json::Value;

use ordo_exec::visible::field;

use crate::exit::{CmdResult, Exit, Fail};
use crate::out::{note, say};
use crate::term::{Stdio, Term};

/// `ordo cancel <id> [--timeout <dur>]`; the agent-context check is the caller's.
pub fn cancel(flag: Option<&Path>, id: &str, timeout: Option<&str>) -> CmdResult {
    let limit = timeout
        .map(ordo_config::check::parse_duration)
        .transpose()
        .map_err(|e| Fail::new(Exit::Usage, format!("--timeout: {e}")))?;
    let project = crate::ctx::load_project(flag)?;
    let state = crate::ctx::state(&project, true, &mut Stdio)?;
    if !ordo_store::statedir::locks_observable(&state.facts, &state.resolved) {
        return Err(Fail::new(
            Exit::State,
            "locks do not cross WSL and Windows (D15): run ordo cancel where the state dir is local",
        ));
    }
    let store = state.store;
    let target = target(&store, id)?;
    let events = store.events(&target).unwrap_or_default();
    if ended(&events).is_some() {
        let seen = observe(&store, true, &target, false)?;
        print(&seen)?;
        return Ok(seen.exit.unwrap_or(Exit::Ok));
    }
    if console_lock_free(store.dir()).map_err(|e| Fail::new(Exit::State, e.to_string()))? {
        note!("ordo: operator client not running; outcome recorded at next console start");
        return Ok(Exit::Interrupted);
    }
    // Ctrl-C arrives as a key or as a signal; either way it only ends the wait.
    ordo_exec::install_interrupts();
    let _held = ordo_operator::interrupts::hold();
    let mut term = Term::start();
    let step = finally_step(&events);
    if !human::ask_yes(&mut term, &question(&target, step.as_ref(), &events)) {
        return Ok(Exit::Ok);
    }
    let request = Request {
        schema: SCHEMA,
        id: target.clone(),
        at: ordo_operator::runs::now(),
        by: user(),
        pid: std::process::id(),
        tty: tty_name(),
        step,
    };
    store
        .request_cancel(&request)
        .map_err(|e| Fail::new(Exit::State, format!("the cancel request: {e}")))?;
    say!("cancel requested; waiting for the run to end");
    wait(&store, &request, limit, &mut term)
}

/// What `ordo cancel` asks: in the finally phase, about the step the run is at.
fn question(target: &str, step: Option<&FinallyStep>, events: &[Event]) -> String {
    let before = if cancelled_before(events) {
        " and was already cancelled"
    } else {
        ""
    };
    let Some(s) = step else {
        return match before {
            "" => format!("cancel the run {target}? [y/N] "),
            _ => format!("the run {target} was already cancelled; cancel the run again? [y/N] "),
        };
    };
    format!(
        "the run {target} is in its finally phase{before}; cancel its finally step {} ({})? [y/N] ",
        field(&s.id),
        s.n
    )
}

/// The run `id` names, or the submission itself while the operator client has it and no run
/// exists yet. Exit 12 for anything there is no run of.
fn target(store: &ProjectStore, id: &str) -> Result<String, Fail> {
    if ordo_store::files::is_id('r', id) && store.run_dir(id).is_dir() {
        return Ok(id.to_owned());
    }
    if !ordo_store::files::is_id('s', id) {
        return Err(Fail::new(Exit::NotFound, format!("{id}: no such run")));
    }
    // The queue first: a submission taken between the two reads has its run in the second.
    let queued = store.queue_state(id);
    let run = store
        .run_for_submission(id)
        .map_err(|e| Fail::new(Exit::State, e.to_string()))?;
    match (run, queued) {
        (Some(run), _) => Ok(run),
        (None, QueueState::Taken) => Ok(id.to_owned()),
        (None, QueueState::Queued) => Err(Fail::new(
            Exit::NotFound,
            format!("{id} is queued and has no run to cancel; `ordo withdraw {id}` removes it"),
        )),
        (None, _) => Err(Fail::new(
            Exit::NotFound,
            format!("{id}: no such run or submission"),
        )),
    }
}

/// Waits for the end as `ordo wait` does, telling once when the request was not applied.
fn wait(
    store: &ProjectStore,
    request: &Request,
    limit: Option<Duration>,
    term: &mut Term,
) -> CmdResult {
    let started = Instant::now();
    let mut told = false;
    loop {
        let o = observe(store, true, &request.id, false)?;
        if !told && let Some(why) = not_applied(store, request, &o) {
            note!(
                "ordo: the cancel request was not applied: {}; still waiting for the run to end",
                field(&why)
            );
            told = true;
        }
        if let Some(exit) = o.exit {
            store.withdraw_cancel(request);
            print(&o)?;
            return Ok(exit);
        }
        let stopped = term.interrupted();
        if stopped {
            note!("ordo: stopped waiting; the cancel request stays");
        }
        if stopped || limit.is_some_and(|l| started.elapsed() >= l) {
            print(&o)?;
            return Ok(Exit::Timeout);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Why the operator client did not apply this very request, from the run's journal.
fn not_applied(store: &ProjectStore, r: &Request, o: &Observed) -> Option<String> {
    let events = store.events(o.facts.run.as_deref()?).ok()?;
    let mine = events.iter().find(|e| {
        e.ev == CANCEL_REQUESTED
            && e.str_field("at") == Some(&r.at)
            && e.fields.get("pid").and_then(Value::as_u64) == Some(u64::from(r.pid))
    })?;
    if mine.fields.get("applied").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    Some(mine.str_field("reason").unwrap_or("no reason").to_owned())
}

fn print(o: &Observed) -> CmdResult {
    crate::read::print_observed(&o.facts, false)
}

fn user() -> String {
    crate::ctx::var("USERNAME")
        .or_else(|| crate::ctx::var("USER"))
        .unwrap_or_else(|| "unknown".into())
}

/// The terminal's name, where the OS gives one.
fn tty_name() -> Option<String> {
    if !cfg!(unix) || !std::io::stdin().is_terminal() {
        return None;
    }
    let path = std::fs::read_link("/proc/self/fd/0").ok()?;
    Some(path.to_string_lossy().into_owned())
}
