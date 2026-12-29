//! What the agent sees of a queued entry (spec 13.6, D187): its submission while there is no run,
//! and of a run no more than before that section.

mod common;

use common::{Fixture, approve, code, err, out, submit};
use ordo_store::ProjectStore;
use serde_json::{Value, json};

/// Every value that only the submission has, `made-` what only the run makes.
const BLOCK: &str = r#"{"schema":1,"kind":"block","title":"the free space","context":"plan step 6",
  "submitted_by":"another session","executor":"sh","timeout":"5m","locks":["host:main"],
  "script":"echo made-$((40+2))\nordo_info seen \"made-$((1+1))\"\nordo_gate n $((3+4))",
  "gates":[{"name":"n","eq":"7","waivable":true}],"outcomes":[{"when":"n is not 7","action":"stop here"}]}"#;

const PIPELINE: &str = r#"schema = 1
id = "tidy"
kind = "pipeline"
title = "tidy {{ inputs.target }}"
[inputs.target]
type = "string"
pattern = ".*"
[inputs.count]
type = "int"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "echo made-$((40+2)) $ORDO_INPUT_TARGET\nordo_info seen \"made-$((1+1))\"\nordo_gate n $((3+4))"
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
"#;

fn fixture(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    let pipelines = "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n";
    f.edit_project("name = \"Example\"\n", pipelines);
    f.put(".ordo/pipelines/tidy.toml", PIPELINE);
    f
}

/// With a rule for `hush-<digits>`, one over several lines and one for a number.
fn redacting(tag: &str) -> Fixture {
    let f = fixture(tag);
    let rule =
        |name: &str, of: &str| format!("[[policy.redact]]\nname = \"{name}\"\npattern = '{of}'\n");
    let rules =
        rule("tok", "hush-[0-9]+") + &rule("key", "(?s)BEGIN.*END") + &rule("pin", "^4711$");
    f.edit_project("[policy.release]", &format!("{rules}[policy.release]"));
    f
}

