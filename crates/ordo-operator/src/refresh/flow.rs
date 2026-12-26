//! A refresh from the choice of its probes to its last run (spec 16.2, 16.5): the human reads one
//! document and types one hash; then the runs go one after another, each on its own.

use ordo_model::refresh::RefreshOutcome;
use ordo_store::ProjectStore;

use crate::ctx::Project;
use crate::exit::{CmdResult, Exit, Fail};
use crate::human::{Human, Kind, Line, Phase, Sink, Subject, ask, operator};
use crate::out::{note, say};
use crate::pipeline::{self, PPrepared};
use crate::prun::{self, Approved};
use crate::refresh::prepare::{self, Prepared};
use crate::refresh::{Refresh, approval_text, named, runs_text};
use crate::requests::Attended;
use crate::runs::{self, INTERNAL_ERROR};
use crate::session::Session;

/// `ordo refresh [<probe>...]` in line mode.
pub fn refresh<H: Human>(
    flag: Option<&std::path::Path>,
    probes: &[String],
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let (s, mut human) = crate::approve::session(flag, out, human)?;
    s.flow(&mut human, |store, human| run(&s, store, probes, human))
}

/// Refreshes `probes`, or every probe, to the end of the last run.
pub(crate) fn run<H: Human>(
    s: &Session,
    store: &ProjectStore,
    probes: &[String],
    human: &mut Attended<H>,
) -> CmdResult {
    let project = s.read_definitions()?;
    human.definitions(&project.config);
    let chosen = prepare::choose(&project, probes)?;
    if chosen.is_empty() {
        say!(human, "no probe is defined");
        return Ok(Exit::Ok);
    }
    let _held = crate::interrupts::hold();
    let refresh = match prepare::prepare(&project, store, &s.checks, &chosen, human)? {
        Prepared::Refresh(refresh) => *refresh,
        Prepared::AllLeftOut => {
            say!(human, "every probe was left out; {UNCHANGED}");
            return Ok(Exit::Rejected);
        }
        Prepared::Stopped => {
            say!(human, "declined; {UNCHANGED}");
            return Ok(Exit::Rejected);
        }
    };
    human.phase(Phase::Approval);
    human.view(true);
    refresh.show(&project, human);
    human.view(false);
    if refresh.runs.is_empty() {
        add_line(store, &refresh, RefreshOutcome::NothingPrepared)?;
        say!(
            human,
            "no run could be prepared, so there is nothing to approve"
        );
        return Ok(Exit::Failed);
    }
    if !approved(&refresh, &project, human) {
        prepare::drop_runs(&project, store, &refresh.runs, "declined")?;
        add_line(store, &refresh, RefreshOutcome::Declined)?;
        say!(human, "declined; {UNCHANGED}");
        return Ok(Exit::Rejected);
    }
    // Before anything is created: the line names what may be there after a crash (D146).
    if let Err(fail) = add_line(store, &refresh, RefreshOutcome::Approved) {
        prepare::drop_runs(&project, store, &refresh.runs, INTERNAL_ERROR)?;
        return Err(fail);
    }
    human.refreshes(&refresh.document);
    let created = create(&project, store, &refresh)?;
    run_all(s, store, &project, &refresh, created, human)
}

const UNCHANGED: &str = "no probe's result changes";

/// Adds the line of this refresh to the history. Without it nothing may start.
fn add_line(store: &ProjectStore, r: &Refresh, outcome: RefreshOutcome) -> Result<(), Fail> {
    store
        .append_refresh(&r.line(outcome, operator()))
        .map_err(|e| {
            let path = store.refreshes_path();
            let why = format!("{}: {e}; nothing was started", path.display());
            Fail::new(Exit::State, why)
        })
}

/// Asks for the hash of the document. `v <number>` shows that run in full and asks again.
fn approved(refresh: &Refresh, project: &Project, human: &mut dyn Human) -> bool {
    let subject = Subject {
        run: None,
        sha256: Some(refresh.sha256.clone()),
    };
    let prompt = format!(
        "approve {}: type the first 8 hex digits of the refresh document sha256, v <number> to see a run in full, or n to decline: ",
        runs_text(refresh.runs.len())
    );
    loop {
        let Line::Text(text) = ask(human, Kind::RunHash, &subject, &prompt) else {
            return false;
        };
        let text = text.trim();
        if Some(text) == refresh.sha256.get(..8) {
            return true;
        }
        if matches!(text, "n" | "N" | "no") {
            return false;
        }
        let Some(number) = text.strip_prefix("v ") else {
            say!(human, "that is not the refresh document's hash");
            continue;
        };
        let n = number.trim().parse::<usize>().ok();
        let run = n.and_then(|n| refresh.runs.get(n.checked_sub(1)?));
        match run {
            Some(p) => {
                let (n, of) = (n.unwrap_or_default(), refresh.runs.len());
                let title = format!("run {n} of {of} in full: {}", p.run_id);
                human.in_full(&title, &approval_text(p, project));
            }
            None => say!(human, "there is no run with that number"),
        }
    }
}

