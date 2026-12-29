//! Agent commands that read (spec 12.4, 13.1, 13.4): `show`, `log`, `runs`, `status`, `wait`,
//! `doctor`. Before release (when required) they show state, rc and gate pass/fail only: no
//! output, actual values, parsed values, vars or infos (hard rule 4).

use crate::out::{note, say};
use ordo_exec::visible::{self, field};
use std::path::Path;
use std::time::{Duration, Instant};

use ordo_model::claude::Written;
use ordo_model::facts::{Obligations, Observation, QueuedTitle, Status, Unreadable};
use ordo_operator::facts::{self, Stream};
use ordo_operator::queued::{Found, find};
use ordo_store::view::{Seen, Target, declined_note, observe, seen, show_json, state_name, target};
use serde_json::Value;

use crate::ctx;
use crate::exit::{CmdResult, Exit, Fail};

/// Prints `facts` as one line of JSON, its keys sorted, with no character that a terminal acts on.
pub fn print_json(facts: serde_json::Result<Value>) -> CmdResult {
    let v = facts.map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    println!("{}", visible::json(&v.to_string()));
    Ok(Exit::Ok)
}

/// Prints the mismatch warnings on stderr, when there are any.
fn warn(seen: &Seen, run: &str) {
    for w in seen.warnings(run) {
        note!("ordo: {w}");
    }
}

/// Tells on stderr what could not be read, so stdout stays what it was.
fn unread(what: &str, errors: &[String]) {
    for e in errors {
        note!("ordo: {what} is incomplete: {}", field(e));
    }
}

/// The last `n` lines of `bytes`, and how many come before them. A last line without its end is a
/// line too.
fn last_lines(bytes: &[u8], n: usize) -> (usize, &[u8]) {
    let mut starts = vec![0];
    let ends = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n');
    starts.extend(ends.map(|(at, _)| at + 1).filter(|at| *at < bytes.len()));
    let skip = starts.len().saturating_sub(n);
    let from = starts.get(skip).copied().unwrap_or(bytes.len());
    (skip, &bytes[from..])
}

/// Prints one step's status line, gate table, waivers, and (when released) infos and warnings.
fn print_step(s: &ordo_model::record::StepRecord, finally: bool, withheld: bool) {
    let outcome = s.outcome.map(|o| o.as_str()).unwrap_or("?");
    let place = match (&s.stage, finally) {
        (_, true) => " (finally)".to_owned(),
        (Some(stage), false) => format!(" (stage {stage})"),
        (None, false) => String::new(),
    };
    if s.step_type == ordo_model::record::StepType::Approve {
        say!("step {} {}{place}: approve, {outcome}", s.n, s.id);
        return;
    }
    let rc = s.rc.map_or_else(|| "-".into(), |r| r.to_string());
    say!(
        "step {} {}{place}: {outcome} rc {rc} (expected {})",
        s.n,
        s.id,
        s.rc_expected
    );
    for g in &s.gates {
        let expected = serde_json::to_value(&g.declared)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let actual = if withheld {
            "(withheld)".into()
        } else {
            g.actual
                .as_ref()
                .map_or("-".to_owned(), |a| field(&a.to_string()))
        };
        say!("  {} | {expected} | {actual} | {:?}", g.name, g.result);
        if let Some(w) = &g.waiver {
            say!(
                "  waived by {} at {}: {}",
                field(&w.by),
                w.at,
                field(&w.note)
            );
        }
    }
    if withheld {
        return;
    }
    for i in &s.infos {
        say!("  info {} = {}", i.name, field(&i.value));
    }
    for w in &s.warnings {
        say!("  warning {}: {}", w.code, field(&w.detail));
    }
}

