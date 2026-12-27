use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ordo_model::facts::OperatorClient;
use ordo_model::record::{CancelSource, RunRecord, RunState};
use ordo_model::refresh::{ProbeState, RefreshDocument, RefreshOutcome, Stale};
use ordo_store::ProjectStore;
use ordo_store::locks::acquire_all;
use serde_json::Value;

use super::*;
use crate::admission::Claim;
use crate::exit::{Exit, Fail};
use crate::human::{Interrupt, Kind, Line, Question};
use crate::prun::NOT_WAITED;
use crate::refresh::flow::CANCELLED;
use crate::refresh::results::{self, ProbeResult};
use crate::requests::Attended;
use crate::session::Session;
use crate::testing::{Fixture, Says, agreed};

/// A probe without a value: `HEAD` goes before its stages, `STEP` into its step.
const PROBE: &str = r#"schema = 1
id = "ID"
kind = "probe"
title = "the ID"
stale_after = "1h"
HEAD
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = "echo looked at ID"
  STEP
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
timeout = "1m"
script = "echo tidied ID"
no_gates = "cleanup"
"#;

pub(super) fn probe(f: &Fixture, id: &str, head: &str, step: &str) {
    let text = PROBE.replace("ID", id);
    let text = text.replace("HEAD", head).replace("STEP", step);
    f.put(&format!("pipelines/{id}.toml"), &text);
}

pub(super) fn refresh(s: &Session, probes: &[&str], human: Says) -> (Result<Exit, Fail>, String) {
    let probes: Vec<String> = probes.iter().map(|p| (*p).to_owned()).collect();
    let mut human = Attended::new(human, s.store().clone());
    let end = s.flow(&mut human, |store, human| {
        flow::run(s, store, &probes, human)
    });
    (end, human.client().shown)
}

pub(super) fn exit(end: Result<Exit, Fail>) -> Exit {
    end.unwrap_or_else(|f| panic!("{}", f.message))
}

/// The records of a refresh's runs, by probe.
fn records(store: &ProjectStore) -> std::collections::BTreeMap<String, RunRecord> {
    let runs = store.runs().unwrap_or_default();
    let read = |run: &String| store.read_record(run).ok().flatten();
    let named = |r: RunRecord| Some((r.probe.as_ref()?.id.clone(), r));
    runs.iter().filter_map(read).filter_map(named).collect()
}

/// The end of a run: its state, its reason, and whether a step has a record.
fn end_of(r: &RunRecord) -> (RunState, Option<&str>, usize) {
    (r.state, r.reason.as_deref(), r.steps.len())
}

