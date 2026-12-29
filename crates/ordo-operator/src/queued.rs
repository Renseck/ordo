//! What the agent sees of a queue entry that has no run (spec 13.6, D187): its submission, as
//! submitted. `ordo status`, `ordo show` and the console's Agent view call this one module. The
//! project's redaction rules go over every text first, because a human can submit too. An entry
//! that cannot be read as a submission says so, and nothing of its content is told.

use std::io::ErrorKind;

use ordo_exec::redact::Rules;
use ordo_exec::visible;
use ordo_model::facts::{QueuedTitle, SCHEMA};
use ordo_store::view::{Target, target};
use ordo_store::{ProjectStore, QueueState};
use serde_json::{Map, Value, json};

use crate::ctx::Project;
use crate::driver::redact_rules;
use crate::exit::Fail;
use crate::facts::{Submitted, submitted};

/// What every view of a submission says of itself.
const NOTE: &str = "as submitted: this is no approval, and what runs can differ from it";

/// The fields of a submission in the order they are shown; one that is not here comes behind them.
const ORDER: [&str; 17] = [
    "pipeline",
    "title",
    "context",
    "submitted_by",
    "executor",
    "tty",
    "rc",
    "timeout",
    "locks",
    "gates",
    "no_gates",
    "parsers",
    "outcomes",
    "inputs",
    "script",
    "kind",
    "schema",
];

/// A queue entry without a run, as the agent may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unstarted {
    id: String,
    state: &'static str,
    title: Option<String>,
    error: Option<String>,
    submission: Option<Value>,
}

/// What an id names, for `ordo show`.
pub enum Found {
    /// A run.
    Run(String),
    /// An entry without one.
    Unstarted(Unstarted),
}

/// The entry or the run that `id` names. An entry that moves on while it is read is looked up again,
/// so a run that started meanwhile is shown as a run.
pub fn find(project: &Project, store: &ProjectStore, id: &str) -> Result<Found, Fail> {
    let mut tries = 0;
    loop {
        // An entry moves on three times at the most: withdrawn, or taken and then a run.
        tries += 1;
        let (id, state) = match target(store, id)? {
            Target::Run { id, .. } => return Ok(Found::Run(id)),
            Target::Queued { id, state } => (id, state),
        };
        let file = store.read_entry(&id, state);
        let gone = matches!(&file, Err(e) if e.kind() == ErrorKind::NotFound);
        let started = !matches!(store.run_for_submission(&id), Ok(None));
        if (gone || started) && tries < 4 {
            continue;
        }
        let file = file.map_err(|e| e.to_string());
        let file = file.as_deref().map_err(String::as_str);
        return unstarted(project, &id, state, file).map(Found::Unstarted);
    }
}

/// The entry `id` with the bytes of its file, or why they cannot be read. It fails only when a
/// redaction rule of the project cannot be used: nothing is shown without them.
pub fn unstarted(
    project: &Project,
    id: &str,
    state: QueueState,
    file: Result<&[u8], &str>,
) -> Result<Unstarted, Fail> {
    let mut rules = redact_rules(&project.config)?;
    let mut out = Unstarted {
        id: id.to_owned(),
        state: match state {
            QueueState::Withdrawn => "withdrawn",
            QueueState::Taken => "taken by the operator client",
            _ => "queued",
        },
        title: None,
        error: None,
        submission: None,
    };
    let read = file.map(|bytes| submitted(project, bytes));
    let (title, written) = match read {
        Ok(Submitted::Block { submission, .. }) => (
            Ok(submission.title.clone()),
            serde_json::to_value(submission),
        ),
        Ok(Submitted::Start(request)) => {
            let known = project.defs.pipelines.get(&request.pipeline);
            let title = known.map(|l| l.pipeline.title.clone());
            let title = title.ok_or("the pipeline is not defined now");
            (title, serde_json::to_value(request))
        }
        // The reason can quote the file, so it is not told here; 2 Queue shows it to the human.
        Ok(Submitted::Invalid(_)) => {
            out.error = Some("damaged: its file is no submission that this ordo reads".to_owned());
            return Ok(out);
        }
        Err(why) => {
            out.error = Some(format!("damaged: its file cannot be read: {why}"));
            return Ok(out);
        }
    };
    match title {
        Ok(title) => out.title = Some(redacted(&title, &mut rules)),
        Err(why) => out.error = Some(why.to_owned()),
    }
    let mut written = written.unwrap_or(Value::Null);
    submission(&mut written, &mut rules);
    out.submission = Some(written);
    Ok(out)
}