/// `ordo show <id> [--json] [--output]`.
pub fn show(flag: Option<&Path>, id: &str, as_json: bool, output: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let store = &state.store;
    let run = match find(&project, store, id)? {
        Found::Run(run) => run,
        Found::Unstarted(entry) => {
            match as_json {
                true => _ = print_json(Ok(entry.json()))?,
                false => say!("{}", entry.text().trim_end()),
            }
            return if output {
                Err(Fail::new(Exit::Withheld, "output withheld: no run yet"))
            } else {
                Ok(Exit::Ok)
            };
        }
    };
    let mut seen = seen(store, &run)?;
    seen.rehash(store, &run);
    warn(&seen, &run);
    if output && seen.withheld() {
        return Err(Fail::new(
            Exit::Withheld,
            format!("output withheld until release (`ordo release {run}`)"),
        ));
    }
    if as_json {
        let v = show_json(&run, &seen);
        println!("{v}");
        return Ok(Exit::Ok);
    }
    say!(
        "{run}: {} — {}{}",
        field(&seen.title),
        state_name(seen.state),
        seen.reason
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default()
    );
    let Some(record) = &seen.record else {
        return Ok(Exit::Ok);
    };
    if let Some(note) = declined_note(Some(record)) {
        say!("{note}");
    }
    if let Some(c) = &record.cancel {
        let from = match &c.requester {
            Some(r) => format!(
                "a cancel request by {} (pid {}, {}; not verified)",
                field(&r.by),
                r.pid,
                field(r.tty.as_deref().unwrap_or("no terminal name"))
            ),
            None => field(&c.by),
        };
        say!("cancelled by {from} at {}", c.at);
    }
    for t in &record.trees {
        if let Some(head) = &t.head {
            say!("tree {}: HEAD {head}", t.executor);
        }
    }
    for a in &record.approvals {
        say!("approved {} by {} at {}", a.what, field(&a.by), a.at);
    }
    if let Some(commit) = &record.definition.commit {
        say!(
            "definitions: {} at {commit}",
            record.definition.git_ref.as_deref().unwrap_or("?")
        );
    }
    for (name, value) in &record.inputs {
        say!("input {name} = {value:?}");
    }
    for s in &record.steps {
        print_step(s, false, seen.withheld());
    }
    for s in &record.finally {
        print_step(s, true, seen.withheld());
    }
    if seen.withheld() {
        say!("output withheld until release");
        return Ok(Exit::Ok);
    }
    if output {
        let runs = record.steps.iter().chain(&record.finally);
        for s in runs.filter(|s| s.step_type == ordo_model::record::StepType::Run) {
            let read = facts::output(store, &run, s.n, Stream::Out);
            unread(&format!("the output of step {}", s.n), &read.errors);
            say!("--- step {} output ---", s.n);
            let text = facts::text(store, &run, Some(record), s.n, Stream::Out, &read);
            for note in &text.notes {
                say!("-- {note} --");
            }
            for line in text.lines {
                say!("{line}");
            }
        }
    }
    Ok(Exit::Ok)
}

/// `ordo log <id> [--step N] [--stream out|err|merged] [--raw] [--tail N]`.
pub fn log(
    flag: Option<&Path>,
    id: &str,
    step: u32,
    stream: &str,
    raw: bool,
    tail: Option<usize>,
) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let store = &state.store;
    let Target::Run { id: run, .. } = target(store, id)? else {
        return Err(Fail::new(Exit::Withheld, "output withheld: no run yet"));
    };
    let mut seen = seen(store, &run)?;
    seen.rehash(store, &run);
    warn(&seen, &run);
    if seen.withheld() {
        return Err(Fail::new(
            Exit::Withheld,
            format!("output withheld until release (`ordo release {run}`)"),
        ));
    }
    let stream = match stream {
        "out" => Stream::Out,
        "err" => Stream::Err,
        "merged" => Stream::Merged,
        other => {
            return Err(Fail::new(
                Exit::Usage,
                format!("--stream {other}: out, err or merged"),
            ));
        }
    };
    let read = facts::output(store, &run, step, stream);
    unread(&format!("the output of step {step}"), &read.errors);
    if raw {
        use std::io::Write;
        let (skip, bytes) = match tail {
            Some(n) => last_lines(&read.bytes, n),
            None => (0, &read.bytes[..]),
        };
        // stdout has stored bytes only.
        if skip > 0 {
            note!("-- {skip} earlier lines omitted --");
        }
        let _ = std::io::stdout().write_all(bytes);
        return Ok(Exit::Ok);
    }
    let text = facts::text(store, &run, seen.record.as_ref(), step, stream, &read);
    for note in &text.notes {
        say!("-- {note} --");
    }
    let lines = text.lines;
    let skip = tail.map_or(0, |n| lines.len().saturating_sub(n));
    if skip > 0 {
        say!("-- {skip} earlier lines omitted --");
    }
    for line in &lines[skip..] {
        say!("{line}");
    }
    Ok(Exit::Ok)
}