#[test]
fn what_holds_up_one_run_ends_it_and_the_next_one_starts_d151() {
    let Some(f) = Fixture::new("held-up") else {
        return;
    };
    // A second executor, with a lock.
    let path = f.root.join("repo/.ordo/project.toml");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let (_, rest) = text.split_once("[executors.sh]").unwrap_or_default();
    let (sh, _) = rest.split_once("[resources]").unwrap_or_default();
    let other = format!(
        "[executors.other]{}",
        sh.replace("executors.sh.", "executors.other.")
    );
    let other = other.replace(
        "routed = false\n",
        "routed = false\nlocks = [\"host:executor\"]\n",
    );
    let night = "[[resources.blackout]]\nresource = \"host:night\"\nfrom = \"00:00\"\n\
        to = \"23:59\"\ntz = \"UTC\"\nmargin_minutes = 2\n\
        weekdays = [\"Mon\", \"Tue\", \"Wed\", \"Thu\", \"Fri\", \"Sat\", \"Sun\"]\n";
    f.edit("[resources]\n", &format!("{other}[resources]\n"));
    f.edit(
        "[policy.definitions]\n",
        &format!("{night}[policy.definitions]\n"),
    );

    probe(&f, "a-pipeline", "locks = [\"host:pipeline\"]", "");
    probe(&f, "b-step", "", "locks = [\"host:step\"]");
    probe(&f, "c-executor", "", "");
    let path = f.root.join("repo/.ordo/pipelines/c-executor.toml");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let text = text.replacen("executor = \"sh\"", "executor = \"other\"", 1);
    f.put("pipelines/c-executor.toml", &text);
    probe(
        &f,
        "d-order",
        "locks = [\"host:mine\"]",
        "locks = [\"host:theirs\"]",
    );
    probe(&f, "e-night", "locks = [\"host:night\"]", "");
    probe(&f, "f-last", "locks = [\"host:last\"]", "");

    let s = f.session();
    // Another run of this client holds what d-order's step needs, and needs d-order's own lock.
    let theirs = ["host:theirs".to_owned()];
    let claim = Claim::new("r-other", &theirs, [vec!["host:mine".to_owned()]]);
    let _entered = s.table.enter(claim);
    let dir = s.store().dir().to_owned();
    let got = s
        .table
        .try_start("r-other", &|l| crate::locks::Locks::acquire(&dir, l));
    assert!(matches!(got, Ok(crate::admission::Start::Started(_))));
    let busy = ["host:pipeline", "host:step", "host:executor"].map(str::to_owned);
    let _held = acquire_all(s.store().dir(), &busy).unwrap_or_else(|e| panic!("{e}"));

    let (end, shown) = refresh(&s, &[], Says::yes());
    assert_eq!(exit(end), Exit::Failed, "{shown}");
    let all = records(s.store());
    let got: Vec<_> = all.iter().map(|(id, r)| (id.as_str(), end_of(r))).collect();
    let failed = |why| (RunState::Failed, Some(why), 0);
    assert_eq!(
        got,
        [
            ("a-pipeline", failed("lock-busy")),
            ("b-step", failed("lock-busy")),
            ("c-executor", failed("lock-busy")),
            ("d-order", failed("lock-order")),
            ("e-night", failed("blackout")),
            ("f-last", (RunState::Succeeded, None, 1)),
        ],
        "{shown}"
    );
    // Each says what it did not wait for.
    let told = |id: &str| {
        let events = s.store().events(&all[id].run).unwrap_or_default();
        let e = events.iter().find(|e| e.ev == NOT_WAITED);
        let e = e.unwrap_or_else(|| panic!("{id}: {events:?}"));
        assert!(!events.iter().any(|e| e.ev == "blocked"), "{id}");
        Value::Object(e.fields.clone())
    };
    for (id, lock) in [("a-pipeline", 0), ("b-step", 1), ("c-executor", 2)] {
        assert_eq!(told(id)["lock"], busy[lock].as_str());
        assert!(
            shown.contains(&format!("lock {} is held", busy[lock])),
            "{shown}"
        );
    }
    assert_eq!(told("d-order")["runs"], serde_json::json!(["r-other"]));
    assert!(shown.contains("could deadlock with r-other"), "{shown}");
    assert_eq!(told("e-night")["resource"], "host:night");
    assert!(shown.contains("blackout on host:night (window host:night) until "));
    // The lists of the console have it behind the reason.
    let list = crate::facts::run_list(s.store(), &crate::facts::RunList::default());
    let why = |id: &str| {
        let run = list.runs.iter().find(|r| r.run == all[id].run);
        run.and_then(|r| r.why()).unwrap_or_default()
    };
    assert!(why("b-step").starts_with("lock-busy: lock host:step (holder: "));
    assert_eq!(why("d-order"), "lock-order: r-other");
    let night = "blackout on host:night (window host:night) until ";
    assert!(why("e-night").starts_with(night), "{}", why("e-night"));
    // One after another: the next one is created before, and starts after, the end of this one.
    let all: Vec<_> = all.values().collect();
    for pair in all.windows(2) {
        assert!(Some(&pair[1].created) <= pair[0].ended.as_ref());
        assert!(
            pair[1]
                .started
                .as_ref()
                .is_none_or(|at| Some(at) >= pair[0].ended.as_ref())
        );
    }
    assert!(f.free("host:last") && f.free("host:mine"));
}

/// Two probes, each with a glob that finds nothing wrong.
fn two(tag: &str) -> Option<(Fixture, Session)> {
    let f = Fixture::new(tag)?;
    probe(&f, "one", "locks = [\"host:one\"]", "");
    probe(&f, "two", "", "");
    let s = f.session();
    Some((f, s))
}

