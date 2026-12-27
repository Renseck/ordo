//! `ordo refresh` end to end (spec 16, 13.1): one hash for every run, the exit codes, and what a
//! client that dies halfway leaves.

mod common;

use common::console::{
    answer, asks, close, console, go, hash_at, press, press_until, quit, viewing,
};
use common::{Fixture, code, document_hash, err, out};
use serde_json::Value;

/// A probe: `SCRIPT` is its step.
const PROBE: &str = r#"schema = 1
id = "ID"
kind = "probe"
title = "the ID"
stale_after = "1h"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = "SCRIPT"
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
timeout = "1m"
script = "echo tidied ID"
no_gates = "cleanup"
"#;

fn define(f: &Fixture, probes: &[(&str, &str)]) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    for (id, script) in probes {
        let text = PROBE.replace("ID", id).replace("SCRIPT", script);
        f.put(&format!(".ordo/pipelines/{id}.toml"), &text);
    }
}

/// The hash of the refresh document. Each run in the view has a document hash of its own.
fn refresh_hash(text: &str) -> String {
    let at = text.find("refresh document sha256: ");
    document_hash(&text[at.unwrap_or_else(|| panic!("no hash in {text}"))..])
}

/// The record of each probe's only run.
fn record(f: &Fixture, probe: &str) -> Value {
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    let runs = runs.unwrap_or_else(|e| panic!("{e}")).flatten();
    let texts = runs.filter_map(|e| std::fs::read_to_string(e.path().join("record.json")).ok());
    let mut all = texts.map(|t| serde_json::from_str(&t).unwrap_or_else(|e| panic!("{e}")));
    let of = |r: &Value| r["probe"]["id"] == probe && r["kind"] == "probe";
    all.find(of)
        .unwrap_or_else(|| panic!("no record of {probe}"))
}

#[test]
fn one_hash_runs_every_probe_and_the_exit_code_says_what_became_of_them() {
    let f = Fixture::new("refresh");
    define(&f, &[("bad", "echo seen; exit 3"), ("good", "echo looked")]);
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    assert!(
        text.contains("ordo cannot verify that a probe only reads"),
        "{text}"
    );
    pty.type_line(&refresh_hash(&text)[..8]);
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let text = pty.text();
    assert!(text.contains("=== bad (1 of 2): r-"), "{text}");
    assert!(text.contains("=== good (2 of 2): r-"), "{text}");
    assert_eq!(record(&f, "bad")["reason"], "rc");
    assert_eq!(record(&f, "good")["state"], "succeeded");

    let mut pty = f.pty(&["refresh", "good"]);
    let text = pty.expect("or n to decline");
    assert!(!text.contains("probe bad"), "{text}");
    pty.type_line(&refresh_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());

    let mut pty = f.pty(&["refresh", "good"]);
    pty.expect("or n to decline");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert!(pty.text().contains("declined; no probe's result changes"));

    let mut pty = f.pty(&["refresh", "absent"]);
    assert_eq!(pty.wait(), 12, "{}", pty.text());
    // Not in an agent's hands (hard rule 4).
    let o = f.run(&["refresh"], "");
    assert_eq!(code(&o), 14, "{}", err(&o));
}

