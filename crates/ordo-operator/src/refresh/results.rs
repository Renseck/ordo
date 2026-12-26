//! Which attempt of a probe and value counts, and whether it is stale (spec 16.7, D154). The one
//! implementation for the console's page and `ordo status --probes`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use jiff::Timestamp;
use ordo_config::inputs::discover;
use ordo_model::facts::{OperatorClient, Unreadable};
use ordo_model::pipeline::{Pipeline, PipelineKind};
use ordo_model::record::{ProbeRef, RunKind, RunState};
use ordo_model::refresh::{HistoryError, Listed, ProbeState, RefreshLine, RefreshOutcome, Stale};
use ordo_store::{Event, ProjectStore};
use serde_json::Value;

use crate::ctx::{self, Project};
use crate::pipeline::definition_sha256;
use crate::runs::{ended, probe_of, refresh_of};

/// A run of a probe, as its journal and record have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeRun {
    /// The run.
    pub run: String,
    /// The probe.
    pub probe: ProbeRef,
    /// The refresh its approval names; `None` before the approval.
    pub refresh: Option<String>,
    /// How it ended; `None` while it has not.
    pub end: Option<RunState>,
    /// Why it ended.
    pub reason: Option<String>,
    /// When its first step was up, after the locks; `None` while no step has started.
    pub started: Option<String>,
    /// When it ended.
    pub ended: Option<String>,
}

/// The values of a probe as they can be found without running anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Values {
    /// It has no `for_each`.
    One,
    /// From a glob.
    Listed(Vec<String>),
    /// From a command, which only a refresh runs.
    Command,
    /// The glob failed, and why.
    Failed(String),
}

/// A probe as it is defined now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defined {
    /// Its pipeline id.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Its `stale_after`.
    pub stale_after: String,
    /// The sha256 of the definition.
    pub definition_sha256: String,
    /// Its values.
    pub values: Values,
}

/// What the results are worked out from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// The history, oldest first.
    pub history: Result<Vec<RefreshLine>, HistoryError>,
    /// The runs of probes, by run id.
    pub runs: BTreeMap<String, ProbeRun>,
    /// The runs that cannot be read.
    pub unreadable: Vec<Unreadable>,
    /// Whether the operator client lives.
    pub client: OperatorClient,
}

/// One attempt at a probe and value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    /// Its refresh.
    pub refresh: Option<String>,
    /// Whether a line of the history names it.
    pub in_history: bool,
    /// Its run, when one was made for it.
    pub run: Option<String>,
    /// What it came to.
    pub state: ProbeState,
    /// Why, as a code.
    pub reason: Option<String>,
    /// When it started.
    pub started: Option<String>,
    /// When it ended.
    pub ended: Option<String>,
    /// The definition it ran.
    pub definition_sha256: Option<String>,
}

/// The result of one probe and value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    /// The value; `None` without `for_each`, or when no value is known.
    pub value: Option<String>,
    /// Whether it is still a value of the probe.
    pub listed: Listed,
    /// For a value of a command: when a refresh found it last.
    pub last_seen: Option<String>,
    /// The newest attempt, which counts.
    pub newest: Option<Attempt>,
    /// The one before it.
    pub previous: Option<Attempt>,
    /// How long ago the newest one started.
    pub age_seconds: Option<i64>,
    /// Why it is stale; empty when it is not.
    pub stale_because: Vec<Stale>,
}

/// The results of one probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResults {
    /// Its pipeline id.
    pub id: String,
    /// The definition; `None` for one that is no longer defined.
    pub defined: Option<Defined>,
    /// Per value, in byte order.
    pub results: Vec<ProbeResult>,
}

/// The probes of `project`. Nothing is run.
pub fn defined(project: &Project) -> Vec<Defined> {
    let tree = ctx::definitions_tree(project).map_err(|f| f.message);
    let values = |p: &Pipeline| {
        let Some(input) = &p.for_each else {
            return Values::One;
        };
        if ordo_config::inputs::is_command(p, input) {
            return Values::Command;
        }
        let found = match &tree {
            Ok(tree) => discover(p, tree.as_ref()),
            Err(e) => Err(e.clone()),
        };
        match found {
            Ok(mut found) => Values::Listed(found.remove(input).unwrap_or_default()),
            Err(e) => Values::Failed(e),
        }
    };
    let probes = project.defs.pipelines.values();
    let probes = probes.filter(|l| l.pipeline.kind == PipelineKind::Probe);
    probes
        .map(|l| Defined {
            id: l.pipeline.id.clone(),
            title: l.pipeline.title.clone(),
            stale_after: l.pipeline.stale_after.clone().unwrap_or_default(),
            definition_sha256: definition_sha256(project, l),
            values: values(&l.pipeline),
        })
        .collect()
}