#[test]
fn an_approved_refresh_is_on_disk_before_its_first_run_starts_d146() {
    let Some((f, s)) = two("on-disk") else {
        return;
    };
    let store = f.store();
    let looked = Arc::new(AtomicBool::new(false));
    let mut human = Says::yes();
    let done = Arc::clone(&looked);
    human.live = Box::new(move |_| {
        if done.swap(true, Ordering::SeqCst) {
            return;
        }
        // The first run is in its step: the second one is there, approved, and did nothing.
        let runs = store.runs().unwrap_or_default();
        assert_eq!(runs.len(), 2);
        let events = |run: &String| store.events(run).unwrap_or_default();
        let names = |run| events(run).into_iter().map(|e| e.ev).collect::<Vec<_>>();
        let waiting = runs.iter().filter(|r| names(r) == ["created", "approved"]);
        assert_eq!(waiting.count(), 1);
        // `status`, `runs` and `wait` read it so, and only the other one runs (D161).
        let listed = |want| {
            let list = crate::facts::runs(&store, want, 9);
            let list = list.unwrap_or_else(|f| panic!("{}", f.message));
            let rows = list.runs.into_iter();
            rows.map(|r| (r.run, r.state)).collect::<Vec<_>>()
        };
        let waits = listed(Some("waiting"));
        let [(run, RunState::Waiting)] = &waits[..] else {
            panic!("{waits:?}");
        };
        assert_eq!(names(run), ["created", "approved"]);
        let runs = listed(Some("running"));
        assert!(matches!(&runs[..], [(r, _)] if r != run), "{runs:?}");
        let o = ordo_store::view::observe(&store, false, run, false);
        let o = o.unwrap_or_else(|f| panic!("{}", f.message));
        assert_eq!((o.facts.state, o.exit), (RunState::Waiting, None));
        assert_eq!(o.facts.next, "none");
    });
    let (end, shown) = refresh(&s, &["two", "one"], human);
    assert_eq!(exit(end), Exit::Ok, "{shown}");
    assert!(looked.load(Ordering::SeqCst));

    let lines = s.store().refreshes().ok().flatten().unwrap_or_default();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].outcome, RefreshOutcome::Approved);
    let ids: Vec<_> = lines[0].runs.iter().map(|r| r.probe.as_str()).collect();
    assert_eq!(ids, ["one", "two"], "by probe, not as they were named");
    for r in records(s.store()).values() {
        let dir = s.store().run_dir(&r.run);
        let text = std::fs::read(dir.join("refresh.json")).unwrap_or_default();
        let of = r.refresh.clone().unwrap_or_else(|| panic!("no refresh"));
        assert_eq!(ordo_exec::process::sha256_hex(&text), of.sha256);
        let doc: RefreshDocument = serde_json::from_slice(&text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((&doc.id, &doc.runs), (&lines[0].id, &lines[0].runs));
        let own = std::fs::read(dir.join("approval.json")).unwrap_or_default();
        let entry = doc.runs.iter().find(|e| e.run == r.run);
        let entry = entry.unwrap_or_else(|| panic!("{} is not in it", r.run));
        assert_eq!(ordo_exec::process::sha256_hex(&own), entry.approval_sha256);
        assert_eq!(r.approvals[0].sha256, entry.approval_sha256);
    }
}

#[test]
fn a_run_in_full_a_wrong_hash_and_a_decline() {
    let Some((_f, s)) = two("answers") else {
        return;
    };
    let answers = ["v 2", "v 0", "v 3", "v x", "12345678", "", "n"];
    let mut answers = answers.into_iter();
    let human = Says::new(move |q: &Question| {
        assert_eq!((q.kind, &q.subject.run), (Kind::RunHash, &None));
        Line::Text(answers.next().unwrap_or("too many").to_owned())
    });
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Rejected, "{shown}");
    let (_, after) = shown
        .split_once("refresh document sha256")
        .unwrap_or_default();
    assert!(
        after.contains("looked at two") && !after.contains("looked at one"),
        "{after}"
    );
    assert_eq!(after.matches("there is no run with that number").count(), 3);
    assert_eq!(after.matches("not the refresh document's hash").count(), 2);
    assert!(
        after.contains("declined; no probe's result changes"),
        "{after}"
    );
    assert_eq!(s.store().runs().unwrap_or_default(), Vec::<String>::new());
    let lines = s.store().refreshes().ok().flatten().unwrap_or_default();
    assert_eq!(lines[0].outcome, RefreshOutcome::Declined);
    // The hash of one of its runs approves nothing.
    let human = Says::new(|_| Line::Eof);
    assert_eq!(exit(refresh(&s, &[], human).0), Exit::Rejected);
}

