//! Tests of the record view: every field drawn in its tab, the Agent view, a step's output, and
//! the ways to it.

use std::collections::BTreeSet;
use std::sync::Arc;

use ordo_model::facts::field_names;
use ordo_operator::watched::{RecordRead, visible_record};
use ratatui::crossterm::event::KeyCode;
use serde_json::{Map, Value, json};

use crate::read::Snapshot;
use crate::record::{RecordTab, RecordView, tab_of};
use crate::testing::{Operated, draw, plain};

/// A value for everything the schema `at` allows, each text and number another one, and the
/// path and the value of each.
struct Filled<'a> {
    root: &'a Value,
    leaves: Vec<(String, String)>,
}

impl Filled<'_> {
    fn leaf(&mut self, path: &str, value: Value) -> Value {
        let text = value.as_str().map(str::to_owned);
        let text = text.unwrap_or_else(|| value.to_string());
        self.leaves.push((path.to_owned(), text));
        value
    }

    fn value(&mut self, path: &str, at: &Value) -> Value {
        if let Some(name) = at["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
            return self.value(path, &self.root["$defs"][name]);
        }
        for part in ["anyOf", "oneOf", "allOf"] {
            let some = at[part].as_array().into_iter().flatten();
            let mut some = some.filter(|s| s["type"] != "null");
            // The one with fields, when there is one.
            let first = some.clone().find(|s| s["type"] == "object");
            if let Some(first) = first.or_else(|| some.next()) {
                return self.value(path, first);
            }
        }
        if let Some(first) = at["enum"].as_array().and_then(|e| e.first()) {
            return self.leaf(path, first.clone());
        }
        if !at["const"].is_null() {
            return self.leaf(path, at["const"].clone());
        }
        let n = self.leaves.len() + 1000;
        let kind = at["type"].as_str().or(at["type"][0].as_str());
        match kind.unwrap_or("string") {
            "object" => self.object(path, at),
            "array" => json!([self.value(path, &at["items"])]),
            "boolean" => self.leaf(path, json!(true)),
            "integer" | "number" => self.leaf(path, json!(n)),
            _ => self.leaf(path, json!(format!("text-{n}"))),
        }
    }

    fn object(&mut self, path: &str, at: &Value) -> Value {
        let mut out = Map::new();
        for (name, field) in at["properties"].as_object().into_iter().flatten() {
            let path = match path {
                "" => name.clone(),
                path => format!("{path}.{name}"),
            };
            out.insert(name.clone(), self.value(&path, field));
        }
        if at["additionalProperties"].is_object() {
            let value = self.value(path, &at["additionalProperties"]);
            out.insert("key".to_owned(), value);
        }
        Value::Object(out)
    }
}

fn filled() -> (Value, Vec<(String, String)>) {
    let schema = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schema/v1");
    let schema = std::fs::read_to_string(schema.join("record.json"));
    let root = schema.unwrap_or_else(|e| panic!("{e}"));
    let root: Value = serde_json::from_str(&root).unwrap_or_else(|e| panic!("{e}"));
    let mut all = Filled {
        root: &root,
        leaves: Vec::new(),
    };
    let value = all.value("", &root);
    (value, all.leaves)
}

/// What each tab draws of `read`; the first step is chosen, and with `n` the second.
fn drawn(read: &RecordRead, agent: bool) -> Vec<(RecordTab, String)> {
    let seen = Arc::new(Snapshot {
        record: Some(Arc::new(read.clone())),
        ..Snapshot::default()
    });
    let mut out = Vec::new();
    let defaults = (&ordo_model::view::ViewConfig::default()).into();
    for tab in RecordTab::ALL {
        let mut text = String::new();
        for next in [false, true] {
            let mut view = RecordView::new(read.run.clone(), Some(agent), &defaults);
            view.open(tab);
            view.update(&seen, plain());
            if next {
                view.key(KeyCode::Char('n'));
                view.update(&seen, plain());
            }
            text.push_str(&draw(200, 300, |f| view.draw(f, f.area(), plain())));
        }
        out.push((tab, text));
    }
    out
}

/// Whether a line of `text` shows `name` with `value`.
fn has(text: &str, name: &str, value: &str) -> bool {
    text.lines().any(|l| {
        let words: Vec<&str> = l.split_whitespace().collect();
        let at = words.iter().position(|w| *w == name);
        at.is_some_and(|at| words[at..].contains(&value))
    })
}

#[test]
fn every_field_of_a_record_is_drawn_in_its_tab() {
    let (record, leaves) = filled();
    let paths: BTreeSet<_> = leaves.iter().map(|(p, _)| p.clone()).collect();
    let known = field_names("record");
    // A field with fields of its own is there with them.
    let deep = |f: &String| known.iter().any(|k| k.starts_with(&format!("{f}.")));
    let lost: Vec<_> = known
        .iter()
        .filter(|f| !deep(f) && !paths.contains(*f))
        .collect();
    assert!(lost.is_empty() && paths.len() > 100, "{lost:?}");

    let mut read = RecordRead::default();
    read.operator = record.clone();
    read.agent = record;
    for agent in [false, true] {
        let tabs = drawn(&read, agent);
        for (path, value) in &leaves {
            let tab = tab_of(path);
            let name = path.rsplit('.').next().unwrap_or(path);
            let text = &tabs[RecordTab::ALL.iter().position(|t| *t == tab).unwrap_or(0)].1;
            let text = text.replace('"', " ");
            // What is in a map stands under its key there.
            let there = has(&text, name, value) || has(&text, "key", value);
            assert!(there, "{path} {value}:\n{text}");
        }
    }
}