/// Reads a run; `None` when it is not one of a probe.
fn probe_run(store: &ProjectStore, run: &str) -> Result<Option<ProbeRun>, String> {
    let events = store.events(run).map_err(|e| format!("journal: {e}"))?;
    let created = events.first().filter(|e| e.ev == "created");
    let field = |k: &str| created.and_then(|e| e.fields.get(k)).cloned();
    let kind = field("kind").and_then(|v| serde_json::from_value(v).ok());
    if kind != Some(RunKind::Probe) {
        return Ok(None);
    }
    let probe = probe_of(&events).ok_or("journal: it does not name its probe")?;
    // Its gates and infos are in there: without it the attempt says nothing.
    store.read_record(run).map_err(|e| format!("record: {e}"))?;
    let end = ended(&events);
    let state = end.map(|e| {
        let state = e.str_field("state").unwrap_or_default();
        serde_json::from_value(Value::String(state.into())).unwrap_or(RunState::Failed)
    });
    Ok(Some(ProbeRun {
        run: run.to_owned(),
        probe,
        refresh: refresh_of(&events).map(|r| r.id),
        end: state,
        reason: end.and_then(|e| e.str_field("reason")).map(str::to_owned),
        started: started(&events),
        ended: end.map(|e| e.t.clone()),
    }))
}

/// When a run started: its first tree check, right before its first step, and only once a step
/// started. The command that gave the values ran in this run before the approval, with a tree check of
/// its own (D149): that is no start, and neither is the check of a clean-up. Without a check of its
/// own the run started with the step.
fn started(events: &[Event]) -> Option<String> {
    let approved = events.iter().position(|e| e.ev == "approved")?;
    let run = &events[approved..];
    let step = run.iter().position(|e| e.ev == "step-started")?;
    let check = run[..step].iter().find(|e| e.ev == "tree-checked");
    Some(check.unwrap_or(&run[step]).t.clone())
}

/// Reads the history and the runs. `client` was observed before: a run that ends in between is
/// then read as ended, and never as one whose client died.
pub fn look(store: &ProjectStore, client: OperatorClient) -> Look {
    let mut look = Look {
        history: Ok(Vec::new()),
        runs: BTreeMap::new(),
        unreadable: Vec::new(),
        client,
    };
    match store.runs() {
        Ok(runs) => runs.iter().for_each(|run| look.read(store, run)),
        Err(e) => look.unreadable.push(Unreadable {
            run: None,
            detail: format!("runs: {e}"),
        }),
    }
    // After the runs: the line of a refresh is there before its first run is.
    let lacks = |what: &str| HistoryError {
        path: store.refreshes_path().to_string_lossy().into_owned(),
        line: None,
        problem: format!("it {what}, and runs of a refresh exist"),
    };
    let refreshed = look.runs.values().any(|r| r.refresh.is_some());
    look.history = match store.refreshes() {
        Ok(None) if refreshed => Err(lacks("is missing")),
        Ok(Some(lines)) if refreshed && lines.is_empty() => Err(lacks("has no line")),
        read => read.map(Option::unwrap_or_default),
    };
    let named = look.history.iter().flatten().filter(|l| approved(l));
    let named: Vec<String> = named.flat_map(|l| &l.runs).map(|r| r.run.clone()).collect();
    for run in named {
        if !look.runs.contains_key(&run) && store.run_dir(&run).is_dir() {
            look.read(store, &run);
        }
    }
    look
}

fn approved(line: &RefreshLine) -> bool {
    line.outcome == RefreshOutcome::Approved
}

/// An attempt with the probe it is for; `value` is `None` too when it is for every value.
struct Of {
    probe: String,
    value: Option<String>,
    every: bool,
    attempt: Attempt,
}

impl Look {
    fn read(&mut self, store: &ProjectStore, run: &str) {
        match probe_run(store, run) {
            Ok(Some(r)) => {
                self.runs.insert(run.to_owned(), r);
            }
            Ok(None) => {}
            Err(_) if self.cannot_read(run) => {}
            Err(detail) => self.unreadable.push(Unreadable {
                run: Some(run.to_owned()),
                detail,
            }),
        }
    }

    fn cannot_read(&self, run: &str) -> bool {
        self.unreadable
            .iter()
            .any(|u| u.run.as_deref() == Some(run))
    }

    fn state(&self, r: &ProbeRun) -> ProbeState {
        match (r.end, self.client) {
            (Some(RunState::Succeeded), _) => ProbeState::Succeeded,
            (Some(RunState::Cancelled | RunState::Interrupted), _) if r.started.is_none() => {
                ProbeState::NotRun
            }
            (Some(RunState::Cancelled), _) => ProbeState::Cancelled,
            (Some(RunState::Interrupted), _) => ProbeState::Interrupted,
            (Some(_), _) => ProbeState::Failed,
            (None, OperatorClient::NotRunning) => ProbeState::ClientDied,
            (None, OperatorClient::Unknown) => ProbeState::ClientUnknown,
            (None, OperatorClient::Running) if r.started.is_none() => ProbeState::Waiting,
            (None, OperatorClient::Running) => ProbeState::Running,
        }
    }