/// The queued entries `ids` with their titles, for `ordo status`.
pub(crate) fn titles(project: &Project, store: &ProjectStore, ids: &[String]) -> Vec<QueuedTitle> {
    let one = |id: &String| {
        let file = store.read_queued(id);
        if matches!(&file, Err(e) if e.kind() == ErrorKind::NotFound) {
            return failed(id, "it was taken or withdrawn a moment ago".to_owned());
        }
        let file = file.map_err(|e| e.to_string());
        let file = file.as_deref().map_err(String::as_str);
        match unstarted(project, id, QueueState::Queued, file) {
            Ok(entry) => entry.titled(),
            Err(why) => failed(id, why.message),
        }
    };
    ids.iter().map(one).collect()
}

fn failed(id: &str, error: String) -> QueuedTitle {
    QueuedTitle {
        id: id.to_owned(),
        title: None,
        pipeline: None,
        error: Some(error),
    }
}

impl Unstarted {
    fn titled(self) -> QueuedTitle {
        let pipeline = self.submission.as_ref().map(|s| &s["pipeline"]);
        QueuedTitle {
            pipeline: pipeline.and_then(Value::as_str).map(str::to_owned),
            id: self.id,
            title: self.title,
            error: self.error,
        }
    }

    /// The JSON of `ordo show <id> --json`.
    pub fn json(&self) -> Value {
        json!({
            "schema": SCHEMA, "id": self.id, "state": self.state, "released": false,
            "title": self.title, "error": self.error, "note": NOTE,
            "as_submitted": self.submission,
        })
    }

    /// The same as text, safe for a terminal: one line for each field, and the script's own.
    pub fn text(&self) -> String {
        let mut out = format!("{}: {}\n", self.id, self.state);
        if let Some(why) = &self.error {
            line(&mut out, "error", why);
        }
        let Some(written) = self.submission.as_ref().and_then(Value::as_object) else {
            return out;
        };
        out.push_str(&format!("{NOTE}\n"));
        let mut all = written.clone();
        if let Some(title) = &self.title {
            all.insert("title".to_owned(), Value::from(title.as_str()));
        }
        let first = |name: &str| ORDER.iter().position(|o| *o == name).unwrap_or(ORDER.len());
        let mut names: Vec<&String> = all.keys().collect();
        names.sort_by_key(|name| first(name));
        for name in names {
            field(&mut out, name, &all[name]);
        }
        out
    }
}

fn line(out: &mut String, name: &str, value: &str) {
    out.push_str(&format!("{name}: {}\n", visible::field(value)));
}

fn field(out: &mut String, name: &str, value: &Value) {
    match value {
        Value::String(s) if name == "script" => {
            out.push_str("script:\n");
            for l in visible::text(s).lines() {
                out.push_str(&format!("  | {l}\n"));
            }
        }
        Value::String(s) if name == "submitted_by" => {
            line(out, name, &format!("{s} (a label, not verified)"));
        }
        Value::String(s) => line(out, name, s),
        Value::Array(list) => {
            for item in list {
                line(out, name, &plain(item));
            }
        }
        Value::Object(inputs) => {
            for (input, value) in inputs {
                line(out, name, &format!("{input} = {value}"));
            }
        }
        other => line(out, name, &other.to_string()),
    }
}

/// An item of a list: a text without quotes, anything else as JSON.
fn plain(item: &Value) -> String {
    item.as_str()
        .map_or_else(|| item.to_string(), str::to_owned)
}

/// Every text and number of a submission through the rules, and the names of its inputs, which are
/// the submitter's own words. `schema`, `kind` and the other names are ordo's.
fn submission(written: &mut Value, rules: &mut Rules) {
    let Some(fields) = written.as_object_mut() else {
        return;
    };
    for (_, value) in fields
        .iter_mut()
        .filter(|(name, _)| !["schema", "kind"].contains(&name.as_str()))
    {
        redact(value, rules);
    }
    let Some(Value::Object(inputs)) = fields.get_mut("inputs") else {
        return;
    };
    let mut named = Map::new();
    for (name, value) in std::mem::take(inputs) {
        let mut name = redacted(&name, rules);
        // Two names can be the same once they are redacted; neither input is dropped.
        while named.contains_key(&name) {
            name.push('+');
        }
        named.insert(name, value);
    }
    *inputs = named;
}

fn redact(value: &mut Value, rules: &mut Rules) {
    match value {
        Value::String(s) => *s = redacted(s, rules),
        Value::Number(n) => {
            let text = n.to_string();
            let safe = redacted(&text, rules);
            if safe != text {
                *value = Value::String(safe);
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| redact(v, rules)),
        Value::Object(map) => map.values_mut().for_each(|v| redact(v, rules)),
        Value::Null | Value::Bool(_) => {}
    }
}

/// A text through the rules: as a whole, for a rule over several lines, and then line by line, as
/// a step's output is, which also finds what control characters hide.
fn redacted(text: &str, rules: &mut Rules) -> String {
    let whole = rules.value(text);
    let lines = whole.as_bytes().split_inclusive(|b| *b == b'\n');
    let lines: Vec<u8> = lines.flat_map(|l| rules.line(l)).collect();
    String::from_utf8_lossy(&lines).into_owned()
}
