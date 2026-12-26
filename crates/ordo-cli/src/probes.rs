//! `ordo status --probes` (spec 16.8): the newest result per probe and value, the one before it, and
//! whether it is stale. The facts come from ordo-operator with everything withheld that `show`
//! withholds; this module only prints them.

use std::path::Path;

use ordo_exec::visible::field;
use ordo_model::record::GateResult;
use ordo_model::refresh::{Listed, ProbeAttempt, ProbeFacts, ProbesPage, ResultFacts};
use ordo_operator::refresh::NOT_VERIFIED;
use ordo_operator::refresh::page::{age_text, page};
use serde_json::Value;

use crate::ctx;
use crate::exit::{CmdResult, Exit};
use crate::out::{note, say};
use crate::read::{print_json, print_obligations};

/// `ordo status --probes [--json]`. It exits 0 whatever the page says.
pub fn status(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let page = page(&project, &state);
    if let Some(e) = &page.lock_error {
        let what = "the operator client's lock cannot be tried; it is taken as held";
        note!("ordo: {what}: {}", field(e));
    }
    for w in &page.warnings {
        note!("ordo: {w}");
    }
    if as_json {
        return print_json(serde_json::to_value(&page));
    }
    print(&page);
    Ok(Exit::Ok)
}

fn print(page: &ProbesPage) {
    let client = page.operator_client.as_str();
    say!("project {}: operator client {client}", page.project);
    say!("{NOT_VERIFIED}");
    if let Some(e) = &page.history_error {
        say!(
            "REFRESH HISTORY UNREADABLE: {}; every result is stale until the file is moved aside and the probes are refreshed",
            field(&e.to_string())
        );
    }
    for u in &page.unreadable_runs {
        say!("{}", field(&u.line()));
    }
    if page.probes.is_empty() {
        say!("no probe is defined");
    }
    for p in &page.probes {
        print_probe(p);
    }
    print_obligations(&page.obligations);
}

fn print_probe(p: &ProbeFacts) {
    let title = p.title.as_deref().map(field);
    match (title, &p.stale_after) {
        (Some(title), Some(after)) => say!("{}: {title} (stale after {after})", p.id),
        _ => say!("{}: no longer defined", field(&p.id)),
    }
    if let Some(e) = &p.values_error {
        say!("  its values cannot be found: {}", field(e));
    }
    for r in &p.results {
        print_result(r);
    }
}

fn print_result(r: &ResultFacts) {
    let value = r.value.as_deref().map(|v| format!("{}: ", field(v)));
    let value = value.unwrap_or_default();
    let age = r.age_seconds.map(|s| format!(", {} ago", age_text(s)));
    say!(
        "  {value}{}{}",
        headline(&r.newest),
        age.unwrap_or_default()
    );
    let why: Vec<_> = r.stale_because.iter().map(|w| w.text()).collect();
    match why.is_empty() {
        true => say!("    fresh"),
        false => say!("    STALE: {}", why.join("; ")),
    }
    if let Some(at) = r.last_seen.as_ref().filter(|_| r.listed != Listed::Yes) {
        say!("    last seen {at}");
    }
    print_values(&r.newest);
    if let Some(p) = &r.previous {
        let started = p.started.as_ref().map(|t| format!(", started {t}"));
        say!(
            "    previous: {}{}",
            headline(p),
            started.unwrap_or_default()
        );
        print_values(p);
    }
}

fn headline(a: &ProbeAttempt) -> String {
    let state = a.state.map_or("no attempt", |s| s.text());
    let reason = a.reason.as_deref().map(|r| format!(" ({})", field(r)));
    let run = a.run.as_deref().map(|r| format!(", {}", field(r)));
    format!(
        "{state}{}{}",
        reason.unwrap_or_default(),
        run.unwrap_or_default()
    )
}

fn print_values(a: &ProbeAttempt) {
    for g in &a.gates {
        let result = match g.result {
            GateResult::Pass => "pass",
            GateResult::Fail => "FAIL",
            GateResult::Waived => "waived",
        };
        let actual = match &g.actual {
            Some(Value::String(s)) => format!(" (actual {})", field(s)),
            Some(v) => format!(" (actual {})", field(&v.to_string())),
            None => String::new(),
        };
        say!("      gate {}.{}: {result}{actual}", g.step, field(&g.name));
    }
    for i in &a.infos {
        say!(
            "      info {}.{} = {}",
            i.step,
            field(&i.name),
            field(&i.value)
        );
    }
    // An attempt without an end has nothing yet.
    if !a.released && a.ended.is_some() {
        say!("      withheld until release: actual values and infos");
    }
}