    fn attempt(&self, r: &ProbeRun, in_history: bool) -> Attempt {
        Attempt {
            refresh: r.refresh.clone(),
            in_history,
            run: Some(r.run.clone()),
            state: self.state(r),
            reason: r.reason.clone(),
            started: r.started.clone(),
            ended: r.ended.clone(),
            definition_sha256: Some(r.probe.definition_sha256.clone()),
        }
    }

    /// The attempts that `line` names.
    fn of_line(&self, line: &RefreshLine) -> Vec<Of> {
        let bare = |state, run: Option<&str>, reason: Option<&str>| Attempt {
            refresh: Some(line.id.clone()),
            in_history: true,
            run: run.map(str::to_owned),
            state,
            reason: reason.map(str::to_owned),
            started: None,
            ended: None,
            definition_sha256: None,
        };
        let runs = line.runs.iter().filter(|_| approved(line)).map(|named| {
            let id = named.run.as_str();
            let attempt = match self.runs.get(id) {
                Some(r) => self.attempt(r, true),
                None if self.cannot_read(id) => bare(ProbeState::Unreadable, Some(id), None),
                None => bare(ProbeState::NoRecord, Some(id), None),
            };
            Of {
                probe: named.probe.clone(),
                value: named.value.clone(),
                every: false,
                attempt,
            }
        });
        let counts = line.outcome != RefreshOutcome::Declined;
        let missing = line.not_prepared.iter().filter(|_| counts).map(|m| Of {
            probe: m.probe.clone(),
            value: m.value.clone(),
            every: m.value.is_none(),
            attempt: bare(ProbeState::NotPrepared, None, Some(m.reason.as_str())),
        });
        runs.chain(missing).collect()
    }

    /// Every attempt, newest first: by the lines of the history, then the runs that no line
    /// names, by run id.
    fn attempts(&self) -> Vec<Of> {
        let lines = || self.history.iter().flatten();
        let mut all: Vec<Of> = lines().rev().flat_map(|l| self.of_line(l)).collect();
        let approved = lines().filter(|l| approved(l));
        let named: BTreeSet<&str> = approved
            .flat_map(|l| &l.runs)
            .map(|r| r.run.as_str())
            .collect();
        let unnamed = self.runs.values().rev().filter(|r| {
            let rejected = r.end == Some(RunState::Rejected);
            r.refresh.is_some() && !rejected && !named.contains(r.run.as_str())
        });
        all.extend(unnamed.map(|r| Of {
            probe: r.probe.id.clone(),
            value: r.probe.value.clone(),
            every: false,
            attempt: self.attempt(r, false),
        }));
        all
    }

    /// The runs of the newest attempt that counts, of each probe in `defined` and each value: what
    /// `ordo prune` keeps (D155). The same rule as in [`Look::results`]. Without a history nobody
    /// can tell them, so it is for a caller that has one.
    pub fn counting(&self, defined: &BTreeSet<&str>) -> BTreeSet<String> {
        let attempts = self.attempts();
        // Newest first: the first one of a value counts, and one for every value ends its probe.
        let (mut whole, mut values) = (BTreeSet::new(), BTreeSet::new());
        let mut out = BTreeSet::new();
        for a in attempts.iter().filter(|a| defined.contains(&*a.probe)) {
            if whole.contains(&a.probe) {
                continue;
            }
            if a.every {
                whole.insert(&a.probe);
                continue;
            }
            if values.insert((&a.probe, &a.value)) {
                out.extend(a.attempt.run.clone());
            }
        }
        out
    }

    /// The results: the probes that are defined first, then the others, each by id.
    pub fn results(&self, defined: &[Defined], now: Timestamp) -> Vec<ProbeResults> {
        let attempts = self.attempts();
        let mut ids: Vec<(&str, Option<&Defined>)> =
            defined.iter().map(|d| (d.id.as_str(), Some(d))).collect();
        ids.sort_by_key(|(id, _)| *id);
        let known: BTreeSet<&str> = ids.iter().map(|(id, _)| *id).collect();
        let gone: BTreeSet<&str> = attempts.iter().map(|a| a.probe.as_str()).collect();
        ids.extend(gone.difference(&known).map(|id| (*id, None)));
        ids.into_iter()
            .map(|(id, defined)| {
                let of: Vec<&Of> = attempts.iter().filter(|a| a.probe == id).collect();
                ProbeResults {
                    id: id.to_owned(),
                    defined: defined.cloned(),
                    results: self.of_probe(id, defined, &of, now),
                }
            })
            .collect()
    }