fn start(f: &Fixture) -> String {
    let given = ["--input", "target=beta", "--input", "count=3"];
    let o = f.run(&[&["submit", "pipeline", "tidy"][..], &given].concat(), "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    out(&o).trim().to_owned()
}

/// Queues a text that `ordo submit` would refuse or that it has no option for.
fn enqueue(f: &Fixture, text: &[u8]) -> String {
    // The state dir of the project is made by the first command that uses it.
    assert_eq!(code(&f.run(&["status"], "")), 0);
    let id = store(f).enqueue_new(text);
    id.unwrap_or_else(|e| panic!("{e}"))
}

fn store(f: &Fixture) -> ProjectStore {
    ProjectStore::new(f.project_state())
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

fn show(f: &Fixture, id: &str) -> Value {
    let o = f.run(&["show", id, "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    parsed(&out(&o))
}

fn titles(f: &Fixture) -> Value {
    parsed(&out(&f.run(&["status", "--json"], "")))["queued_titles"].clone()
}

fn event(f: &Fixture, run: &str, ev: &str, fields: Value) {
    let e = ordo_store::Event {
        t: "2026-12-29T00:00:00.000Z".into(),
        mono_ms: 0,
        ev: ev.into(),
        fields: fields.as_object().cloned().unwrap_or_default(),
    };
    let written = store(f).append_event(run, &e);
    written.unwrap_or_else(|e| panic!("{e}"));
}

/// No output, actual value or info, and nothing that reads them.
fn withheld(f: &Fixture, id: &str, state: &str) {
    for args in [&["show", id][..], &["show", id, "--json"]] {
        let text = out(&f.run(args, ""));
        assert!(
            !text.contains("made-42") && !text.contains("made-2"),
            "{state}: {text}"
        );
        assert!(!text.contains("\"actual\""), "{state}: {text}");
    }
    assert_eq!(code(&f.run(&["show", id, "--output"], "")), 8, "{state}");
    assert_eq!(code(&f.run(&["log", id], "")), 8, "{state}");
}

/// `show` of a run is what the store's own view of the run gives, which knows no submission.
fn as_a_run(f: &Fixture, id: &str, run: &str, state: &str) -> Value {
    let mut seen = ordo_store::view::seen(&store(f), run).unwrap_or_else(|e| panic!("{e:?}"));
    seen.rehash(&store(f), run);
    let view = ordo_store::view::show_json(run, &seen);
    let shown = show(f, id);
    assert_eq!(shown, view, "{state}");
    assert_eq!(titles(f), json!([]), "{state}");
    shown
}

/// Every state of an entry from queued to released: the submission until there is a run, and from
/// then on what the agent saw before D187.
fn walks(f: &Fixture, submit: &dyn Fn(&Fixture) -> String, title: &str, written: &Value) {
    let submission = |id: &str, state: &str| {
        let shown = show(f, id);
        assert_eq!(shown["state"], state);
        assert_eq!(shown["as_submitted"], *written, "{state}");
        assert_eq!(shown["title"], title, "{state}");
        assert_eq!(
            (&shown["released"], &shown["error"]),
            (&json!(false), &Value::Null)
        );
        let note = shown["note"].as_str().unwrap_or_default();
        assert!(
            note.contains("as submitted") && note.contains("no approval"),
            "{note}"
        );
        let text = out(&f.run(&["show", id], ""));
        assert!(
            text.starts_with(&format!("{id}: {state}\n{note}\n")),
            "{text}"
        );
        withheld(f, id, state);
    };

    let gone = submit(f);
    assert_eq!(code(&f.run(&["withdraw", &gone], "")), 0);
    submission(&gone, "withdrawn");
    assert_eq!(titles(f), json!([]));

    let id = submit(f);
    submission(&id, "queued");
    let queued = titles(f);
    assert_eq!(
        (&queued[0]["id"], &queued[0]["title"]),
        (&json!(id), &json!(title))
    );
    assert_eq!(queued[0]["pipeline"], written["pipeline"]);
    let status = out(&f.run(&["status"], ""));
    assert!(
        status.contains(&format!("queued: {id}\n  {id}: {title}")),
        "{status}"
    );

    let taken = store(f).take(&id);
    taken.unwrap_or_else(|e| panic!("{e}"));
    submission(&id, "taken by the operator client");
    assert_eq!(titles(f), json!([]));

    // There is a run from here on. Its journal gets the events of each state in turn.
    let run = "r-20261229T000000Z-abcd";
    let made = store(f).create_run(run);
    made.unwrap_or_else(|e| panic!("{e}"));
    let created = json!({ "submission": id, "title": title, "release_required": true });
    let blocked = json!({ "reason": "lock", "lock": "host:main" });
    let steps = [
        ("created", created, "awaiting_start"),
        ("approved", json!({ "refresh": "f-1" }), "waiting"),
        ("blocked", blocked, "blocked"),
        (
            "lock-acquired",
            json!({ "locks": ["host:main"] }),
            "waiting",
        ),
        ("step-started", json!({ "n": 1, "id": "main" }), "running"),
        ("waiting", json!({ "next": "waiver main" }), "waiting_human"),
    ];
    for (ev, fields, state) in steps {
        event(f, run, ev, fields);
        let shown = as_a_run(f, &id, run, state);
        assert_eq!(shown["state"], state, "{ev}");
        let names: Vec<&String> = shown
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            names,
            ["record_schema", "released", "run", "state", "title"],
            "{state}"
        );
        withheld(f, &id, state);
    }
    let removed = std::fs::remove_dir_all(store(f).run_dir(run));
    removed.unwrap_or_else(|e| panic!("{e}"));
    let left = store(f).finish_take(&id);
    left.unwrap_or_else(|e| panic!("{e}"));

    // A real run, to its end and its release.
    let id = submit(f);
    assert_eq!(approve(f, &id), 0);
    let run = store(f).run_for_submission(&id).ok().flatten();
    let run = run.unwrap_or_else(|| panic!("no run"));
    let shown = as_a_run(f, &id, &run, "ended");
    assert_eq!(
        (&shown["state"], &shown["released"]),
        (&json!("succeeded"), &json!(false))
    );
    withheld(f, &id, "ended");
    let mut pty = f.pty(&["release", &run]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let shown = as_a_run(f, &id, &run, "released");
    assert_eq!(shown["released"], true);
    assert_eq!(shown["steps"][0]["gates"][0]["actual"], "7");
}

#[test]
fn a_block_is_shown_as_submitted_until_it_has_a_run_and_a_run_shows_no_more_than_before() {
    let f = fixture("queued-block");
    let mut written = parsed(BLOCK);
    written["rc"] = json!(0);
    written["tty"] = json!(false);
    walks(&f, &|f| submit(f, BLOCK), "the free space", &written);
}

#[test]
fn a_pipeline_is_shown_with_its_untemplated_title_and_inputs_and_never_a_script() {
    let f = fixture("queued-start");
    let id = start(&f);
    for args in [&["show", id.as_str()][..], &["show", &id, "--json"]] {
        let text = out(&f.run(args, ""));
        assert!(
            !text.contains("made-") && !text.contains("ordo_gate"),
            "{text}"
        );
    }
    let text = out(&f.run(&["show", &id], ""));
    let lines = "pipeline: tidy\ntitle: tidy {{ inputs.target }}\ninputs: count = \"3\"\ninputs: target = \"beta\"\n";
    assert!(text.contains(lines), "{text}");
    let status = out(&f.run(&["status"], ""));
    assert!(
        status.contains("tidy {{ inputs.target }} (pipeline tidy)"),
        "{status}"
    );

    // The definition went away since: the request is as it was, and no title is made up.
    f.put(
        ".ordo/pipelines/tidy.toml",
        &PIPELINE.replace("\"tidy\"", "\"other\""),
    );
    let shown = show(&f, &id);
    assert_eq!(shown["error"], "the pipeline is not defined now");
    assert_eq!(
        (&shown["title"], &shown["as_submitted"]["pipeline"]),
        (&Value::Null, &json!("tidy"))
    );
    assert!(out(&f.run(&["status"], "")).contains("no title: the pipeline is not defined now"));
}

#[test]
fn a_start_request_walks_through_the_same_states() {
    let f = fixture("queued-walk");
    let written = json!({ "schema": 1, "kind": "start", "pipeline": "tidy",
        "inputs": { "count": "3", "target": "beta" } });
    walks(&f, &start, "tidy {{ inputs.target }}", &written);
}

#[test]
fn every_field_of_a_block_is_in_the_text() {
    let f = fixture("queued-text");
    let id = submit(&f, BLOCK);
    let text = out(&f.run(&["show", &id], ""));
    for line in [
        "title: the free space",
        "context: plan step 6",
        "submitted_by: another session (a label, not verified)",
        "executor: sh",
        "tty: false",
        "rc: 0",
        "timeout: 5m",
        "locks: host:main",
        "outcomes: {\"action\":\"stop here\",\"when\":\"n is not 7\"}",
        "  | ordo_gate n $((3+4))",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}:\n{text}");
    }
    assert!(
        text.contains("gates: {") && text.contains("\"waivable\":true"),
        "{text}"
    );
}

#[test]
fn the_redaction_rules_go_over_everything_first() {
    let f = redacting("queued-redact");
    let block = json!({ "schema": 1, "kind": "block", "title": "with hush-1", "context": "hush-2",
        "submitted_by": "hush-3", "executor": "sh", "timeout": "5m", "locks": ["host:hush-4"],
        "script": "echo hush-5\necho hu\u{1b}[0msh-6\nBEGIN\ninner-7\nEND\necho kept",
        "gates": [{ "name": "n", "eq": "hush-8" }, { "name": "m", "int": { "ge": 4711 } }],
        "outcomes": [{ "when": "hush-9", "action": "hush-10" }] });
    let start = json!({ "schema": 1, "kind": "start", "pipeline": "tidy",
        "inputs": { "target": "hush-11", "count": 4711, "hush-12": "a", "hush-13": "b" } });
    let ids = [&block, &start].map(|s| enqueue(&f, s.to_string().as_bytes()));
    let all = |id: &str| {
        let of = |args: &[&str]| out(&f.run(args, ""));
        of(&["show", id])
            + &of(&["show", id, "--json"])
            + &of(&["status"])
            + &of(&["status", "--json"])
    };
    for id in &ids {
        let text = all(id);
        for secret in ["hush-", "sh-6", "inner-7", "4711"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        assert!(
            text.contains("[REDACTED:tok]") && text.contains("[REDACTED:pin]"),
            "{text}"
        );
    }
    let shown = show(&f, &ids[0]);
    assert_eq!(shown["title"], "with [REDACTED:tok]");
    assert_eq!(
        shown["as_submitted"]["script"],
        "echo [REDACTED:tok]\n[REDACTED:tok]\n[REDACTED:key]\necho kept"
    );
    // Neither of two inputs whose names become the same is left out.
    let inputs = show(&f, &ids[1])["as_submitted"]["inputs"].clone();
    assert_eq!(inputs.as_object().map(|i| i.len()), Some(4), "{inputs}");
}

#[test]
fn control_characters_are_shown_and_never_written() {
    let f = fixture("queued-control");
    let odd = "a\u{1b}[2J\u{9b}31m\u{202e}b\u{7f}\u{e0041}";
    let block = json!({ "schema": 1, "kind": "block", "title": odd, "context": "one\ntwo",
        "executor": "sh", "no_gates": odd, "script": format!("echo {odd}\r\ntrue") });
    let id = enqueue(&f, block.to_string().as_bytes());
    for args in [
        &["show", id.as_str()][..],
        &["show", &id, "--json"],
        &["status"],
        &["status", "--json"],
    ] {
        let text = out(&f.run(args, ""));
        let kept = text.chars().filter(|c| *c != '\n');
        let kept: String = kept.collect();
        assert_eq!(ordo_exec::visible::text(&kept), kept, "{args:?}");
        assert!(text.contains("b\\"), "{args:?}: {text}");
    }
    let text = out(&f.run(&["show", &id], ""));
    assert!(text.contains("context: one\\ntwo\n"), "{text}");
    assert!(
        text.contains("title: a\\x1b[2J\\u{9b}31m\\u{202e}b\\x7f\\u{e0041}\n"),
        "{text}"
    );
    // The JSON has the same value for a reader.
    assert_eq!(show(&f, &id)["title"], odd);
    assert_eq!(titles(&f)[0]["title"], odd);
}

#[test]
fn a_damaged_entry_says_so_and_shows_nothing_of_itself() {
    let f = redacting("queued-damaged");
    let cut = &BLOCK.as_bytes()[..BLOCK.len() - 20];
    let field = BLOCK.replacen("\"context\"", "\"half-told\"", 1);
    let value = BLOCK.replacen("\"5m\"", "{\"half-told\": 1}", 1);
    let schema = BLOCK.replacen("\"schema\":1", "\"schema\":99", 1);
    let start = r#"{"schema":1,"kind":"start","pipeline":["half-told"]}"#;
    let entries = [
        b"half-told \xff\x1b[2J".to_vec(),
        Vec::new(),
        cut.to_vec(),
        field.into_bytes(),
        value.into_bytes(),
        schema.into_bytes(),
        start.as_bytes().to_vec(),
    ];
    for bytes in entries {
        let id = enqueue(&f, &bytes);
        let shown = show(&f, &id);
        let error = shown["error"].as_str().unwrap_or_default();
        assert!(error.starts_with("damaged: "), "{shown}");
        assert_eq!(
            (&shown["title"], &shown["as_submitted"]),
            (&Value::Null, &Value::Null)
        );
        let text = out(&f.run(&["show", &id], ""));
        assert_eq!(text, format!("{id}: queued\nerror: {error}\n"));
        let status = out(&f.run(&["status"], "")) + &out(&f.run(&["status", "--json"], ""));
        assert!(
            status.contains(&format!("{id}: no title: damaged: ")),
            "{status}"
        );
        for part in ["half-told", "free space", "made-", "\u{1b}"] {
            assert!(
                !(shown.to_string() + &status).contains(part),
                "{part}: {shown} {status}"
            );
        }
    }
}
