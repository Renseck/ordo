//! Agent commands that read (spec 12.4, 13.1, 13.4): `show`, `log`, `runs`, `status`, `wait`,
//! `doctor`. Before release (when required) they show state, rc and gate pass/fail only: no
//! output, actual values, parsed values, vars or infos (hard rule 4).

use crate::out::{note, say};
use ordo_exec::visible::field;
use std::path::Path;
use std::time::{Duration, Instant};

use ordo_store::locks::console_lock_free;
use ordo_store::view::{Seen, Target, declined_note, observe, seen, show_json, target};
use ordo_store::{ProjectStore, QueueState};
use serde_json::{Value, json};

use crate::ctx::{self, State};
use crate::exit::{CmdResult, Exit, Fail};
use crate::runs::{self, state_name};

/// Whether lock state can be read here (D15).
fn observable(state: &State) -> bool {
    ordo_store::statedir::locks_observable(&state.facts, &state.resolved)
}

/// Prints the mismatch warnings on stderr, when there are any.
fn warn(seen: &Seen, run: &str) {
    for w in seen.warnings(run) {
        note!("ordo: {w}");
    }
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
    let (run, _sub) = match target(store, id)? {
        Target::Queued { id, state } => {
            let s = match state {
                QueueState::Withdrawn => "withdrawn",
                QueueState::Taken => "taken by the operator client",
                _ => "queued",
            };
            if as_json {
                println!(
                    "{}",
                    json!({ "schema": 1, "id": id, "state": s, "released": false })
                );
            } else {
                say!("{id}: {s}");
            }
            return if output {
                Err(Fail::new(Exit::Withheld, "output withheld: no run yet"))
            } else {
                Ok(Exit::Ok)
            };
        }
        Target::Run { id, sub } => (id, sub),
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
            let raw = std::fs::read(
                store
                    .run_dir(&run)
                    .join("steps")
                    .join(s.n.to_string())
                    .join("out.raw"),
            )
            .unwrap_or_default();
            say!("--- step {} output ---", s.n);
            for line in ordo_exec::normalise::normalise(&raw).lines {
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
    let dir = store.run_dir(&run).join("steps").join(step.to_string());
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap_or_default();
    let bytes = match stream {
        "out" => read("out.raw"),
        "err" => read("err.raw"),
        "merged" => merged(&dir),
        other => {
            return Err(Fail::new(
                Exit::Usage,
                format!("--stream {other}: out, err or merged"),
            ));
        }
    };
    if raw {
        use std::io::Write;
        let _ = std::io::stdout().write_all(&bytes);
        return Ok(Exit::Ok);
    }
    let lines = ordo_exec::normalise::normalise(&bytes).lines;
    let skip = tail.map_or(0, |n| lines.len().saturating_sub(n));
    if skip > 0 {
        say!("-- {skip} earlier lines omitted --");
    }
    for line in &lines[skip..] {
        say!("{line}");
    }
    Ok(Exit::Ok)
}

/// The two streams interleaved by the index (approximate order, spec 9.2).
fn merged(dir: &Path) -> Vec<u8> {
    let out = std::fs::read(dir.join("out.raw")).unwrap_or_default();
    let err = std::fs::read(dir.join("err.raw")).unwrap_or_default();
    let index = std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default();
    let mut bytes = Vec::new();
    for line in index.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let (Some(offset), Some(len)) = (e["offset"].as_u64(), e["len"].as_u64()) else {
            continue;
        };
        let src = if e["stream"] == "err" { &err } else { &out };
        let (a, b) = (offset as usize, (offset + len) as usize);
        if let Some(chunk) = src.get(a..b) {
            bytes.extend_from_slice(chunk);
        }
    }
    bytes
}

/// `ordo runs [--state s] [--limit N] [--json]`.
pub fn list(flag: Option<&Path>, want: Option<&str>, limit: usize, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    let store = &state.store;
    let mut rows = Vec::new();
    for run in store
        .runs()
        .map_err(|e| Fail::new(Exit::Internal, e.to_string()))?
        .iter()
        .rev()
    {
        let Ok(s) = seen(store, run) else { continue };
        let name = state_name(s.state);
        if want.is_some_and(|w| w != name) {
            continue;
        }
        rows.push(json!({ "run": run, "state": name, "title": s.title, "released": s.released }));
        if rows.len() >= limit {
            break;
        }
    }
    if as_json {
        println!("{}", json!({ "schema": 1, "runs": rows }));
        return Ok(Exit::Ok);
    }
    for r in &rows {
        say!(
            "{}  {:<14} {}",
            r["run"].as_str().unwrap_or(""),
            r["state"].as_str().unwrap_or(""),
            field(r["title"].as_str().unwrap_or(""))
        );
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
    let observable = observable(&state);
    let started = Instant::now();
    let mut said = false;
    let mut warned = false;
    loop {
        let o = observe(&state.store, observable, id, until_released)?;
        if let Some(note) = o.note_once.filter(|_| !said) {
            note!("ordo: {note}");
            said = true;
        }
        if o.json["release_mismatch"] == Value::Bool(true) && !warned {
            note!(
                "ordo: release hash mismatch for {}",
                o.json["run"].as_str().unwrap_or(id)
            );
            warned = true;
        }
        let expired = limit.is_some_and(|l| started.elapsed() >= l);
        let exit = o.exit.or(expired.then_some(Exit::Timeout));
        if let Some(exit) = exit {
            print_observed(&o.json, as_json);
            return Ok(exit);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The one-observation form of `wait`, `status <id>` and `cancel`.
pub fn print_observed(v: &Value, as_json: bool) {
    if as_json {
        println!("{v}");
        return;
    }
    let s = |k: &str| v[k].as_str().unwrap_or("-").to_owned();
    say!(
        "{} {} state {} outcome {} next {}",
        s("id"),
        s("run"),
        s("state"),
        s("outcome"),
        s("next")
    );
    if let Some(n) = v["note"].as_str() {
        say!("note: {}", field(n));
    }
    if let Some(r) = v["recovered_by"].as_str() {
        say!("recovered by: {r}");
    }
}

/// `ordo status [<id>]`: one observation, or the project overview.
pub fn status(flag: Option<&Path>, id: Option<&str>, as_json: bool) -> CmdResult {
    let project = ctx::load_project(flag)?;
    let state = ctx::state(&project, false, &mut crate::term::Stdio)?;
    if let Some(id) = id {
        let o = observe(&state.store, observable(&state), id, false)?;
        print_observed(&o.json, as_json);
        return Ok(Exit::Ok);
    }
    let store = &state.store;
    let queued = store.queued().unwrap_or_default();
    let console = if !observable(&state) {
        "unknown"
    } else if console_lock_free(store.dir()).unwrap_or(false) {
        "not running"
    } else {
        "running"
    };
    let mut active = Vec::new();
    for run in store.runs().unwrap_or_default() {
        if let Ok(s) = seen(store, &run)
            && !s.ended
        {
            active.push(
                json!({ "run": run, "state": state_name(s.state), "title": s.title,
                                "blackout_until": s.blackout_until }),
            );
        }
    }
    let leftovers = runs::all_leftovers(store);
    let unverified = ordo_operator::recovery::unverified(store);
    let obligations = open_obligations(store);
    if as_json {
        println!(
            "{}",
            json!({ "schema": 1, "project": project.config.id, "operator_client": console, "queued": queued, "active": active, "sensitive_leftovers": leftovers.files.iter().map(runs::Leftover::to_json).collect::<Vec<_>>(), "unreadable_runs": leftovers.unreadable.iter().map(runs::Unreadable::to_json).collect::<Vec<_>>(), "unverified_recovery": unverified_json(&unverified), "obligations": obligations })
        );
        return Ok(Exit::Ok);
    }
    say!("project {}: operator client {console}", project.config.id);
    say!(
        "queued: {}",
        if queued.is_empty() {
            "none".into()
        } else {
            queued.join(", ")
        }
    );
    for a in &active {
        say!(
            "active: {} {} {}",
            a["run"].as_str().unwrap_or(""),
            a["state"].as_str().unwrap_or(""),
            field(a["title"].as_str().unwrap_or(""))
        );
        if let Some(u) = a["blackout_until"].as_str() {
            say!("  !!! BLOCKED BY BLACKOUT until {u}");
        }
    }
    print_leftovers(&leftovers);
    for (run, why) in &unverified {
        let run = run.as_deref().unwrap_or("(runs directory)");
        say!("run {run}: sensitive artifacts and hand-off files not deleted: {why}");
    }
    print_obligations(&obligations);
    Ok(Exit::Ok)
}

/// The open obligations (section 11.7) as `status` and `doctor` show them: name, opener and
/// when; an unreadable directory is shown as such, never as none open.
fn open_obligations(store: &ProjectStore) -> Value {
    match store.open_obligations() {
        Ok(list) => list
            .iter()
            .map(|o| {
                json!({ "name": o["name"], "run": o["run"], "step": o["step"],
                        "opened_at": o["opened_at"] })
            })
            .collect(),
        Err(e) => json!({ "error": e.to_string() }),
    }
}

/// Prints the open obligations, highlighted: they never run anything (section 11.7).
fn print_obligations(obligations: &Value) {
    if let Some(e) = obligations["error"].as_str() {
        say!("obligations: unreadable ({e})");
        return;
    }
    for o in obligations.as_array().into_iter().flatten() {
        say!(
            "OBLIGATION OPEN: {} (run {} step {} at {})",
            o["name"].as_str().unwrap_or(""),
            o["run"].as_str().unwrap_or(""),
            o["step"].as_str().unwrap_or(""),
            o["opened_at"].as_str().unwrap_or("")
        );
    }
}

/// Runs whose recovery deleted nothing because `approval.json` was missing or did not match
/// (D85).
fn unverified_json(list: &[(Option<String>, String)]) -> Value {
    list.iter()
        .map(|(run, why)| json!({ "run": run, "reason": why }))
        .collect()
}

/// Lists sensitive artifacts not known to be deleted (spec 11.8).
fn print_leftovers(leftovers: &runs::AllLeftovers) {
    for u in &leftovers.unreadable {
        say!("{}", u.line());
    }
    for l in &leftovers.files {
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

/// Whether the operator client can put itself in its own job object (D27): tried on this
/// process, which then stays in it until it exits. Unix needs none.
fn outer_job() -> String {
    if !cfg!(windows) {
        return "not needed (process groups)".into();
    }
    match ordo_exec::contain_self() {
        Ok(()) => "available".into(),
        Err(e) => format!("unavailable: {e} (tty steps are refused, D27)"),
    }
}

/// Where the definitions came from and what the policy said when they were loaded (D121).
fn definitions_json(project: &Result<ctx::Project, Fail>) -> Value {
    match project {
        Ok(p) => match &p.source {
            ctx::Source::Ref { name, commit, .. } => {
                json!({ "source": "ref", "ref": name, "commit": commit, "policy": "passed" })
            }
            ctx::Source::Worktree => json!({ "source": "worktree", "policy": "no ref" }),
        },
        Err(f) if f.exit == Exit::Policy => {
            json!({ "source": "ref", "policy": "refused", "error": f.message })
        }
        Err(_) => Value::Null,
    }
}

/// Per executor whether its program resolves and whether the operator client can verify it
/// (D121): a check is declared and the definitions passed the policy (D33). No check runs here.
fn executors_json(project: &ctx::Project) -> Value {
    let from_ref = matches!(project.source, ctx::Source::Ref { .. });
    let one = |(name, e): (&String, &ordo_model::project::Executor)| {
        let why = match (e.check.is_some(), from_ref) {
            (false, _) => Some("no check declared"),
            (true, false) => Some("definitions from the working tree (D33)"),
            (true, true) => None,
        };
        json!({ "name": name, "program_resolves": crate::agent::program_resolves(e),
                "check_declared": e.check.is_some(), "can_be_verified": why.is_none(),
                "why_not": why })
    };
    project.config.executors.iter().map(one).collect()
}

/// `ordo doctor [--json]`: what this ordo sees; changes nothing outside this process.
pub fn doctor(flag: Option<&Path>, as_json: bool) -> CmdResult {
    let facts = ctx::facts()?;
    let resolved = ordo_store::statedir::resolve(&facts);
    let project = ctx::load_project(flag);
    let shells: Vec<Value> = [ordo_exec::shells::Shell::Bash, ordo_exec::shells::Shell::Sh, ordo_exec::shells::Shell::Pwsh]
        .into_iter()
        .map(|s| json!({ "shell": format!("{s:?}").to_lowercase(), "path": ordo_exec::shells::locate(s).ok() }))
        .collect();
    let mut checks = json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "state_dir": resolved.as_ref().map(|r| r.root.display().to_string()).ok(),
        "state_dir_how": resolved.as_ref().map(|r| r.how.describe()).ok(),
        "state_dir_error": resolved.as_ref().err().map(ToString::to_string),
        "override": facts.override_dir.as_ref().map(|d| d.display().to_string()),
        "in_wsl": facts.in_wsl,
        "user_config": facts.user_config_path.as_ref().map(|p| p.display().to_string()),
        "project": project.as_ref().map(|p| p.config.id.clone()).ok(),
        "project_error": project.as_ref().err().map(|f| f.message.clone()),
        "definitions": definitions_json(&project),
        "executors": project.as_ref().map(executors_json).ok(),
        "shells": shells,
        "agent_context": crate::term::agent_context(),
        "outer_job": outer_job(),
    });
    if let (Ok(p), Ok(r)) = (&project, &resolved) {
        let dir = r.project_dir(&p.config.id);
        let observable = ordo_store::statedir::locks_observable(&facts, r);
        checks["locks_observable"] = Value::Bool(observable);
        checks["operator_client_running"] = observable
            .then(|| console_lock_free(&dir).map(|free| !free).ok())
            .flatten()
            .map_or(Value::Null, Value::Bool);
        checks["mode"] = json!(dir.is_dir().then(|| {
            match std::fs::metadata(&dir).map(|m| m.permissions().readonly()) {
                Ok(true) => "read-only",
                _ => "read-write (not probed)",
            }
        }));
        let store = ProjectStore::new(dir.clone());
        let leftovers = runs::all_leftovers(&store);
        checks["sensitive_leftovers"] = leftovers
            .files
            .iter()
            .map(runs::Leftover::to_json)
            .collect();
        checks["unreadable_runs"] = leftovers
            .unreadable
            .iter()
            .map(runs::Unreadable::to_json)
            .collect();
        checks["unverified_recovery"] =
            unverified_json(&ordo_operator::recovery::unverified(&store));
        checks["obligations"] = open_obligations(&store);
    }
    if as_json {
        println!("{checks}");
        return Ok(Exit::Ok);
    }
    for (k, v) in checks.as_object().into_iter().flatten() {
        say!("{k}: {v}");
    }
    Ok(Exit::Ok)
}