    fn of_probe(
        &self,
        id: &str,
        defined: Option<&Defined>,
        attempts: &[&Of],
        now: Timestamp,
    ) -> Vec<ProbeResult> {
        let one = |a: &&&Of| !a.every;
        let mut values: BTreeSet<Option<String>> = attempts
            .iter()
            .filter(one)
            .map(|a| a.value.clone())
            .collect();
        match defined.map(|d| &d.values) {
            Some(Values::One) => {
                values.insert(None);
            }
            Some(Values::Listed(listed)) => values.extend(listed.iter().cloned().map(Some)),
            Some(Values::Command | Values::Failed(_)) | None => {}
        }
        if values.is_empty() {
            values.insert(None);
        }
        let found = self.last_found(id);
        values
            .into_iter()
            .map(|value| {
                let mine = |a: &&&Of| a.every || a.value == value;
                let mut of = attempts.iter().filter(mine).map(|a| a.attempt.clone());
                let (newest, previous) = (of.next(), of.next());
                let listed = listed(defined, value.as_ref(), found);
                let command = defined.is_some_and(|d| d.values == Values::Command);
                let last_seen = value.as_ref().filter(|_| command);
                let (age, stale_because) = self.stale(newest.as_ref(), defined, listed, now);
                ProbeResult {
                    last_seen: last_seen.and_then(|v| self.last_seen(id, v)),
                    value,
                    listed,
                    newest,
                    previous,
                    age_seconds: age,
                    stale_because,
                }
            })
            .collect()
    }

    /// The newest refresh that found values of this probe.
    fn last_found(&self, id: &str) -> Option<&RefreshLine> {
        let mut lines = self.history.iter().flatten().rev().filter(|l| approved(l));
        lines.find(|l| l.runs.iter().any(|r| r.probe == id))
    }

    fn last_seen(&self, id: &str, value: &str) -> Option<String> {
        let mut lines = self.history.iter().flatten().rev().filter(|l| approved(l));
        lines.find(|l| names(l, id, value)).map(|l| l.at.clone())
    }

    /// The age, and every reason why the result is stale.
    fn stale(
        &self,
        newest: Option<&Attempt>,
        defined: Option<&Defined>,
        listed: Listed,
        now: Timestamp,
    ) -> (Option<i64>, Vec<Stale>) {
        let mut why = Vec::new();
        if self.history.is_err() {
            why.push(Stale::HistoryUnreadable);
        }
        let started = newest.and_then(|a| a.started.as_deref()?.parse::<Timestamp>().ok());
        let age = started.map(|t| now.duration_since(t));
        match newest {
            None => why.push(Stale::NoAttempt),
            Some(a) => {
                // Without a history no line names anything: that is said once.
                if !a.in_history && self.history.is_ok() {
                    why.push(Stale::NotInHistory);
                }
                match a.state {
                    ProbeState::ClientDied => why.push(Stale::ClientDied),
                    ProbeState::ClientUnknown => why.push(Stale::ClientUnknown),
                    ProbeState::Unreadable => why.push(Stale::RunUnreadable),
                    _ => {}
                }
            }
        }
        let known = newest.is_some_and(|a| a.state != ProbeState::Unreadable);
        if known && age.is_none() {
            why.push(Stale::NotStarted);
        }
        if age.is_some_and(|a| a.is_negative()) {
            why.push(Stale::FutureStart);
        }
        if age.is_some_and(|a| too_old(a, defined)) {
            why.push(Stale::Age);
        }
        let ran = newest.and_then(|a| a.definition_sha256.as_ref());
        if let (Some(ran), Some(d)) = (ran, defined)
            && *ran != d.definition_sha256
        {
            why.push(Stale::DefinitionChanged);
        }
        if defined.is_none() {
            why.push(Stale::NotDefined);
        } else if listed == Listed::No {
            why.push(Stale::NotListed);
        }
        let shown = age.filter(|a| !a.is_negative()).map(|a| a.as_secs());
        (shown, why)
    }
}

/// Whether a result of this age is too old; a `stale_after` that does not parse makes it so.
fn too_old(age: jiff::SignedDuration, defined: Option<&Defined>) -> bool {
    let Some(d) = defined else {
        return false;
    };
    let limit = ordo_config::check::parse_duration(&d.stale_after).unwrap_or(Duration::ZERO);
    Duration::try_from(age).is_ok_and(|age| age >= limit)
}

fn names(line: &RefreshLine, probe: &str, value: &str) -> bool {
    let mut runs = line.runs.iter();
    runs.any(|r| r.probe == probe && r.value.as_deref() == Some(value))
}