#[test]
fn a_client_that_dies_halfway_leaves_every_run_with_an_end_and_one_offer_d156() {
    let f = Fixture::new("refkill");
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    let hang = format!("echo b is here; while [ ! -e '{stop}' ]; do :; done");
    define(&f, &[("a", "echo a"), ("b", &hang), ("c", "echo c")]);
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    pty.type_line(&refresh_hash(&text)[..8]);
    // Its script is in the view too.
    pty.expect("=== b (2 of 3)");
    pty.expect("\nb is here");
    // First that the last one waits: in `status`, and in `runs` with that state.
    let o = f.run(&["status", "--json"], "");
    let status: Value = serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}"));
    let active = status["active"].as_array().cloned().unwrap_or_default();
    let states: Vec<_> = active.iter().map(|a| (&a["title"], &a["state"])).collect();
    let json = |s: &str| Value::String(s.into());
    let (b, running, c, waiting) = (
        json("the b"),
        json("running"),
        json("the c"),
        json("waiting"),
    );
    let mut want = vec![(&b, &running), (&c, &waiting)];
    // Two runs of one second have no order of their own.
    want.sort_by_key(|(title, _)| states.iter().position(|(t, _)| t == title));
    assert_eq!(states, want);
    let o = f.run(&["runs", "--state", "waiting"], "");
    let rows = out(&o);
    assert!(rows.contains("waiting") && rows.contains("the c"), "{rows}");
    assert_eq!(rows.lines().count(), 1, "{rows}");
    pty.kill();
    std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));

    // Nothing goes on by itself; of the two without an end only the one that started a step has a
    // clean-up to offer.
    let mut pty = f.pty(&["approve"]);
    let text = pty.expect("or n to decline: ");
    let run = |probe: &str| {
        record(&f, probe)["run"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    assert!(
        text.contains(&format!("RECOVERY of interrupted run {}", run("b"))),
        "{text}"
    );
    pty.type_line("n");
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let text = pty.text();
    assert_eq!(
        text.matches("RECOVERY of interrupted run").count(),
        1,
        "{text}"
    );
    assert_eq!(record(&f, "a")["state"], "succeeded");
    for probe in ["b", "c"] {
        let r = record(&f, probe);
        assert_eq!(r["state"], "interrupted", "{r}");
        assert_eq!(r["reason"], "operator-client-died", "{r}");
        assert!(
            r["refresh"]["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("f-")),
            "{r}"
        );
        assert!(!text.contains(&format!("=== {probe} (")), "{text}");
    }
    assert!(record(&f, "c")["started"].is_null());
}

/// `ordo status --probes` as the agent runs it: the JSON, and the text beside it.
fn page(f: &Fixture) -> (Value, String) {
    let o = f.run(&["status", "--probes", "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    let json = serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}"));
    let o = f.run(&["status", "--probes"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    (json, out(&o))
}

/// The results of `probe` on the page.
fn results(page: &Value, probe: &str) -> Vec<Value> {
    let all = page["probes"].as_array().cloned().unwrap_or_default();
    let of = all.into_iter().find(|p| p["id"] == probe);
    let of = of.unwrap_or_else(|| panic!("no {probe} in {page}"));
    of["results"].as_array().cloned().unwrap_or_default()
}

fn refresh_all(f: &Fixture) {
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    pty.type_line(&refresh_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}

/// Waits (10 s at most) until the operator client reads as `want`: a killed one's lock may be freed
/// late.
fn client_is(f: &Fixture, want: &str) -> (Value, String) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let (json, text) = page(f);
        if json["operator_client"] == want {
            return (json, text);
        }
        assert!(std::time::Instant::now() < until, "{json}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn the_page_shows_nothing_of_an_unreleased_run_that_show_withholds_d150() {
    let f = Fixture::new("probeview");
    let said = f.root.join("said").to_string_lossy().replace('\\', "/");
    let script = format!("read -r v < '{said}'; ordo_gate free $v; ordo_info note info-$v");
    define(&f, &[("disk", &script)]);
    f.edit(
        ".ordo/pipelines/disk.toml",
        "  no_gates = \"demo\"\n",
        "  gates = [{ name = \"free\", match = \"secret-.*\" }]\n",
    );
    let mut runs = Vec::new();
    for value in ["secret-first", "secret-second"] {
        f.file("said", &format!("{value}\n"));
        refresh_all(&f);
        let run = results(&page(&f).0, "disk")[0]["run"].clone();
        runs.push(run.as_str().unwrap_or_default().to_owned());
    }
    assert_ne!(runs[0], runs[1]);

    let (json, text) = page(&f);
    let r = &results(&json, "disk")[0];
    let gates =
        serde_json::json!([{ "step": "look", "name": "free", "result": "pass", "actual": null }]);
    for (a, run) in [(r, &runs[1]), (&r["previous"], &runs[0])] {
        assert_eq!(a["run"], **run, "{r}");
        assert_eq!(a["state"], "succeeded");
        assert_eq!(a["released"], false);
        assert_eq!(a["gates"], gates);
        assert_eq!(a["infos"], serde_json::json!([]));
    }
    assert_eq!(r["stale"], false, "{r}");
    for shown in [json.to_string(), text.clone()] {
        assert!(!shown.contains("secret"), "{shown}");
        assert!(!shown.contains("info-"), "{shown}");
    }
    assert_eq!(text.matches("withheld until release").count(), 2, "{text}");
    assert!(text.contains("gate look.free: pass"), "{text}");
    assert!(text.contains("cannot verify that a probe only reads"));
    assert_eq!(json["read_only_verified"], false);

    // The human releases the newest one: that one is shown, the previous one is not.
    let mut pty = f.pty(&["release", &runs[1]]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let (json, text) = page(&f);
    let r = &results(&json, "disk")[0];
    assert_eq!(r["released"], true, "{r}");
    assert_eq!(r["gates"][0]["actual"], "secret-second");
    let info =
        serde_json::json!([{ "step": "look", "name": "note", "value": "info-secret-second" }]);
    assert_eq!(r["infos"], info);
    assert_eq!(r["previous"]["released"], false);
    for shown in [json.to_string(), text] {
        assert!(shown.contains("info-secret-second"), "{shown}");
        assert!(!shown.contains("secret-first"), "{shown}");
    }
}

#[test]
fn the_page_says_why_a_result_is_stale_and_always_exits_0_d154() {
    let f = Fixture::new("probestale");
    define(
        &f,
        &[
            ("changed", "echo a"),
            ("each", "echo a"),
            ("fresh", "echo a"),
            ("gone", "echo a"),
            ("old", "echo a"),
        ],
    );
    f.edit(
        ".ordo/pipelines/old.toml",
        "stale_after = \"1h\"",
        "stale_after = \"1s\"",
    );
    f.edit(
        ".ordo/pipelines/each.toml",
        "stale_after = \"1h\"\n",
        "stale_after = \"1h\"\nfor_each = \"host\"\n[inputs.host]\ntype = \"choice\"\nchoices.glob = \"hosts/*.txt\"\n",
    );
    f.put("hosts/a.txt", "");
    f.put("hosts/b.txt", "");
    let (json, text) = page(&f);
    let never = &results(&json, "fresh")[0];
    assert_eq!(never["state"], Value::Null, "{never}");
    assert_eq!(never["stale_because"], serde_json::json!(["no-attempt"]));
    assert!(text.contains("no attempt"), "{text}");
    refresh_all(&f);

    let path = |rel: &str| f.repo().join(rel);
    std::fs::remove_file(path("hosts/b.txt")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_file(path(".ordo/pipelines/gone.toml")).unwrap_or_else(|e| panic!("{e}"));
    f.edit(".ordo/pipelines/changed.toml", "echo a", "echo b");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (json, text) = page(&f);
    let because = |json: &Value, probe: &str| -> Vec<Value> {
        let of = results(json, probe).into_iter();
        of.map(|r| {
            assert_eq!(r["state"], "succeeded", "{r}");
            assert_eq!(
                r["stale"],
                r["stale_because"] != serde_json::json!([]),
                "{r}"
            );
            r["stale_because"].clone()
        })
        .collect()
    };
    let is = |list: &[&str]| serde_json::json!(list);
    assert_eq!(because(&json, "fresh"), [is(&[])]);
    assert_eq!(because(&json, "old"), [is(&["age"])]);
    assert_eq!(because(&json, "changed"), [is(&["definition-changed"])]);
    assert_eq!(because(&json, "each"), [is(&[]), is(&["not-listed"])]);
    assert_eq!(because(&json, "gone"), [is(&["not-defined"])]);
    for line in [
        "    fresh",
        "gone: no longer defined",
        "STALE: no longer listed",
        "  b.txt: succeeded, r-",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }

    // A line that does not parse: everything is stale, and the page names the file and the line.
    let history = f.project_state().join("refreshes.jsonl");
    let mut lines = std::fs::read_to_string(&history).unwrap_or_else(|e| panic!("{e}"));
    lines.push_str("{\"damaged\n");
    std::fs::write(&history, lines).unwrap_or_else(|e| panic!("{e}"));
    let (json, text) = page(&f);
    assert_eq!(json["history_error"]["line"], 2, "{json}");
    assert_eq!(because(&json, "fresh"), [is(&["history-unreadable"])]);
    assert!(text.contains("refreshes.jsonl, line 2: "), "{text}");
    // An id and the probes are two questions.
    let o = f.run(&["status", "--probes", "r-20260101T000000Z-00aa"], "");
    assert_eq!(code(&o), 2);
}

#[test]
fn a_client_that_was_killed_halfway_reads_as_died_before_the_next_start_d154() {
    let f = Fixture::new("probekill");
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    let hang = format!("echo b is here; while [ ! -e '{stop}' ]; do :; done");
    define(&f, &[("a", "echo a"), ("b", &hang), ("c", "echo c")]);
    let mut pty = f.pty(&["refresh"]);
    let text = pty.expect("or n to decline");
    pty.type_line(&refresh_hash(&text)[..8]);
    pty.expect("=== b (2 of 3)");
    pty.expect("\nb is here");
    let states = |json: &Value| ["a", "b", "c"].map(|p| results(json, p)[0]["state"].clone());
    // First that it lived.
    let (json, _) = client_is(&f, "running");
    assert_eq!(states(&json), ["succeeded", "running", "waiting"]);
    pty.kill();
    let (json, text) = client_is(&f, "not running");
    std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(states(&json), ["succeeded", "client-died", "client-died"]);
    assert_eq!(results(&json, "a")[0]["stale"], false);
    for probe in ["b", "c"] {
        let r = &results(&json, probe)[0];
        assert_eq!(r["stale_because"][0], "client-died", "{r}");
    }
    let died = "the operator client died; the outcome is recorded at the next start";
    assert_eq!(text.matches(died).count(), 2, "{text}");
    // Looking wrote nothing: the runs still have no end.
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    let runs = runs.unwrap_or_else(|e| panic!("{e}")).flatten();
    let open = runs.filter(|r| !r.path().join("record.json").exists());
    assert_eq!(open.count(), 2);
}

/// The question for the hash of a refresh of `n` runs.
fn hash_of(n: usize) -> String {
    let runs = if n == 1 { "run" } else { "runs" };
    format!("approve {n} {runs}: type the first 8 hex digits")
}

#[test]
fn a_refresh_in_the_console_passes_the_gates_of_line_mode_and_a_cancel_is_for_one_run_d153() {
    let f = Fixture::new("refresh-console");
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    let wait =
        format!("echo here; PATH=/usr/bin:/bin:$PATH; while [ ! -e '{stop}' ]; do sleep 0.2; done");
    define(&f, &[("a", &wait), ("b", &wait), ("c", "echo c")]);
    let mut pty = console(&f);
    go(&mut pty, "5 Status");
    pty.shows_that("the first probe selected", |t| t.contains("stale 3"));
    let page = |t: &str| t.contains("[5 Status]") && !viewing(t);
    press(&mut pty, b"r", "3 of 3 chosen", page);
    // The last one is left out by its mark; nothing exists yet.
    let on = |t: &str| t.contains("> [x] a");
    press_until(
        &mut pty,
        b"\x1b[F",
        "c selected",
        |t| t.contains("> [x] c"),
        on,
    );
    press(&mut pty, b" ", "2 of 3 chosen", |t| {
        t.contains("3 of 3 chosen")
    });
    let runs = || std::fs::read_dir(f.project_state().join("runs")).map_or(0, Iterator::count);
    assert_eq!(runs(), 0);
    let prompt = hash_of(2);
    press(&mut pty, b"\r", &prompt, |t| t.contains("2 of 3 chosen"));
    // What is no hash approves nothing.
    for wrong in ["a", "y", "00000000"] {
        answer(&mut pty, &prompt, wrong);
        pty.shows(&["that is not the refresh document's hash"]);
    }
    asks(&pty, &prompt);
    assert_eq!(runs(), 0, "a run was approved");
    let digits = hash_at(&mut pty, &prompt, "refresh document sha256: ");
    answer(&mut pty, &prompt, &digits);

    // y cancels the run that is named, and the next one starts.
    let whole = "the whole refresh (a), or nothing [N]";
    pty.shows(&["► running", "step look"]);
    let running = |t: &str| t.contains("m messages or output");
    press(&mut pty, b"c", whole, running);
    answer(&mut pty, whole, "y");
    pty.shows_that("the first one cancelled, the next at its step", |t| {
        t.contains("cancelled") && t.contains("► running") && t.contains("step look")
    });
    std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
    pty.shows(&["ended, exit 1"]);
    assert_eq!(record(&f, "a")["state"], "cancelled");
    let b = record(&f, "b");
    assert_eq!(b["state"], "succeeded", "{b}");
    assert_eq!(
        b["refresh"],
        record(&f, "a")["refresh"],
        "one approval for both"
    );
    assert_eq!(runs(), 2);
    close(&mut pty);
    quit(&mut pty);
}