#[test]
fn a_line_that_cannot_be_written_starts_nothing_d146() {
    let Some(f) = Fixture::new("no-line") else {
        return;
    };
    f.edit(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let head = "for_each = \"host\"\n[inputs.host]\ntype = \"choice\"\n\
        choices.command = { executor = \"sh\", timeout = \"20s\", script = \"echo a; echo b\" }";
    probe(&f, "listed", head, "");
    f.commit();
    let s = f.session();
    // A directory where the file would be.
    let path = s.store().refreshes_path();
    std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("{e}"));
    let (end, shown) = refresh(&s, &[], Says::yes());
    let fail = match end {
        Ok(exit) => panic!("{exit:?}: {shown}"),
        Err(fail) => fail,
    };
    assert_eq!(fail.exit, Exit::State, "{}", fail.message);
    assert!(
        fail.message.contains("nothing was started"),
        "{}",
        fail.message
    );
    // The view has the script; its output would be a line of its own.
    let ran = shown.lines().any(|l| l.starts_with("looked at"));
    assert!(!ran, "{shown}");
    // Only the run that recorded the command is there, and it is no result.
    let runs = s.store().runs().unwrap_or_default();
    assert_eq!(runs.len(), 1);
    let record = s.store().read_record(&runs[0]).ok().flatten();
    let record = record.unwrap_or_else(|| panic!("no record"));
    assert_eq!(
        end_of(&record),
        (RunState::Rejected, Some("internal-error"), 0)
    );
    assert!(!f.events(&runs[0]).contains(&"approved".to_owned()));
}

#[test]
fn a_document_in_memory_that_changed_ends_its_run_and_the_next_one_goes_on_d146() {
    let Some((f, s)) = two("changed") else {
        return;
    };
    let project = s.project();
    let chosen = prepare::choose(&project, &[]).unwrap_or_default();
    let mut human = Attended::new(Says::yes(), s.store().clone());
    let prepared = prepare::prepare(&project, s.store(), &s.checks, &chosen, &mut human);
    let Ok(prepare::Prepared::Refresh(mut r)) = prepared else {
        panic!("not prepared");
    };
    let created = flow::create(&project, s.store(), &r);
    let created = created.unwrap_or_else(|f| panic!("{}", f.message));
    let crate::pipeline::Kind::Run(step) = &mut r.runs[0].steps[0].kind else {
        panic!("no run step");
    };
    step.text = step.text.replace("looked at", "changed");
    let end = flow::run_all(&s, s.store(), &project, &r, created, &mut human);
    let shown = human.client().shown;
    assert_eq!(exit(end), Exit::Interrupted, "{shown}");
    let all = records(s.store());
    let interrupted = (RunState::Interrupted, Some("internal-error"), 0);
    assert_eq!(end_of(&all["one"]), interrupted);
    assert_eq!(end_of(&all["two"]), (RunState::Succeeded, None, 1));
    assert!(
        !f.events(&all["one"].run)
            .contains(&"step-started".to_owned())
    );
    assert!(
        shown.contains("its approval document changed since it was shown"),
        "{shown}"
    );
}

#[test]
fn a_run_that_fails_inside_the_client_ends_alone_d157() {
    let Some((f, s)) = two("contained") else {
        return;
    };
    let mut human = Says::new(agreed);
    human.live = Box::new(|text| assert!(!text.contains("looked at one"), "on purpose"));
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Interrupted, "{shown}");
    let all = records(s.store());
    let (state, reason, _) = end_of(&all["one"]);
    assert_eq!(
        (state, reason),
        (RunState::Interrupted, Some("internal-error"))
    );
    assert_eq!(end_of(&all["two"]), (RunState::Succeeded, None, 1));
    assert!(shown.contains("panic: on purpose"), "{shown}");
    assert!(f.free("host:one"));
    // It started a step, so its clean-up is offered; nothing else is.
    let found: Vec<_> = s.candidates().found.into_iter().map(|c| c.run).collect();
    assert_eq!(found, [all["one"].run.clone()]);
}