/// Whether the probe still has `value`; `found`: the newest refresh that found values of it.
fn listed(
    defined: Option<&Defined>,
    value: Option<&String>,
    found: Option<&RefreshLine>,
) -> Listed {
    let Some(d) = defined else {
        return Listed::Unknown;
    };
    let is = |yes: bool| if yes { Listed::Yes } else { Listed::No };
    match (&d.values, value) {
        (Values::One, value) => is(value.is_none()),
        (Values::Listed(all), Some(v)) => is(all.contains(v)),
        (Values::Command, Some(v)) if found.is_some_and(|l| !names(l, &d.id, v)) => Listed::No,
        // No value is known, or nobody can say.
        (Values::Listed(_) | Values::Command | Values::Failed(_), _) => Listed::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use ordo_model::refresh::{NotPrepared, REFRESH_SCHEMA, RefreshRun, WhyNot};
    use serde_json::json;

    use super::*;
    use crate::runs::event;

    const NOW: &str = "2027-01-10T12:00:00Z";
    /// Ten minutes before.
    const RECENT: &str = "2027-01-10T11:50:00.000Z";
    /// To the second as old as the limit.
    const AT_LIMIT: &str = "2027-01-10T11:00:00.000Z";
    const FUTURE: &str = "2027-01-10T12:00:01.000Z";

    fn line(n: u8, outcome: RefreshOutcome, runs: &[(&str, &str)]) -> RefreshLine {
        let run = |(run, value): &(&str, &str)| RefreshRun {
            run: (*run).into(),
            probe: "disk".into(),
            value: Some((*value).into()),
            approval_sha256: "00".into(),
        };
        RefreshLine {
            schema: REFRESH_SCHEMA,
            id: format!("f-{n}"),
            at: format!("2027-01-10T0{n}:00:00.000Z"),
            by: "someone".into(),
            sha256: "00".into(),
            outcome,
            runs: runs.iter().map(run).collect(),
            not_prepared: Vec::new(),
        }
    }

    fn not_prepared(n: u8, outcome: RefreshOutcome, value: Option<&str>) -> RefreshLine {
        let mut l = line(n, outcome, &[]);
        l.not_prepared.push(NotPrepared {
            probe: "disk".into(),
            value: value.map(str::to_owned),
            reason: WhyNot::NoValues,
        });
        l
    }

    /// A run of `disk` that succeeded recently.
    fn run(id: &str, value: &str) -> ProbeRun {
        ProbeRun {
            run: id.into(),
            probe: ProbeRef {
                id: "disk".into(),
                value: Some(value.into()),
                definition_sha256: "d1".into(),
            },
            refresh: Some("f".into()),
            end: Some(RunState::Succeeded),
            reason: None,
            started: Some(RECENT.into()),
            ended: Some(RECENT.into()),
        }
    }

    fn of(history: Vec<RefreshLine>, runs: Vec<ProbeRun>) -> Look {
        Look {
            history: Ok(history),
            runs: runs.into_iter().map(|r| (r.run.clone(), r)).collect(),
            unreadable: Vec::new(),
            client: OperatorClient::Running,
        }
    }

    fn disk(values: Values) -> Defined {
        Defined {
            id: "disk".into(),
            title: "disk".into(),
            stale_after: "1h".into(),
            definition_sha256: "d1".into(),
            values,
        }
    }

    fn one_value(look: &Look, d: &Defined) -> ProbeResult {
        let now = NOW.parse().unwrap_or_else(|e| panic!("{e}"));
        let mut all = look.results(std::slice::from_ref(d), now);
        let mut results = all.remove(0).results;
        assert_eq!(results.len(), 1, "{results:?}");
        results.remove(0)
    }

    use OperatorClient::{NotRunning, Running, Unknown};
    use RefreshOutcome::{Approved, Declined, NothingPrepared};

    /// One run `r-1` of value `a` in an approved refresh, changed by `with`.
    #[test]
    fn the_newest_attempt_has_the_state_of_its_run_and_every_reason_to_be_stale_d154() {
        type With = fn(&mut ProbeRun);
        let not_ended: With = |r| (r.end, r.ended) = (None, None);
        let waits: With = |r| (r.end, r.ended, r.started) = (None, None, None);
        let rows: &[(With, OperatorClient, ProbeState, &[Stale])] = &[
            (|_| {}, Running, ProbeState::Succeeded, &[]),
            (|_| {}, NotRunning, ProbeState::Succeeded, &[]),
            (|_| {}, Unknown, ProbeState::Succeeded, &[]),
            (
                |r| r.end = Some(RunState::Failed),
                Running,
                ProbeState::Failed,
                &[],
            ),
            (
                |r| (r.end, r.started) = (Some(RunState::Failed), None),
                Running,
                ProbeState::Failed,
                &[Stale::NotStarted],
            ),
            (
                |r| r.end = Some(RunState::Cancelled),
                Running,
                ProbeState::Cancelled,
                &[],
            ),
            (
                |r| r.end = Some(RunState::Interrupted),
                Running,
                ProbeState::Interrupted,
                &[],
            ),
            (
                |r| (r.end, r.started) = (Some(RunState::Cancelled), None),
                Running,
                ProbeState::NotRun,
                &[Stale::NotStarted],
            ),
            (
                |r| (r.end, r.started) = (Some(RunState::Interrupted), None),
                Running,
                ProbeState::NotRun,
                &[Stale::NotStarted],
            ),
            (not_ended, Running, ProbeState::Running, &[]),
            (
                not_ended,
                NotRunning,
                ProbeState::ClientDied,
                &[Stale::ClientDied],
            ),
            (
                not_ended,
                Unknown,
                ProbeState::ClientUnknown,
                &[Stale::ClientUnknown],
            ),
            (waits, Running, ProbeState::Waiting, &[Stale::NotStarted]),
            (
                waits,
                NotRunning,
                ProbeState::ClientDied,
                &[Stale::ClientDied, Stale::NotStarted],
            ),
            (
                |r| r.started = Some(AT_LIMIT.into()),
                Running,
                ProbeState::Succeeded,
                &[Stale::Age],
            ),
            (
                |r| r.started = Some(FUTURE.into()),
                Running,
                ProbeState::Succeeded,
                &[Stale::FutureStart],
            ),
            (
                |r| r.probe.definition_sha256 = "d0".into(),
                Running,
                ProbeState::Succeeded,
                &[Stale::DefinitionChanged],
            ),
        ];
        let d = disk(Values::Listed(vec!["a".into()]));
        for (i, (with, client, state, stale)) in rows.iter().enumerate() {
            let mut r = run("r-1", "a");
            with(&mut r);
            let mut look = of(vec![line(1, Approved, &[("r-1", "a")])], vec![r]);
            look.client = *client;
            let got = one_value(&look, &d);
            let newest = got.newest.map(|a| a.state);
            assert_eq!(newest, Some(*state), "row {i}");
            assert_eq!(got.stale_because, *stale, "row {i}");
        }
    }

    #[test]
    fn the_history_orders_the_attempts_and_says_which_are_none_d154() {
        let listed = disk(Values::Listed(vec!["a".into()]));
        let first = || line(1, Approved, &[("r-9", "a")]);
        let second = |outcome| line(2, outcome, &[("r-1", "a")]);
        let rejected = || {
            let mut r = run("r-1", "a");
            r.end = Some(RunState::Rejected);
            r
        };
        let unapproved = || {
            let mut r = run("r-1", "a");
            (r.refresh, r.end, r.started) = (None, None, None);
            r
        };
        let both = || vec![run("r-1", "a"), run("r-9", "a")];
        // What is there, then the newest attempt, the one before it and why the newest is stale.
        type Row = (
            Vec<RefreshLine>,
            Vec<ProbeRun>,
            &'static str,
            &'static str,
            Vec<Stale>,
        );
        let rows: Vec<Row> = vec![
            // By the line, not by the run id.
            (
                vec![first(), second(Approved)],
                both(),
                "r-1 Succeeded",
                "r-9 Succeeded",
                vec![],
            ),
            // Without a run folder.
            (
                vec![first(), second(Approved)],
                vec![run("r-9", "a")],
                "r-1 NoRecord",
                "r-9 Succeeded",
                vec![Stale::NotStarted],
            ),
            // An approved refresh names it, so it is an attempt before it has its approval.
            (
                vec![first(), second(Approved)],
                vec![run("r-9", "a"), unapproved()],
                "r-1 Waiting",
                "r-9 Succeeded",
                vec![Stale::NotStarted],
            ),
            // No attempts.
            (
                vec![first(), second(Declined)],
                vec![run("r-9", "a")],
                "r-9 Succeeded",
                "",
                vec![],
            ),
            (
                vec![first(), second(Declined)],
                vec![run("r-9", "a"), rejected()],
                "r-9 Succeeded",
                "",
                vec![],
            ),
            (
                vec![first()],
                vec![run("r-9", "a"), unapproved()],
                "r-9 Succeeded",
                "",
                vec![],
            ),
            (
                vec![first(), not_prepared(2, Declined, None)],
                vec![run("r-9", "a")],
                "r-9 Succeeded",
                "",
                vec![],
            ),
            (vec![], vec![], "", "", vec![Stale::NoAttempt]),
            // Not prepared: for the whole probe, for this value, for another one.
            (
                vec![first(), not_prepared(2, Approved, None)],
                vec![run("r-9", "a")],
                "- NotPrepared no-values",
                "r-9 Succeeded",
                vec![Stale::NotStarted],
            ),
            (
                vec![first(), not_prepared(2, NothingPrepared, Some("a"))],
                vec![run("r-9", "a")],
                "- NotPrepared no-values",
                "r-9 Succeeded",
                vec![Stale::NotStarted],
            ),
            // Not in the history: older than every attempt that is, then by run id.
            (
                vec![first()],
                both(),
                "r-9 Succeeded",
                "r-1 Succeeded",
                vec![],
            ),
            (
                vec![],
                both(),
                "r-9 Succeeded",
                "r-1 Succeeded",
                vec![Stale::NotInHistory],
            ),
        ];
        for (i, (history, runs, newest, previous, stale)) in rows.into_iter().enumerate() {
            let got = one_value(&of(history, runs), &listed);
            let text = |a: Option<Attempt>| {
                let a = a.map(|a| {
                    let run = a.run.unwrap_or_else(|| "-".into());
                    let reason = a.reason.map(|r| format!(" {r}")).unwrap_or_default();
                    format!("{run} {:?}{reason}", a.state)
                });
                a.unwrap_or_default()
            };
            assert_eq!(text(got.newest), newest, "row {i}");
            assert_eq!(text(got.previous), previous, "row {i}");
            assert_eq!(got.stale_because, stale, "row {i}");
        }
    }

    #[test]
    fn a_vanished_value_or_probe_is_shown_and_never_fresh_d154() {
        let now = NOW.parse().unwrap_or_else(|e| panic!("{e}"));
        let look = of(
            vec![
                line(1, Approved, &[("r-1", "a"), ("r-2", "b")]),
                line(2, Approved, &[("r-3", "b")]),
            ],
            vec![run("r-1", "a"), run("r-2", "b"), run("r-3", "b")],
        );
        let rows = |values: Values| {
            let all = look.results(&[disk(values)], now);
            let rows = all[0].results.iter();
            rows.map(|r| {
                let value = r.value.clone().unwrap_or_default();
                (
                    value,
                    r.listed,
                    r.last_seen.clone(),
                    r.stale_because.clone(),
                )
            })
            .collect::<Vec<_>>()
        };
        let row = |value: &str, listed, seen: Option<&str>, stale: &[Stale]| {
            let seen = seen.map(|h| format!("2027-01-10T{h}:00:00.000Z"));
            (value.to_owned(), listed, seen, stale.to_vec())
        };
        let gone = &[Stale::NotListed][..];
        assert_eq!(
            rows(Values::Listed(vec!["b".into(), "c".into()])),
            [
                row("a", Listed::No, None, gone),
                row("b", Listed::Yes, None, &[]),
                row("c", Listed::Yes, None, &[Stale::NoAttempt]),
            ]
        );
        // The last refresh ran the command, and it did not give `a`.
        assert_eq!(
            rows(Values::Command),
            [
                row("a", Listed::No, Some("01"), gone),
                row("b", Listed::Unknown, Some("02"), &[]),
            ]
        );
        assert_eq!(
            rows(Values::Failed("why".into())),
            [
                row("a", Listed::Unknown, None, &[]),
                row("b", Listed::Unknown, None, &[]),
            ]
        );
        let all = look.results(&[], now);
        assert_eq!((all[0].id.as_str(), &all[0].defined), ("disk", &None));
        for r in &all[0].results {
            assert_eq!(r.stale_because, [Stale::NotDefined]);
        }
    }

    const DEFINED: &str = r#"schema = 1
id = "disk"
kind = "probe"
title = "disk"
stale_after = "1h"
for_each = "host"
[inputs.host]
type = "choice"
choices.glob = ".ordo/hosts/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  file = ".ordo/scripts/look.sh"
"#;

    #[test]
    fn a_definition_is_its_file_its_scripts_and_its_executors_d154() {
        let Some(f) = crate::testing::Fixture::new("defined") else {
            return;
        };
        f.put("hosts/b", "");
        f.put("hosts/a", "");
        f.put("scripts/look.sh", "echo one\n");
        f.put("pipelines/disk.toml", DEFINED);
        let now = || {
            let project = ctx::load_project(Some(&f.root.join("repo")));
            let project = project.unwrap_or_else(|f| panic!("{}", f.message));
            defined(&project).remove(0)
        };
        let first = now();
        assert_eq!(first.values, Values::Listed(vec!["a".into(), "b".into()]));
        assert_eq!(
            (first.id.as_str(), first.stale_after.as_str()),
            ("disk", "1h")
        );
        let mut before = first.definition_sha256;
        let mut changes = |what: &str| {
            let sha = now().definition_sha256;
            let changed = sha != before;
            assert!(changed, "{what}");
            before = sha;
        };
        f.put("pipelines/disk.toml", &format!("# a comment\n{DEFINED}"));
        changes("the file");
        f.put("scripts/look.sh", "echo two\n");
        changes("a script");
        f.edit(
            "routed = false\n",
            "routed = false\nlocks = [\"host:sh\"]\n",
        );
        changes("an executor");
        // What it does not use.
        f.put("scripts/other.sh", "echo\n");
        f.edit("name = \"Example\"", "name = \"Another\"");
        assert_eq!(now().definition_sha256, before);
    }

    #[test]
    fn a_run_starts_with_its_own_tree_check_and_only_with_a_step_d154() {
        // The events by name, each with its place as its time; the first two are of a command.
        let start = |names: &[&str]| {
            let of = |(i, ev): (usize, &&str)| {
                let mut e = event(ev, std::time::Instant::now(), json!({}));
                e.t = i.to_string();
                e
            };
            let events: Vec<Event> = names.iter().enumerate().map(of).collect();
            started(&events)
        };
        let run = [
            "created",
            "tree-checked",
            "approved",
            "tree-checked",
            "step-started",
            "tree-checked",
        ];
        assert_eq!(start(&run).as_deref(), Some("3"));
        for without in [2, 3, 4] {
            assert_eq!(start(&run[..without]), None);
        }
        // Its tree check could not be journaled; the one after the step is of its clean-up.
        let lost = [
            "created",
            "tree-checked",
            "approved",
            "step-started",
            "tree-checked",
        ];
        assert_eq!(start(&lost).as_deref(), Some("3"));
    }

    /// Makes a run of `disk` for value `a` that succeeded.
    fn made(store: &ProjectStore, run: &str, refresh: &str) {
        let of = json!({ "id": "disk", "value": "a", "definition_sha256": "d1" });
        let refresh = json!({ "id": refresh, "sha256": "00" });
        store.create_run(run).unwrap_or_else(|e| panic!("{e}"));
        for (ev, fields) in [
            (
                "created",
                json!({ "kind": "probe", "title": "disk", "probe": of }),
            ),
            ("approved", json!({ "refresh": refresh })),
            ("tree-checked", json!({})),
            ("step-started", json!({ "n": 1 })),
            ("ended", json!({ "state": "succeeded" })),
        ] {
            let e = event(ev, std::time::Instant::now(), fields);
            store
                .append_event(run, &e)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }

    #[test]
    fn a_damaged_or_missing_history_makes_all_stale_until_it_is_moved_and_refreshed_d154() {
        let dir = std::env::temp_dir().join(format!("ordo-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProjectStore::new(dir.clone());
        let refresh = |n: u8, run: &str| {
            let l = line(n, Approved, &[(run, "a")]);
            store.append_refresh(&l).unwrap_or_else(|e| panic!("{e}"));
            made(&store, run, &l.id);
        };
        let d = disk(Values::Listed(vec!["a".into()]));
        let newest = || {
            let look = look(&store, Running);
            let mut all = look.results(std::slice::from_ref(&d), Timestamp::now());
            let r = all.remove(0).results.remove(0);
            let run = r.newest.and_then(|a| a.run).unwrap_or_default();
            (run, r.stale_because, look.history.err())
        };
        assert_eq!(newest(), (String::new(), vec![Stale::NoAttempt], None));
        refresh(1, "r-3");
        refresh(2, "r-2");
        refresh(3, "r-1");
        assert_eq!(newest(), ("r-1".into(), vec![], None));

        let path = store.refreshes_path();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
        let mut lines: Vec<&str> = text.lines().collect();
        lines[1] = "{\"schema\":1,";
        let damaged = format!("{}\n", lines.join("\n"));
        std::fs::write(&path, &damaged).unwrap_or_else(|e| panic!("{e}"));
        let (_, stale, error) = newest();
        assert_eq!(stale, [Stale::HistoryUnreadable]);
        assert_eq!(error.and_then(|e| e.line), Some(2));

        let aside = path.with_extension("jsonl.damaged");
        std::fs::rename(&path, &aside).unwrap_or_else(|e| panic!("{e}"));
        let (_, stale, error) = newest();
        assert_eq!(stale, [Stale::HistoryUnreadable]);
        let error = error.map(|e| e.to_string()).unwrap_or_default();
        assert!(
            error.ends_with("it is missing, and runs of a refresh exist"),
            "{error}"
        );
        // A crash in the first append after that leaves a file without a whole line.
        for left in ["", "{\"schema\":1,"] {
            std::fs::write(&path, left).unwrap_or_else(|e| panic!("{e}"));
            let (_, stale, error) = newest();
            assert_eq!(stale, [Stale::HistoryUnreadable], "{left:?}");
            let error = error.map(|e| e.to_string()).unwrap_or_default();
            assert!(
                error.ends_with("it has no line, and runs of a refresh exist"),
                "{error}"
            );
        }

        // One refresh puts its probe right, whatever its run id.
        refresh(4, "r-0");
        assert_eq!(newest(), ("r-0".into(), vec![], None));
        let kept = std::fs::read_to_string(&aside).unwrap_or_default();
        assert_eq!(kept, damaged);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