/// `ordo runs [--state s] [--limit N] [--json]`.
pub fn list(flag: Option<&Path>, want: Option<&str>, limit: usize, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let facts = facts::runs(&state.store, want, limit)?;
    for u in &facts.unreadable {
        note!("ordo: {}", field(&u.line()));
    }
    if as_json {
        return print_json(serde_json::to_value(&facts));
    }
    for r in &facts.runs {
        say!("{}  {:<14} {}", r.run, state_name(r.state), field(&r.title));
    }
    Ok(Exit::Ok)
}

/// `ordo wait <id> [--until terminal|released] [--timeout <dur>] [--json]`.
pub fn wait(
    flag: Option<&Path>,
    id: &str,
    until: &str,
    timeout: Option<&str>,
    as_json: bool,
) -> CmdResult {
    let until_released = match until {
        "terminal" => false,
        "released" => true,
        other => {
            return Err(Fail::new(
                Exit::Usage,
                format!("--until {other}: terminal or released"),
            ));
        }
    };
    let limit = timeout
        .map(ordo_config::check::parse_duration)
        .transpose()
        .map_err(|e| Fail::new(Exit::Usage, format!("--timeout: {e}")))?;
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let observable = facts::observable(&state);
    let started = Instant::now();
    let mut said = false;
    let mut warned = false;
    loop {
        let o = observe(&state.store, observable, id, until_released)?;
        if let Some(note) = o.note_once.filter(|_| !said) {
            note!("ordo: {note}");
            said = true;
        }
        let mismatch = o.facts.of_run.as_ref().is_some_and(|r| r.release_mismatch);
        if mismatch && !warned {
            note!(
                "ordo: release hash mismatch for {}",
                o.facts.run.as_deref().unwrap_or(id)
            );
            warned = true;
        }
        let expired = limit.is_some_and(|l| started.elapsed() >= l);
        let exit = o.exit.or(expired.then_some(Exit::Timeout));
        if let Some(exit) = exit {
            print_observed(&o.facts, as_json)?;
            return Ok(exit);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The one-observation form of `wait`, `status <id>` and `cancel`.
pub fn print_observed(o: &Observation, as_json: bool) -> CmdResult {
    if as_json {
        return print_json(serde_json::to_value(o));
    }
    say!(
        "{} {} state {} outcome {} next {}",
        o.id,
        o.run.as_deref().unwrap_or("-"),
        state_name(o.state),
        o.outcome.as_deref().unwrap_or("-"),
        o.next
    );
    if let Some(n) = &o.note {
        say!("note: {}", field(n));
    }
    if let Some(r) = o.of_run.as_ref().and_then(|r| r.recovered_by.as_ref()) {
        say!("recovered by: {r}");
    }
    Ok(Exit::Ok)
}

/// `ordo status [<id>]`: one observation, or the project overview.
pub fn status(flag: Option<&Path>, id: Option<&str>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    if let Some(id) = id {
        let o = observe(&state.store, facts::observable(&state), id, false)?;
        return print_observed(&o.facts, as_json);
    }
    let facts = facts::status(&project, &state);
    told(&facts);
    if as_json {
        return print_json(serde_json::to_value(&facts));
    }
    say!(
        "project {}: operator client {}",
        facts.project,
        facts.operator_client.as_str()
    );
    say!(
        "queued: {}",
        if facts.queue_error.is_some() {
            "unreadable".into()
        } else if facts.queued.is_empty() {
            "none".into()
        } else {
            facts.queued.join(", ")
        }
    );
    for q in &facts.queued_titles {
        say!("  {}", queued_line(q));
    }
    for a in &facts.active {
        say!(
            "active: {} {} {}",
            a.run,
            state_name(a.state),
            field(&a.title)
        );
        if let Some(u) = &a.blackout_until {
            say!("  !!! BLOCKED BY BLACKOUT until {u}");
        }
    }
    print_leftovers(&facts);
    for u in &facts.unverified_recovery {
        let run = u.run.as_deref().unwrap_or("(runs directory)");
        say!(
            "run {run}: sensitive artifacts and hand-off files not deleted: {}",
            u.reason
        );
    }
    print_obligations(&facts.obligations);
    Ok(Exit::Ok)
}

/// A queued entry with its title, as submitted.
fn queued_line(q: &QueuedTitle) -> String {
    let title = match (&q.title, &q.error) {
        (Some(title), _) => field(title),
        (None, why) => format!("no title: {}", field(why.as_deref().unwrap_or("not known"))),
    };
    let pipeline = q.pipeline.as_ref();
    let pipeline = pipeline.map(|p| format!(" (pipeline {})", field(p)));
    format!("{}: {title}{}", q.id, pipeline.unwrap_or_default())
}

/// Tells on stderr what the facts have no field for: what could not be read.
fn told(status: &Status) {
    if let Some(e) = &status.queue_error {
        note!("ordo: the queue cannot be read: {}", field(e));
    }
    if let Some(e) = &status.lock_error {
        let what = "the operator client's lock cannot be tried; it is taken as held";
        note!("ordo: {what}: {}", field(e));
    }
    // The others are in the facts.
    let known = |u: &&Unreadable| status.unreadable_runs.iter().any(|k| k.run == u.run);
    for u in status.active_unreadable.iter().filter(|u| !known(u)) {
        note!("ordo: {}", field(&u.line()));
    }
}

/// Prints the open obligations, highlighted: they never run anything (section 11.7).
pub fn print_obligations(obligations: &Obligations) {
    let list = match obligations {
        Obligations::Open(list) => list,
        Obligations::Unreadable { error } => {
            say!("obligations: unreadable ({error})");
            return;
        }
    };
    let or_empty = |t: &Option<String>| t.clone().unwrap_or_default();
    for o in list {
        say!(
            "OBLIGATION OPEN: {} (run {} step {} at {})",
            or_empty(&o.name),
            or_empty(&o.run),
            or_empty(&o.step),
            or_empty(&o.opened_at)
        );
    }
}

/// Lists sensitive artifacts not known to be deleted (spec 11.8).
fn print_leftovers(status: &Status) {
    for u in &status.unreadable_runs {
        say!("{}", u.line());
    }
    for l in &status.sensitive_leftovers {
        say!(
            "sensitive artifact not deleted: run {} step {} {}{}",
            l.run,
            l.n,
            l.name,
            l.detail
                .as_deref()
                .map(|d| format!(" ({})", field(d)))
                .unwrap_or_default()
        );
    }
}

/// `ordo doctor [--json]`: what this ordo sees; changes nothing outside this process.
pub fn doctor(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let commands = ordo_tui::commands::commands(&<crate::Cli as clap::CommandFactory>::command());
    let facts = facts::doctor(flag, crate::term::agent_context(), &commands)?;
    if as_json {
        return print_json(serde_json::to_value(&facts));
    }
    let v = serde_json::to_value(&facts).map_err(|e| Fail::new(Exit::Internal, e.to_string()))?;
    let rest = v.as_object().into_iter().flatten();
    for (k, v) in rest.filter(|(k, _)| *k != "claude") {
        say!("{k}: {v}");
    }
    for line in facts.claude.lines(&facts.version, Written::ToDo) {
        say!("{}", field(&line));
    }
    Ok(Exit::Ok)
}

#[cfg(test)]
mod tests {
    use super::last_lines;

    #[test]
    fn the_last_lines_are_kept_byte_for_byte() {
        let all = b"one\r\ntwo\n\xffthree";
        assert_eq!(last_lines(all, 1), (2, &b"\xffthree"[..]));
        assert_eq!(last_lines(all, 2), (1, &b"two\n\xffthree"[..]));
        assert_eq!(last_lines(all, 9), (0, &all[..]));
        assert_eq!(last_lines(all, 0), (3, &b""[..]));
        assert_eq!(last_lines(b"a\nb\n", 1), (1, &b"b\n"[..]));
    }
}