/// `first`, which stays in its step until `stop` exists, and then `listed`, with the values a and b
/// from a command. The run that records the command becomes the run of a.
fn commanded(tag: &str) -> Option<(Fixture, Session, std::path::PathBuf)> {
    let f = Fixture::new(tag)?;
    f.edit(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let stop = f.root.join("stop");
    let hang = format!("while [ ! -e '{}' ]; do :; done", f.slashes(&stop));
    probe(&f, "first", "", "");
    let path = f.root.join("repo/.ordo/pipelines/first.toml");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let said = "echo looked at first";
    assert!(text.contains(said));
    f.put(
        "pipelines/first.toml",
        &text.replace(said, &format!("{said}; {hang}")),
    );
    let head = "for_each = \"host\"\nlocks = [\"host:{{ inputs.host }}\"]\n[inputs.host]\n\
        type = \"choice\"\n\
        choices.command = { executor = \"sh\", timeout = \"20s\", script = \"echo a; echo b\" }";
    probe(&f, "listed", head, "");
    f.commit();
    let s = f.session();
    Some((f, s, stop))
}

/// The results of a and b on the page, from the journals as they are now.
fn on_the_page(store: &ProjectStore, project: &crate::ctx::Project) -> [ProbeResult; 2] {
    let look = results::look(store, OperatorClient::Running);
    let all = look.results(&results::defined(project), jiff::Timestamp::now());
    let of = all.into_iter().find(|p| p.id == "listed");
    let of = of.map(|p| p.results).unwrap_or_default();
    of.try_into().unwrap_or_else(|r| panic!("{r:?}"))
}

/// The state, the reason, whether it has a start and an age, and why it is stale.
fn read(r: &ProbeResult) -> (ProbeState, Option<&str>, bool, Vec<Stale>) {
    let a = r.newest.as_ref().unwrap_or_else(|| panic!("{r:?}"));
    assert_eq!(a.started.is_some(), r.age_seconds.is_some(), "{r:?}");
    let reason = a.reason.as_deref();
    (
        a.state,
        reason,
        a.started.is_some(),
        r.stale_because.clone(),
    )
}

/// When the trees of `run` were checked: for its command, and for itself.
fn checked(store: &ProjectStore, run: &str) -> (Vec<String>, Vec<String>) {
    let events = store.events(run).unwrap_or_default();
    let all = events.into_iter().filter(|e| e.ev == "tree-checked");
    let (command, own): (Vec<_>, Vec<_>) = all.partition(|e| e.fields.contains_key("input"));
    let at = |l: Vec<ordo_store::Event>| l.into_iter().map(|e| e.t).collect();
    (at(command), at(own))
}

/// What `runs` lists for the runs of `listed`, sorted.
fn titles(store: &ProjectStore) -> Vec<String> {
    let list = crate::facts::runs(store, None, 9);
    let list = list.unwrap_or_else(|f| panic!("{}", f.message));
    let all = list.runs.into_iter().map(|r| r.title);
    let mut all: Vec<_> = all.filter(|t| t.starts_with("the listed")).collect();
    all.sort();
    all
}

#[test]
fn the_run_of_a_command_is_listed_with_the_title_that_was_approved_d162() {
    let Some((f, s, stop)) = commanded("command-title") else {
        return;
    };
    f.edit_file(
        "pipelines/listed.toml",
        "title = \"the listed\"",
        "title = \"the listed of {{ inputs.host }}\"",
    );
    f.commit();
    let want = ["the listed of a", "the listed of b"];
    let mut human = Says::yes();
    let (tell, seen) = std::sync::mpsc::channel();
    let store = s.store().clone();
    human.live = Box::new(move |text| {
        if text.contains("looked at first") {
            let _ = tell.send(titles(&store));
            std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
        }
    });
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Ok, "{shown}");
    // While they wait, and after their end.
    assert_eq!(seen.try_recv().unwrap_or_default(), want, "{shown}");
    assert_eq!(titles(s.store()), want);
    let all = s.store().runs().unwrap_or_default();
    let record = |r: &String| s.store().read_record(r).ok().flatten();
    let mut records: Vec<_> = all.iter().filter_map(record).map(|r| r.title).collect();
    records.sort();
    assert_eq!(records, ["the first", want[0], want[1]]);
}

