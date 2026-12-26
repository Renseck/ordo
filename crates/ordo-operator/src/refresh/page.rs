//! The status page of the probes (spec 16.8, D153): the results with what the agent may see of their
//! runs. Everything from a record comes out of `ordo-store::view`, so the agent is shown nothing that
//! `show` withholds (hard rule 4, D150). The human's console shows the same rows with every value.

use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

use jiff::Timestamp;
use ordo_model::facts::{OperatorClient, SCHEMA};
use ordo_model::record::GateResult;
use ordo_model::refresh::{
    ProbeAttempt, ProbeFacts, ProbeGate, ProbeInfo, ProbeState, ProbesPage, ResultFacts, Stale,
};
use ordo_store::ProjectStore;
use ordo_store::view;
use serde_json::Value;

use crate::ctx::{Project, State};
use crate::facts;
use crate::refresh::results::{Attempt, Defined, ProbeResult, ProbeResults, Values, defined, look};
use crate::session::Session;

/// `ordo status --probes`. Nothing is run and nothing is written.
pub fn page(project: &Project, state: &State) -> ProbesPage {
    let (client, lock_error) = facts::operator_client(state);
    let defined = defined(project);
    let now = Timestamp::now();
    let mut page = pages(
        &project.config.id,
        &defined,
        &state.store,
        client,
        now,
        None,
    )
    .agent;
    page.lock_error = lock_error;
    page
}

/// The same page twice, from one look: the rows are the same, and so is everything that tells
/// whether a result counts and is stale.
#[derive(Debug)]
pub struct Pages {
    /// As the agent may see it: what `ordo status --probes` prints.
    pub agent: ProbesPage,
    /// With the values that were not released, for the human in the console.
    pub human: ProbesPage,
    /// How each probe that is defined gets its values: what the choice of a refresh tells.
    pub values: BTreeMap<String, Values>,
    /// The runs that do not match what was released (D54).
    pub mismatched: BTreeSet<String>,
    hashed: Hashed,
}

/// The outputs of a run that no longer match, by run, with the record they were compared with: a
/// raw file is hashed again when that is another one, not at every reading.
type Hashed = BTreeMap<String, (Option<(SystemTime, u64)>, Vec<String>)>;

/// The page of the console, which is the operator client itself; `before` is its last one.
pub fn of_console(session: &Session, defined: &[Defined], before: Option<&Pages>) -> Pages {
    let project = session.project();
    let client = OperatorClient::Running;
    pages(
        &project.config.id,
        defined,
        session.store(),
        client,
        Timestamp::now(),
        before,
    )
}

/// The pages as `client`, which was observed before, and `now` make them.
fn pages(
    project: &str,
    defined: &[Defined],
    store: &ProjectStore,
    client: OperatorClient,
    now: Timestamp,
    before: Option<&Pages>,
) -> Pages {
    let look = look(store, client);
    let mut read = Read {
        store,
        known: before.map(|b| &b.hashed),
        hashed: Hashed::new(),
        mismatched: BTreeSet::new(),
        warnings: Vec::new(),
    };
    let results = look.results(defined, now).into_iter();
    let (agent, human) = results.map(|p| read.probe(p)).unzip();
    let history_error = look.history.err();
    let of = |probes| ProbesPage {
        schema: SCHEMA,
        project: project.to_owned(),
        read_only_verified: false,
        operator_client: client,
        history_error: history_error.clone(),
        probes,
        unreadable_runs: look.unreadable.clone(),
        obligations: facts::obligations(store),
        lock_error: None,
        warnings: read.warnings.clone(),
    };
    let values = defined.iter().map(|d| (d.id.clone(), d.values.clone()));
    Pages {
        agent: of(agent),
        human: of(human),
        values: values.collect(),
        mismatched: read.mismatched,
        hashed: read.hashed,
    }
}

/// What the runs of the results tell. Each function gives it as the agent may see it, and whole.
struct Read<'a> {
    store: &'a ProjectStore,
    known: Option<&'a Hashed>,
    hashed: Hashed,
    mismatched: BTreeSet<String>,
    warnings: Vec<String>,
}