/// Puts every run on disk with its approval and the refresh document. None has started yet, so
/// what a crash leaves tells which ones never did.
pub(super) fn create(
    project: &Project,
    store: &ProjectStore,
    refresh: &Refresh,
) -> Result<Vec<Approved>, Fail> {
    let one = |p| prun::approve(project, store, p, Some(&refresh.text));
    refresh.runs.iter().map(one).collect()
}

/// The reason of a run that did not start because the whole refresh was cancelled.
pub const CANCELLED: &str = "refresh-cancelled";

/// Runs them one after another (D151). What becomes of one does not stop the next (D152).
pub(super) fn run_all<H: Human>(
    s: &Session,
    store: &ProjectStore,
    project: &Project,
    refresh: &Refresh,
    created: Vec<Approved>,
    human: &mut Attended<H>,
) -> CmdResult {
    human.runs_a_refresh();
    let mut ends = Vec::new();
    let of = refresh.runs.len();
    let entries = refresh.document.runs.iter();
    for ((p, entry), created) in refresh.runs.iter().zip(entries).zip(created) {
        let (run, what) = (&entry.run, named(&entry.probe, entry.value.as_deref()));
        human.at_run(Some(run));
        say!(human, "=== {what} ({} of {of}): {run}", ends.len() + 1);
        let end = |human: &mut Attended<H>| {
            // `ordo cancel` names a run that waits for its turn too.
            let reason = match human.refresh_cancelled() {
                true => Some(CANCELLED),
                false => human.cancel_request(run).then_some("cancelled"),
            };
            if let Some(reason) = reason {
                human.cancelled(run);
                return prun::never_started(project, store, p, &s.table, created, reason, human);
            }
            if !pinned(p, &entry.approval_sha256, project) {
                return changed(store, project, run, human);
            }
            prun::run(project, store, p, &s.table, created, human)
        };
        ends.push(s.contained(human, run, end)?);
    }
    human.at_run(None);
    Ok(exit(
        &ends,
        human.refresh_cancelled(),
        !refresh.missing.is_empty(),
    ))
}

/// Whether the document in memory still is the one that the refresh document pins.
fn pinned(p: &PPrepared, sha256: &str, project: &Project) -> bool {
    let doc = pipeline::document(p, project).to_string();
    ordo_exec::process::sha256_hex(doc.as_bytes()) == sha256
}

/// Ends a run whose document in memory changed: what would run is not what was approved.
fn changed(
    store: &ProjectStore,
    project: &Project,
    run: &str,
    human: &mut dyn Human,
) -> Result<Exit, Fail> {
    let failed = crate::driver::internal("journal");
    let events = store.events(run).map_err(&failed)?;
    let (_, recorded) = runs::interrupt(store, &project.config.id, run, &events, INTERNAL_ERROR)
        .map_err(&failed)?;
    recorded.map_err(crate::driver::internal("record"))?;
    note!(
        human,
        "ordo: {run}: interrupted ({INTERNAL_ERROR}): its approval document changed since it was shown"
    );
    Ok(Exit::Interrupted)
}

/// The exit code of a refresh whose runs ended so (spec 13.1).
fn exit(ends: &[Exit], cancelled: bool, missing: bool) -> Exit {
    if ends.contains(&Exit::Interrupted) {
        return Exit::Interrupted;
    }
    if cancelled {
        return Exit::Cancelled;
    }
    match missing || ends.iter().any(|e| *e != Exit::Ok) {
        true => Exit::Failed,
        false => Exit::Ok,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_code_is_the_first_that_applies() {
        let ok = [Exit::Ok, Exit::Ok];
        assert_eq!(exit(&ok, false, false), Exit::Ok);
        assert_eq!(exit(&ok, false, true), Exit::Failed);
        let one = [Exit::Ok, Exit::Cancelled];
        assert_eq!(exit(&one, false, false), Exit::Failed);
        assert_eq!(exit(&one, true, true), Exit::Cancelled);
        let all = [Exit::Failed, Exit::Interrupted, Exit::Ok];
        assert_eq!(exit(&all, true, true), Exit::Interrupted);
    }
}
