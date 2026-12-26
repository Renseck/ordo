//! The status page of the probes (spec 16.8, D153): the results with what the agent may see of their
//! runs. Everything from a record comes out of `ordo-store::view`, so nothing is shown here that
//! `show` withholds (hard rule 4, D150).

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
use crate::refresh::results::{Attempt, ProbeResult, ProbeResults, Values, defined, look};

/// `ordo status --probes`. Nothing is run and nothing is written.
pub fn page(project: &Project, state: &State) -> ProbesPage {
    let (client, lock_error) = facts::operator_client(state);
    let mut page = page_of(project, &state.store, client, Timestamp::now());
    page.lock_error = lock_error;
    page
}

/// The page as `client`, which was observed before, and `now` make it.
fn page_of(
    project: &Project,
    store: &ProjectStore,
    client: OperatorClient,
    now: Timestamp,
) -> ProbesPage {
    let look = look(store, client);
    let mut warnings = Vec::new();
    let results = look.results(&defined(project), now).into_iter();
    let probes = results.map(|p| probe(store, p, &mut warnings)).collect();
    ProbesPage {
        schema: SCHEMA,
        project: project.config.id.clone(),
        read_only_verified: false,
        operator_client: client,
        history_error: look.history.err(),
        probes,
        unreadable_runs: look.unreadable,
        obligations: facts::obligations(store),
        lock_error: None,
        warnings,
    }
}

fn probe(store: &ProjectStore, p: ProbeResults, warnings: &mut Vec<String>) -> ProbeFacts {
    let d = p.defined.as_ref();
    let values_error = d.and_then(|d| match &d.values {
        Values::Failed(e) => Some(e.clone()),
        Values::One | Values::Listed(_) | Values::Command => None,
    });
    ProbeFacts {
        title: d.map(|d| d.title.clone()),
        defined: d.is_some(),
        stale_after: d.map(|d| d.stale_after.clone()),
        values_error,
        id: p.id,
        results: p
            .results
            .into_iter()
            .map(|r| result(store, r, warnings))
            .collect(),
    }
}

fn result(store: &ProjectStore, r: ProbeResult, warnings: &mut Vec<String>) -> ResultFacts {
    let newest = r.newest.map(|a| attempt(store, a, warnings));
    let newest = newest.unwrap_or_default();
    let mut because = r.stale_because;
    // It could be read a moment ago.
    if newest.state == Some(ProbeState::Unreadable) && !because.contains(&Stale::RunUnreadable) {
        because.push(Stale::RunUnreadable);
    }
    ResultFacts {
        value: r.value,
        listed: r.listed,
        last_seen: r.last_seen,
        age_seconds: r.age_seconds,
        stale: !because.is_empty(),
        stale_because: because,
        newest,
        previous: r.previous.map(|a| attempt(store, a, warnings)),
    }
}

fn attempt(store: &ProjectStore, a: Attempt, warnings: &mut Vec<String>) -> ProbeAttempt {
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
        return of;
    };
    let Ok(mut seen) = view::seen(store, &run) else {
        of.state = Some(ProbeState::Unreadable);
        return of;
    };
    seen.rehash(store, &run);
    warnings.extend(seen.warnings(&run));
    let shown = view::show_json(&run, &seen);
    of.released = shown["released"] == true;
    for step in ["steps", "finally"].iter().flat_map(|k| items(&shown, k)) {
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