#[test]
fn what_the_agent_does_not_get_is_marked_and_never_drawn() {
    let (record, leaves) = filled();
    let whole: ordo_model::record::RunRecord =
        serde_json::from_value(record.clone()).unwrap_or_else(|e| panic!("{e}"));
    let agent = visible_record(&whole, true, false);
    let theirs = agent.to_string();
    let mut read = RecordRead::default();
    read.withheld = true;
    read.operator = record;
    read.agent = agent;
    let tabs = drawn(&read, true);
    let mut hidden = 0;
    for (path, value) in leaves.iter().filter(|(_, v)| v.contains("text-")) {
        let gone = !theirs.contains(value.as_str());
        hidden += usize::from(gone);
        for (tab, text) in &tabs {
            assert!(!gone || !text.contains(value.as_str()), "{path} in {tab:?}");
        }
    }
    assert!(hidden > 5, "{hidden}");
    for (tab, text) in &tabs {
        assert!(text.contains("⊘ withheld until release"), "{tab:?}");
    }
    let steps = &tabs[1].1;
    assert!(has(steps, "infos", "withheld") && has(steps, "actual", "withheld"));
}

#[test]
fn a_record_is_opened_read_and_released_and_the_agent_view_changes() {
    let Some(mut o) = Operated::new("record") else {
        return;
    };
    let sub = o.f.queue(1, "echo to-out; printf 'e\\033[31mrr\\n' >&2");
    o.take(&sub);
    o.until("approve: type");
    o.approve();
    o.until("ended, exit 0");
    o.typed("3");
    o.until("exits 0 now");
    o.key(KeyCode::Enter);
    let seen = o.until("[Summary]");
    assert!(
        seen.contains("✓ succeeded") || seen.contains("— succeeded"),
        "{seen}"
    );
    o.key(KeyCode::End);
    o.until("record_schema");
    let run = o.s.flows()[0].run.clone().unwrap_or_default();

    // The Output tab: normalised, raw, per stream.
    o.key(KeyCode::Right);
    o.key(KeyCode::Right);
    let seen = o.until_all(&["[Output]", "-- merged text --", "to-out"]);
    assert!(!seen.contains("\\x1b"), "{seen}");
    o.typed("ooR");
    o.until_all(&["-- err raw --", "e\\x1b[31mrr"]);
    o.typed("A");
    let seen = o.until("AGENT VIEW");
    assert!(seen.contains("⊘ withheld until release; ordo show --output and ordo log exit 8"));
    assert!(!seen.contains("e\\x1b[31mrr"), "{seen}");

    // The JSON is the command line's.
    o.typed("J");
    o.until_all(&["[JSON]", "\"approvals\": ["]);
    let read = Snapshot::read(&o.s, &o.c.watching(), &Snapshot::default());
    let read = read.record.unwrap_or_else(|| panic!("no record"));
    assert_eq!(read.agent["released"], false);
    assert!(read.agent["steps"][0].get("output").is_none());
    assert!(read.operator["steps"][0].get("output").is_some());

    // A release asks as it does in line mode; Enter is no.
    o.typed("r");
    o.until("to the agent? [y/N]");
    o.key(KeyCode::Enter);
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    o.until_all(&["[JSON]", "⊘ withheld until release"]);
    o.typed("r");
    o.until("to the agent? [y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    let seen = o.until("the agent sees all of it");
    assert!(!seen.contains("⊘"), "{seen}");

    // Its journal, and the way there by a typed command.
    o.key(KeyCode::Left);
    o.until_all(&["[Journal]", "\"ev\":\"created\""]);
    o.key(KeyCode::Esc);
    o.until("[3 Runs]");
    o.typed(&format!(":show {sub} --output"));
    o.key(KeyCode::Enter);
    o.until_all(&["[Output]", &run, "to-out"]);
    o.typed(":show s-none");
    o.key(KeyCode::Enter);
    o.until("s-none is not in 3 Runs (exit 12)");
    let sub = o.f.queue(2, "true");
    o.typed(&format!(":show {sub}"));
    o.see();
    o.key(KeyCode::Enter);
    o.until_all(&["[2 Queue]", "has no run yet, and no record"]);

    // Bytes that changed after the release are not vouched for (exit 13).
    let raw = o.f.store().run_dir(&run).join("steps/1/out.raw");
    std::fs::write(raw, "other").unwrap_or_else(|e| panic!("{e}"));
    o.typed(&format!(":show {run}"));
    o.see();
    o.key(KeyCode::Enter);
    let seen = o.until("output hash mismatch for");
    assert!(seen.contains("▲"), "{seen}");
}