impl Read<'_> {
    fn probe(&mut self, p: ProbeResults) -> (ProbeFacts, ProbeFacts) {
        let d = p.defined.as_ref();
        let values_error = d.and_then(|d| match &d.values {
            Values::Failed(e) => Some(e.clone()),
            Values::One | Values::Listed(_) | Values::Command => None,
        });
        let of = |results| ProbeFacts {
            title: d.map(|d| d.title.clone()),
            defined: d.is_some(),
            stale_after: d.map(|d| d.stale_after.clone()),
            values_error: values_error.clone(),
            id: p.id.clone(),
            results,
        };
        let (agent, human) = p.results.into_iter().map(|r| self.result(r)).unzip();
        (of(agent), of(human))
    }

    fn result(&mut self, r: ProbeResult) -> (ResultFacts, ResultFacts) {
        let newest = r.newest.map(|a| self.attempt(a)).unwrap_or_default();
        let previous = r.previous.map(|a| self.attempt(a)).unzip();
        let mut because = r.stale_because;
        // It could be read a moment ago.
        let gone = newest.0.state == Some(ProbeState::Unreadable);
        if gone && !because.contains(&Stale::RunUnreadable) {
            because.push(Stale::RunUnreadable);
        }
        let of = |newest, previous| ResultFacts {
            value: r.value.clone(),
            listed: r.listed,
            last_seen: r.last_seen.clone(),
            age_seconds: r.age_seconds,
            stale: !because.is_empty(),
            stale_because: because.clone(),
            newest,
            previous,
        };
        (of(newest.0, previous.0), of(newest.1, previous.1))
    }

    fn attempt(&mut self, a: Attempt) -> (ProbeAttempt, ProbeAttempt) {
        let mut of = ProbeAttempt {
            run: a.run,
            refresh: a.refresh,
            state: Some(a.state),
            reason: a.reason,
            started: a.started,
            ended: a.ended,
            ..ProbeAttempt::default()
        };
        let unread = matches!(a.state, ProbeState::NoRecord | ProbeState::Unreadable);
        let Some(run) = of.run.clone().filter(|_| !unread) else {
            return (of.clone(), of);
        };
        let Ok(mut seen) = view::seen(self.store, &run) else {
            of.state = Some(ProbeState::Unreadable);
            return (of.clone(), of);
        };
        self.rehash(&mut seen, &run);
        self.warnings.extend(seen.warnings(&run));
        if seen.release_mismatch {
            self.mismatched.insert(run.clone());
        }
        let shown = view::show_json(&run, &seen);
        of.released = shown["released"] == true;
        let whole = seen.record.as_ref();
        let whole = whole.map(|r| view::visible(r, false, seen.release_mismatch));
        let human = whole.map_or_else(|| of.clone(), |v| told(of.clone(), &v));
        (told(of, &shown), human)
    }

    /// As [`view::Seen::rehash`], but an output is read once for each version of its record.
    fn rehash(&mut self, seen: &mut view::Seen, run: &str) {
        let stamp = facts::stamp(self.store, run);
        let known = self.known.and_then(|k| k.get(run));
        match known.filter(|(at, _)| stamp.is_some() && *at == stamp) {
            Some((_, wrong)) => seen.mismatched(wrong.clone()),
            None => seen.rehash(self.store, run),
        }
        let wrong = seen.raw_mismatch.clone();
        self.hashed.insert(run.to_owned(), (stamp, wrong));
    }
}

/// `of` with the gates and infos of a record's JSON.
fn told(mut of: ProbeAttempt, shown: &Value) -> ProbeAttempt {
    for step in ["steps", "finally"].iter().flat_map(|k| items(shown, k)) {
        let id = text(step, "id");
        of.gates
            .extend(items(step, "gates").map(|g| gate(id.clone(), g)));
        of.infos
            .extend(items(step, "infos").map(|i| info(id.clone(), i)));
    }
    of
}

fn gate(step: String, g: &Value) -> ProbeGate {
    ProbeGate {
        step,
        name: text(g, "name"),
        result: serde_json::from_value(g["result"].clone()).unwrap_or(GateResult::Fail),
        actual: g.get("actual").filter(|v| !v.is_null()).cloned(),
    }
}

fn info(step: String, i: &Value) -> ProbeInfo {
    ProbeInfo {
        step,
        name: text(i, "name"),
        value: text(i, "value"),
    }
}

fn items<'a>(v: &'a Value, list: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    v.get(list).and_then(Value::as_array).into_iter().flatten()
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

/// How long ago `at` is, for a human; `None` for what is no time, or one to come.
pub fn ago_text(at: &str) -> Option<String> {
    let at: Timestamp = at.parse().ok()?;
    let seconds = Timestamp::now().as_second() - at.as_second();
    (seconds >= 0).then(|| age_text(seconds))
}

/// An age for a human: its two largest units.
pub fn age_text(seconds: i64) -> String {
    let (m, s) = (seconds / 60, seconds % 60);
    let (h, m) = (m / 60, m % 60);
    let (d, h) = (h / 24, h % 24);
    match (d, h, m) {
        (0, 0, 0) => format!("{s}s"),
        (0, 0, m) => format!("{m}m {s}s"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::age_text;

    #[test]
    fn an_age_has_its_two_largest_units() {
        for (seconds, want) in [
            (0, "0s"),
            (59, "59s"),
            (60, "1m 0s"),
            (3_600, "1h 0m"),
            (86_399, "23h 59m"),
            (90_061, "1d 1h"),
        ] {
            assert_eq!(age_text(seconds), want);
        }
    }
}