#[test]
fn the_run_of_a_command_that_was_cut_off_is_recorded_with_its_approved_title_d162() {
    let Some((f, s, stop)) = commanded("command-cut") else {
        return;
    };
    f.edit_file(
        "pipelines/listed.toml",
        "title = \"the listed\"",
        "title = \"the listed of {{ inputs.host }}\"",
    );
    f.commit();
    std::fs::write(stop, "").unwrap_or_else(|e| panic!("{e}"));
    let project = s
        .read_definitions()
        .unwrap_or_else(|f| panic!("{}", f.message));
    let chosen = vec!["listed".to_owned()];
    let mut human = Attended::new(Says::yes(), s.store().clone());
    let prepared = prepare::prepare(&project, s.store(), &s.checks, &chosen, &mut human);
    let Ok(prepare::Prepared::Refresh(r)) = prepared else {
        panic!("not prepared");
    };
    // Approved and on disk, and then the client dies.
    let created = flow::create(&project, s.store(), &r);
    assert!(created.is_ok());
    drop(created);
    let done = crate::runs::recover(s.store(), &project.config);
    done.unwrap_or_else(|e| panic!("{e}"));
    let all = records_of(s.store());
    let interrupted = |t: &str| (t.to_owned(), RunState::Interrupted);
    let want = ["the listed of a", "the listed of b"].map(interrupted);
    assert_eq!(all, want);
    assert_eq!(titles(s.store()), want.map(|(t, _)| t));
}

/// The title and the state in every record, sorted.
fn records_of(store: &ProjectStore) -> Vec<(String, RunState)> {
    let runs = store.runs().unwrap_or_default();
    let read = |run: &String| store.read_record(run).ok().flatten();
    let all = runs.iter().filter_map(read).map(|r| (r.title, r.state));
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

#[test]
fn the_run_of_a_command_that_found_its_lock_busy_did_not_start_d154() {
    let Some((_f, s, stop)) = commanded("command-busy") else {
        return;
    };
    std::fs::write(stop, "").unwrap_or_else(|e| panic!("{e}"));
    let busy = ["host:a".to_owned()];
    let _held = acquire_all(s.store().dir(), &busy).unwrap_or_else(|e| panic!("{e}"));
    let (end, shown) = refresh(&s, &[], Says::yes());
    assert_eq!(exit(end), Exit::Failed, "{shown}");
    let [a, b] = on_the_page(s.store(), &s.project());
    let run = a.newest.as_ref().and_then(|n| n.run.clone());
    let (command, own) = checked(s.store(), &run.unwrap_or_default());
    assert_eq!((command.len(), own.len()), (1, 0));
    let not_started = vec![Stale::NotStarted];
    let want = (ProbeState::Failed, Some("lock-busy"), false, not_started);
    assert_eq!(read(&a), want);
    assert_eq!(read(&b), (ProbeState::Succeeded, None, true, vec![]));
}

#[test]
fn the_run_of_a_command_waits_and_then_has_the_age_of_its_own_start_d154() {
    let Some((_f, s, stop)) = commanded("command-waits") else {
        return;
    };
    let mut human = Says::yes();
    let (tell, seen) = std::sync::mpsc::channel();
    let (store, project) = (s.store().clone(), s.project());
    human.live = Box::new(move |text| {
        if text.contains("looked at first") {
            let _ = tell.send(on_the_page(&store, &project));
            std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
        }
    });
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Ok, "{shown}");
    let waiting = seen.try_recv().unwrap_or_else(|e| panic!("{e}: {shown}"));
    for r in &waiting {
        let want = (ProbeState::Waiting, None, false, vec![Stale::NotStarted]);
        assert_eq!(read(r), want);
    }

    let [a, b] = on_the_page(s.store(), &s.project());
    for r in [&a, &b] {
        assert_eq!(read(r), (ProbeState::Succeeded, None, true, vec![]));
    }
    let newest = a.newest.unwrap_or_else(|| panic!("no attempt"));
    let (command, own) = checked(s.store(), &newest.run.unwrap_or_default());
    assert_eq!(
        (command.len(), own.len()),
        (1, 2),
        "its step and its clean-up"
    );
    assert!(command[0] < own[0]);
    assert_eq!(newest.started.as_ref(), Some(&own[0]));
}

