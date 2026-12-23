//! 2 Queue (spec 17.3): every entry of the queue, the submission as written, and the take.

use std::sync::Arc;

use ordo_exec::visible::{self, field};
use ordo_model::Submission;
use ordo_model::gate::GateSpec;
use ordo_model::pipeline::{InputValue, StartRequest};
use ordo_operator::QueueState;
use ordo_operator::ctx::Project;
use ordo_operator::facts::{QueueEntry, Submitted, submitted};
use ordo_operator::supervisor::{FlowKind, FlowView};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::list::{Cell, Column, List, Move, Row};
use crate::pane::{pane, stacked};
use crate::text::Text;
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// What a key of a tab asks the console to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Take this entry.
    Take(String),
    /// Show this flow.
    Watch(u64),
    /// Say this.
    Say(String),
    /// Show this text under this title.
    Read(String, String),
}

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct QueueTab {
    list: List,
    entries: Vec<Arc<QueueEntry>>,
    error: Option<String>,
    /// The takes this console holds: entry and flow (D137).
    held: Vec<(String, u64)>,
    hide_withdrawn: bool,
    detail: Text,
    /// What the detail is of.
    of: Option<(String, Mark)>,
    /// The detail has the focus.
    reading: bool,
}

const COLUMNS: [Column; 4] = [
    Column {
        title: "state",
        width: Some(26),
    },
    Column {
        title: "entry",
        width: Some(28),
    },
    Column {
        title: "kind",
        width: Some(7),
    },
    Column {
        title: "title or pipeline",
        width: None,
    },
];

impl QueueTab {
    pub(crate) fn update(
        &mut self,
        entries: &[Arc<QueueEntry>],
        error: Option<&str>,
        flows: &[FlowView],
        project: &Project,
    ) {
        self.entries = entries.to_vec();
        self.error = error.map(field);
        let take = |f: &FlowView| match &f.kind {
            FlowKind::Take(sub) if f.ended.is_none() => Some((sub.clone(), f.id)),
            _ => None,
        };
        self.held = flows.iter().filter_map(take).collect();
        let shown =
            |e: &&Arc<QueueEntry>| !(self.hide_withdrawn && e.state == QueueState::Withdrawn);
        let rows = self.entries.iter().filter(shown).map(|e| {
            let (kind, title) = heading(e);
            Row {
                id: e.id.clone(),
                cells: vec![
                    Cell::Mark(self.mark(e)),
                    Cell::Text(e.id.clone()),
                    Cell::Text(kind.to_owned()),
                    Cell::Text(title),
                ],
            }
        });
        let rows = rows.collect();
        self.list.set(rows);
        self.describe(project);
    }

    fn mark(&self, e: &QueueEntry) -> Mark {
        let held = self.held.iter().any(|(sub, _)| *sub == e.id);
        let (token, word) = match e.state {
            QueueState::Queued => (Token::Queued, "queued"),
            QueueState::Withdrawn => (Token::Rejected, "withdrawn"),
            _ if held => (Token::NeedsYou, "taken, in this console"),
            _ if e.run.is_err() => (Token::NeedsYou, "taken, runs unreadable"),
            _ if e.run != Ok(None) => (Token::NeedsYou, "taken, its run exists"),
            _ => (Token::NeedsYou, "taken, no run"),
        };
        Mark { token, word }
    }

    fn selected(&self) -> Option<&Arc<QueueEntry>> {
        let id = self.list.selected()?;
        self.entries.iter().find(|e| e.id == id)
    }

    fn describe(&mut self, project: &Project) {
        let Some(entry) = self.selected().cloned() else {
            self.of = None;
            self.detail = Text::default();
            return;
        };
        let of = (entry.id.clone(), self.mark(&entry));
        if self.of.as_ref() == Some(&of) {
            return;
        }
        self.detail = Text::default();
        self.detail.set(&describe(&entry, of.1.word, project));
        self.of = Some(of);
    }

    pub(crate) fn go(&mut self, to: Move) {
        if self.reading {
            self.detail.go(to);
        } else {
            self.list.go(to);
        }
    }

    pub(crate) fn next_pane(&mut self) {
        self.reading = !self.reading;
    }

