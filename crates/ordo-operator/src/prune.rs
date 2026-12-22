//! `ordo prune` (spec 12.5, D120): runs past `[retention]` are offered as one list; for each, the
//! artifact directories its approval document names go first, `runs/<id>/` last, so a failure
//! keeps the record that says what is left.

use ordo_exec::artifacts::{self, Deletion};
use ordo_model::ProjectConfig;
use ordo_model::project::{Executor, Retention};
use ordo_model::record::{RunRecord, RunState};
use ordo_store::ProjectStore;

use crate::ctx;
use crate::driver::internal;
use crate::exit::{CmdResult, Exit, Fail};
use crate::human::{Human, Sink, Subject, yes};
use crate::out::{note, say};
use crate::recovery;

/// A run to prune: the executors, as approved, under whose `console_root` it may have a
/// directory.
struct Offer {
    run: String,
    executors: Vec<Executor>,
}

/// What `ordo prune` offers, and how many runs past `[retention]` it cannot.
#[derive(Default)]
pub(crate) struct List {
    offers: Vec<Offer>,
    kept: usize,
}

/// `ordo prune`: offers runs past `[retention]` for deletion; without `[retention]` nothing is
/// offered.
pub fn prune<H: Human>(
    flag: Option<&std::path::Path>,
    out: &mut dyn Sink,
    human: impl FnOnce() -> H,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    if project.config.retention.is_none() {
        no_retention(out);
        return Ok(Exit::Ok);
    }
    let store = ctx::state(&project, true, out)?.store;
    let list = list(&project.config, &store, out)?;
    if list.offers.is_empty() {
        return done(list.kept);
    }
    list.ask(&store, &mut human())
}

fn no_retention(out: &mut dyn Sink) {
    say!(
        out,
        "no [retention] in the project config: nothing is offered for pruning"
    );
}

/// Shows what can be pruned, and what is kept and why.
pub(crate) fn list(
    config: &ProjectConfig,
    store: &ProjectStore,
    out: &mut dyn Sink,
) -> Result<List, Fail> {
    let mut list = List::default();
    let Some(retention) = &config.retention else {
        no_retention(out);
        return Ok(list);
    };
    for (run, record) in past(store, retention)? {
        match approved_executors(store, &run, &record) {
            Ok(executors) => list.offers.push(Offer { run, executors }),
            Err(why) => {
                list.kept += 1;
                note!(out, "ordo: {run} is kept: {why}");
            }
        }
    }
    if list.offers.is_empty() {
        say!(out, "nothing to prune");
    }
    for o in &list.offers {
        say!(out, "{}", o.run);
        for dir in o.dirs() {
            say!(out, "  artifacts {dir}");
        }
    }
    Ok(list)
}

impl List {
    /// Deletes the runs on the list after a yes.
    pub(crate) fn ask(self, store: &ProjectStore, human: &mut dyn Human) -> CmdResult {
        let List { offers, mut kept } = self;
        if offers.is_empty() {
            return done(kept);
        }
        let question = format!("delete these {} runs? [y/N] ", offers.len());
        if !yes(human, &Subject::none(), &question) {
            return done(kept);
        }
        let mut pruned = 0;
        for o in &offers {
            match o.delete(store) {
                Ok(()) => pruned += 1,
                Err(why) => {
                    kept += 1;
                    note!(human, "ordo: {} is kept: {why}", o.run);
                }
            }
        }
        say!(human, "pruned {pruned}");
        done(kept)
    }
}

fn done(kept: usize) -> CmdResult {
    if kept == 0 {
        return Ok(Exit::Ok);
    }
    Err(Fail::new(
        Exit::State,
        format!("{kept} runs past [retention] could not be pruned"),
    ))
}

/// The runs past `[retention]`, oldest first, with their records.
fn past(store: &ProjectStore, retention: &Retention) -> Result<Vec<(String, RunRecord)>, Fail> {
    let mut runs = store.runs().map_err(internal("runs"))?;
    let named = store.obligation_runs().map_err(internal("obligations"))?;
    let now = jiff::Timestamp::now();
    runs.truncate(runs.len().saturating_sub(retention.keep_min_runs as usize));
    let mut out = Vec::new();
    for run in runs {
        if named.contains(&run) {
            continue;
        }
        let Ok(Some(record)) = store.read_record(&run) else {
            continue;
        };
        let ended = record.ended.as_deref().unwrap_or_default();
        let Ok(ended) = ended.parse::<jiff::Timestamp>() else {
            continue;
        };
        let days = if record.state == RunState::Failed {
            retention.keep_failed_days
        } else {
            retention.keep_days
        };
        if now.duration_since(ended).as_secs() / 86_400 >= i64::from(days) {
            out.push((run, record));
        }
    }
    Ok(out)
}

/// The executors with `[artifacts]` in the run's stored approval document, never from the
/// current config (D85). A run without a stored document has none, unless its record names
/// artifacts: then what to delete is unknown.
fn approved_executors(
    store: &ProjectStore,
    run: &str,
    record: &RunRecord,
) -> Result<Vec<Executor>, String> {
    let stored = store
        .read_approval(run)
        .map_err(|e| format!("approval.json: {}", e.kind()))?;
    if stored.is_none() {
        let mut steps = record.steps.iter().chain(&record.finally);
        if steps.any(|s| !s.artifacts.is_empty()) {
            return Err("it has artifacts, but no approval.json says where".into());
        }
        return Ok(Vec::new());
    }
    let events = store
        .events(run)
        .map_err(|e| format!("journal unreadable: {e}"))?;
    let targets = recovery::targets(store, run, &events)?;
    let with_artifacts = |e: &Executor| e.artifacts.is_some();
    Ok(targets
        .executors
        .into_values()
        .filter(with_artifacts)
        .collect())
}

impl Offer {
    /// The run's artifact directories that are there now, for the list.
    fn dirs(&self) -> Vec<String> {
        let mut dirs: Vec<String> = self
            .executors
            .iter()
            .filter_map(|e| e.artifacts.as_ref())
            .filter(|a| matches!(artifacts::run_dir(&a.console_root, &self.run), Ok(Some(_))))
            .map(|a| artifacts::executor_dir(&a.console_root, &self.run))
            .collect();
        dirs.sort();
        dirs.dedup();
        dirs
    }

    /// The artifact directories first, then `runs/<id>/`.
    fn delete(&self, store: &ProjectStore) -> Result<(), String> {
        let failed: Vec<String> = self
            .executors
            .iter()
            .filter_map(|e| match crate::artifacts::delete_run_dir(e, &self.run) {
                Deletion::Failed(why) => Some(why),
                Deletion::Deleted | Deletion::AlreadyAbsent => None,
            })
            .collect();
        if !failed.is_empty() {
            return Err(failed.join("; "));
        }
        std::fs::remove_dir_all(store.run_dir(&self.run)).map_err(|e| format!("runs/: {e}"))
    }
}