#[test]
fn nothing_to_approve_and_nothing_to_refresh_say_so() {
    let Some(f) = Fixture::new("nothing") else {
        return;
    };
    let s = f.session();
    let (end, shown) = refresh(&s, &[], Says::yes());
    assert_eq!(
        (exit(end), shown.as_str()),
        (Exit::Ok, "no probe is defined\n")
    );
    assert!(!s.store().refreshes_path().exists());

    let head =
        "for_each = \"host\"\n[inputs.host]\ntype = \"choice\"\nchoices.glob = \".ordo/none/*\"";
    probe(&f, "absent", head, "");
    let human = Says::new(|q: &Question| panic!("{}", q.prompt));
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Failed, "{shown}");
    assert!(shown.contains("not prepared: absent: no-values"), "{shown}");
    let lines = s.store().refreshes().ok().flatten().unwrap_or_default();
    assert_eq!(lines[0].outcome, RefreshOutcome::NothingPrepared);
    let (end, _) = refresh(&s, &["other"], Says::yes());
    assert_eq!(end.map_err(|f| f.exit), Err(Exit::NotFound));
}

/// Three probes. `one` runs until it is killed or `stop` exists, in its step or in its finally step.
fn three(tag: &str, in_finally: bool) -> Option<(Fixture, Session)> {
    let f = Fixture::new(tag)?;
    let stop = f.slashes(&f.root.join("stop"));
    let hang = format!("while [ ! -e '{stop}' ]; do :; done");
    for id in ["one", "two", "three"] {
        probe(&f, id, "", "");
    }
    let path = f.root.join("repo/.ordo/pipelines/one.toml");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let said = if in_finally {
        "echo tidied one"
    } else {
        "echo looked at one"
    };
    assert!(text.contains(said));
    f.put(
        "pipelines/one.toml",
        &text.replace(said, &format!("{said}; {hang}")),
    );
    let s = f.session();
    Some((f, s))
}

/// Presses Ctrl-C once `seen` was said, and gives `answer` to what is asked then. Tells the prompt.
fn presses(
    seen: &'static str,
    answer: impl Fn() -> &'static str + Send + 'static,
) -> (Says, std::sync::mpsc::Receiver<String>) {
    let (tell, asked) = std::sync::mpsc::channel();
    let pressed = Arc::new(AtomicBool::new(false));
    let press = Arc::clone(&pressed);
    let mut human = Says::new(move |q: &Question| {
        if q.kind != Kind::Cancel {
            return agreed(q);
        }
        let _ = tell.send(q.prompt.clone());
        Line::Text(answer().to_owned())
    });
    human.live = Box::new(move |text| {
        if text.contains(seen) {
            pressed.store(true, Ordering::SeqCst);
        }
    });
    human.press = Box::new(move || match press.swap(false, Ordering::SeqCst) {
        true => Interrupt::Pressed,
        false => Interrupt::No,
    });
    (human, asked)
}

#[test]
fn a_cancel_is_for_one_run_or_for_the_whole_refresh_d152() {
    let ran = (RunState::Succeeded, None, 1);
    let cancelled = (RunState::Cancelled, Some("cancelled"), 1);
    let not_started = (RunState::Cancelled, Some(CANCELLED), 0);
    // `one` is the first run, `three` the second.
    for (answer, exits, one, rest) in [
        ("y", Exit::Failed, cancelled, ran),
        ("a", Exit::Cancelled, cancelled, not_started),
        ("", Exit::Ok, ran, ran),
    ] {
        let Some((f, s)) = three(&format!("cancel-{answer}"), false) else {
            return;
        };
        let stop = f.root.join("stop");
        let (human, asked) = presses("looked at one", move || {
            if answer.is_empty() {
                std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
            }
            answer
        });
        let (end, shown) = refresh(&s, &[], human);
        assert_eq!(exit(end), exits, "{answer:?}: {shown}");
        let all = records(s.store());
        let prompt = asked.try_iter().collect::<Vec<_>>();
        let want = format!(
            "\r\ncancel {} (y), the whole refresh (a), or nothing [N] ",
            all["one"].run
        );
        assert_eq!(prompt, [want], "{answer:?}");
        assert_eq!(end_of(&all["one"]), one, "{answer:?}");
        for id in ["two", "three"] {
            assert_eq!(end_of(&all[id]), rest, "{answer:?}: {id}");
            let by = all[id].cancel.as_ref().map(|c| c.source);
            let want = (rest == not_started).then_some(CancelSource::Console);
            assert_eq!(by, want, "{answer:?}: {id}");
        }
        if answer == "a" {
            assert_eq!(f.events(&all["two"].run), ["created", "approved", "ended"]);
            assert_eq!(all["two"].started, None);
        }
    }
}