    pub(crate) fn filter(&mut self, text: &str) {
        self.list.filter(text);
    }

    /// Selects entry `id`; whether it is there.
    pub(crate) fn select(&mut self, id: &str) -> bool {
        self.reading = false;
        self.hide_withdrawn &= !self
            .entries
            .iter()
            .any(|e| e.id == id && e.state == QueueState::Withdrawn);
        self.list.select(id)
    }

    /// A key of this tab; `None` for one that is not.
    pub(crate) fn key(&mut self, key: char) -> Option<Option<Act>> {
        match key {
            'w' => {
                self.hide_withdrawn = !self.hide_withdrawn;
                Some(None)
            }
            'J' => Some(self.selected().map(|e| {
                let (size, text) = match &e.file {
                    Ok(bytes) => (bytes.len(), visible::bytes(bytes)),
                    Err(why) => (0, format!("cannot be read: {}", field(why))),
                };
                Act::Read(format!("{} as written, {size} bytes", e.id), text)
            })),
            _ => None,
        }
    }

    /// Enter: the selected entry is taken, or the view that holds it is shown.
    pub(crate) fn enter(&self) -> Option<Act> {
        let e = self.selected()?;
        let held = self.held.iter().find(|(sub, _)| *sub == e.id);
        if let Some((_, flow)) = held {
            return Some(Act::Watch(*flow));
        }
        let id = &e.id;
        Some(match (e.state, &e.run) {
            (QueueState::Queued, _) => Act::Take(id.clone()),
            (QueueState::Withdrawn, _) => Act::Say(format!(
                "{id} was withdrawn by the agent; it cannot be taken"
            )),
            (_, Err(why)) => Act::Say(format!(
                "{id} was taken; the runs cannot be read: {}",
                field(why)
            )),
            (_, Ok(Some(run))) => Act::Say(format!("{id} was taken; its run is {run}")),
            _ => Act::Say(format!(
                "{id} was taken by an operator client that died before creating its run; \
                 it is never queued again: submit it again"
            )),
        })
    }

    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let count = |state| self.entries.iter().filter(|e| e.state == state).count();
        let dot = theme.dot();
        let mut title = format!(
            "Queue: queued {} {dot} taken {} {dot} withdrawn {} ({})",
            count(QueueState::Queued),
            count(QueueState::Taken),
            count(QueueState::Withdrawn),
            if self.hide_withdrawn {
                "hidden"
            } else {
                "shown"
            },
        );
        if !self.list.filtered().is_empty() {
            title.push_str(&format!(" {dot} filter: {}", field(self.list.filtered())));
        }
        if let Some(why) = &self.error {
            title = format!("Queue: CANNOT BE READ: {why}");
        }
        let (above, under) = stacked(area, self.list.len() + 2);
        let above = pane(f, above, &title, !self.reading, theme);
        let empty = match &self.error {
            Some(_) => "the entries cannot be listed",
            None => "nothing is queued",
        };
        self.list.draw(f, above, &COLUMNS, empty, theme);
        let title = match &self.of {
            Some((id, _)) => format!("Submission {id}"),
            None => "Submission".to_owned(),
        };
        let under = pane(f, under, &title, self.reading, theme);
        self.detail.draw(f, under, theme);
    }
}

/// Its kind and title, as far as they can be read.
fn heading(e: &QueueEntry) -> (&'static str, String) {
    let bytes = match &e.file {
        Ok(bytes) => bytes,
        Err(why) => return ("?", format!("cannot be read: {why}")),
    };
    let text = std::str::from_utf8(bytes).unwrap_or_default();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return ("?", "not a submission; J shows its file".to_owned());
    };
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    if v["kind"] == "start" {
        ("start", text("pipeline"))
    } else {
        ("block", text("title"))
    }
}

struct Lines(String);

impl Lines {
    fn add(&mut self, name: &str, value: &str) {
        self.0.push_str(&format!("{name:<14}{}\n", field(value)));
    }

    fn head(&mut self, text: &str) {
        self.0.push_str(&format!("-- {text} --\n"));
    }
}