#[test]
fn a_cancel_in_the_finally_phase_names_the_step_d152() {
    let Some((_f, s)) = three("cancel-finally", true) else {
        return;
    };
    let (human, asked) = presses("tidied one", || "a");
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Cancelled, "{shown}");
    let all = records(s.store());
    let prompt = asked.try_iter().collect::<String>();
    let want = format!(
        "{} is in its finally phase; cancel its finally step tidy (2) (y), the whole refresh (a), or nothing [N] ",
        all["one"].run
    );
    assert_eq!(prompt.trim_start(), want);
    let one = (RunState::Cancelled, Some("finally-cancelled"), 1);
    assert_eq!(end_of(&all["one"]), one);
    assert_eq!(
        end_of(&all["three"]),
        (RunState::Cancelled, Some(CANCELLED), 0)
    );
}

#[test]
fn a_request_cancels_the_run_that_runs_or_one_that_waits_and_no_other_d152() {
    let Some((f, s)) = three("cancel-request", false) else {
        return;
    };
    let store = f.store();
    let mut human = Says::yes();
    // Once `one` is in its step, as `ordo cancel` in other terminals: for it, and for `two`.
    human.live = Box::new(move |text| {
        if !text.contains("looked at one") {
            return;
        }
        let lines = store.refreshes().ok().flatten().unwrap_or_default();
        let two = lines[0].runs.iter().find(|r| r.probe == "two");
        let two = two.map(|r| ordo_store::view::seen(&store, &r.run));
        assert!(matches!(two, Some(Ok(s)) if s.state == RunState::Waiting));
        for r in lines[0].runs.iter().filter(|r| r.probe != "three") {
            let request = ordo_store::cancel::Request {
                schema: ordo_store::cancel::SCHEMA,
                id: r.run.clone(),
                at: crate::runs::now(),
                by: "someone".into(),
                pid: 1,
                tty: None,
                step: None,
            };
            store
                .request_cancel(&request)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    });
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Failed, "{shown}");
    let all = records(s.store());
    let cancelled = |steps| (RunState::Cancelled, Some("cancelled"), steps);
    assert_eq!(end_of(&all["one"]), cancelled(1));
    assert_eq!(end_of(&all["two"]), cancelled(0));
    assert_eq!(end_of(&all["three"]), (RunState::Succeeded, None, 1));
    for id in ["one", "two"] {
        let by = all[id].cancel.as_ref().map(|c| c.source);
        assert_eq!(by, Some(CancelSource::Request), "{id}");
    }
}

#[test]
fn the_run_of_a_command_that_was_cancelled_before_its_turn_did_not_start_d154() {
    let Some((_f, s, _)) = commanded("command-cancelled") else {
        return;
    };
    let (human, _asked) = presses("looked at first", || "a");
    let (end, shown) = refresh(&s, &[], human);
    assert_eq!(exit(end), Exit::Cancelled, "{shown}");
    let [a, b] = on_the_page(s.store(), &s.project());
    let run = a.newest.as_ref().and_then(|n| n.run.clone());
    let (command, own) = checked(s.store(), &run.unwrap_or_default());
    assert_eq!((command.len(), own.len()), (1, 0));
    for r in [&a, &b] {
        let not_started = vec![Stale::NotStarted];
        let want = (ProbeState::NotRun, Some(CANCELLED), false, not_started);
        assert_eq!(read(r), want);
    }
}