/// The submission, read as the take reads it.
fn describe(e: &QueueEntry, state: &str, project: &Project) -> String {
    let mut out = Lines(String::new());
    out.add("state", state);
    match &e.run {
        Ok(Some(run)) => out.add("run", run),
        Ok(None) => {}
        Err(why) => out.add("run", &format!("the runs cannot be read: {why}")),
    }
    let bytes = match &e.file {
        Ok(bytes) => bytes,
        Err(why) => {
            out.add("file", &format!("cannot be read: {why}"));
            return out.0;
        }
    };
    match submitted(project, bytes) {
        Submitted::Block {
            submission,
            lints,
            refusal,
        } => {
            block(&mut out, &submission);
            for l in &lints {
                let line = l.line.map(|n| format!(" (script line {n})"));
                let text = format!("{}{}", l.message, line.unwrap_or_default());
                out.add(&format!("LINT {}", l.severity.to_uppercase()), &text);
            }
            if let Some(f) = refusal {
                let why = format!("exit {}: {}", f.exit.code(), f.message);
                out.add("REFUSED", &format!("a take ends it now: {why}"));
            }
            out.head("script as submitted; the approval view shows the step text that runs");
            out.0.push_str(&visible::text(&submission.script));
        }
        Submitted::Start(request) => start(&mut out, &request, project),
        Submitted::Invalid(why) => {
            out.add("REFUSED", &format!("a take ends it now: exit 10: {why}"));
            out.head("the file as written");
            out.0.push_str(&visible::bytes(bytes));
        }
    }
    out.0
}

fn block(out: &mut Lines, b: &Submission) {
    out.add("title", &b.title);
    from(out, b.context.as_deref(), b.submitted_by.as_deref());
    let tty = if b.tty { ", tty" } else { "" };
    out.add("executor", &format!("{}{tty}", b.executor));
    let locks = match b.locks.is_empty() {
        true => "none of its own".to_owned(),
        false => b.locks.join(", "),
    };
    out.add("locks", &locks);
    let timeout = b.timeout.as_deref().unwrap_or("none");
    out.add("timeout", &format!("{timeout}   rc expected {}", b.rc));
    b.gates.iter().for_each(|g| gate(out, "gate", g));
    for p in &b.parsers {
        out.add("parser", p.parser.as_str());
        p.gates.iter().for_each(|g| gate(out, "parser gate", g));
    }
    if let Some(why) = &b.no_gates {
        out.add("no gates", why);
    }
    for o in &b.outcomes {
        out.add("outcome", &format!("when {} -> {}", o.when, o.action));
    }
}

fn from(out: &mut Lines, context: Option<&str>, by: Option<&str>) {
    if let Some(context) = context {
        out.add("context", context);
    }
    if let Some(by) = by {
        out.add("submitted by", &format!("{by}   (a label, not verified)"));
    }
}

fn gate(out: &mut Lines, name: &str, g: &GateSpec) {
    let waivable = if g.is_waivable() { "  (waivable)" } else { "" };
    let spec = serde_json::to_string(g).unwrap_or_default();
    out.add(name, &format!("{spec}{waivable}"));
}

fn start(out: &mut Lines, r: &StartRequest, project: &Project) {
    out.add("pipeline", &r.pipeline);
    from(out, r.context.as_deref(), r.submitted_by.as_deref());
    let known = project.defs.pipelines.get(&r.pipeline).map(|l| &l.pipeline);
    let Some(known) = known else {
        out.add("REFUSED", "a take ends it now: the pipeline is not defined");
        return;
    };
    out.add("title", &known.title);
    out.head("inputs");
    for (name, value) in &r.inputs {
        let value = match value {
            InputValue::Bool(b) => b.to_string(),
            InputValue::Int(n) => n.to_string(),
            InputValue::Text(t) => t.clone(),
            InputValue::List(l) if l.is_empty() => "none (the empty set)".to_owned(),
            InputValue::List(l) => l.join(" "),
        };
        out.add(name, &format!("{value}   (fixed by the request)"));
    }
    let open = known
        .inputs
        .iter()
        .filter(|(n, _)| !r.inputs.contains_key(*n));
    for (name, spec) in open {
        let kind = format!("{:?}", spec.input_type).to_lowercase();
        out.add(name, &format!("asked in the input form ({kind})"));
    }
    if r.inputs.is_empty() && known.inputs.is_empty() {
        out.0.push_str("none\n");
    }
}
