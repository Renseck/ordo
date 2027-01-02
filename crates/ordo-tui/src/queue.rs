//! 2 Queue (spec 17.3): every entry of the queue, the submission as written, and the take.

use std::sync::Arc;

use ordo_exec::syntax::{Kind, Piece};
use ordo_exec::visible::{self, field};
use ordo_model::gate::GateSpec;
use ordo_model::pipeline::{InputValue, StartRequest};
use ordo_model::{Dialect, Submission};
use ordo_operator::QueueState;
use ordo_operator::ctx::Project;
use ordo_operator::facts::{QueueEntry, Submitted, submitted};
use ordo_operator::human::{Region, ScriptText};
use ordo_operator::queued::unstarted;
use ordo_operator::supervisor::{FlowKind, FlowView};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, Lines, Look, Tabbed};
use crate::list::{Cell, Column, Row};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct QueueTab {
    board: Board,
    entries: Vec<Arc<QueueEntry>>,
    error: Option<String>,
    /// The takes this console holds: entry and flow (D137).
    held: Vec<(String, u64)>,
    hide_withdrawn: bool,
    /// What the detail was written for.
    of: Option<(String, Mark)>,
    /// The project of the last facts, for the Agent view.
    project: Option<Arc<Project>>,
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
        project: &Arc<Project>,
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
        self.board.list.set(rows);
        self.describe(project);
        self.project = Some(Arc::clone(project));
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
        let id = self.board.list.selected()?;
        self.entries.iter().find(|e| e.id == id)
    }

    /// The selected entry as the agent sees it, or the Agent view of its run.
    fn agent_view(&self) -> Option<Act> {
        let e = self.selected()?;
        if let Ok(Some(run)) = &e.run {
            return Some(Act::Record(run.clone(), Some(true)));
        }
        let text = agent_sees(e, self.project.as_ref()?);
        Some(Act::Read(format!("{} as the agent sees it", e.id), text))
    }

    fn describe(&mut self, project: &Project) {
        let Some(entry) = self.selected().cloned() else {
            self.of = None;
            self.board.describe(None, "");
            return;
        };
        let of = (entry.id.clone(), self.mark(&entry));
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let (text, script) = describe(&entry, of.1.word, project);
        let scripts = Arc::new(script.into_iter().collect());
        self.board
            .describe_document(Some(&entry.id), &text, &scripts);
        self.of = Some(of);
    }
}

impl Tabbed for QueueTab {
    fn board(&mut self) -> &mut Board {
        &mut self.board
    }

    fn select(&mut self, id: &str) -> bool {
        self.hide_withdrawn &= !self
            .entries
            .iter()
            .any(|e| e.id == id && e.state == QueueState::Withdrawn);
        self.board.select(id)
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        match key {
            'w' => {
                self.hide_withdrawn = !self.hide_withdrawn;
                Some(None)
            }
            'A' => Some(self.agent_view()),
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

    /// The selected entry is taken, or the view that holds it is shown.
    fn enter(&self) -> Option<Act> {
        let e = self.selected()?;
        let held = self.held.iter().find(|(sub, _)| *sub == e.id);
        if let Some((_, flow)) = held {
            return Some(Act::Watch(*flow, true));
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
            (_, Ok(Some(run))) => Act::Run(run.clone()),
            _ => Act::Say(format!(
                "{id} was taken by an operator client that died before creating its run; \
                 it is never queued again: submit it again"
            )),
        })
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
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
        if let Some(why) = &self.error {
            title = format!("Queue: CANNOT BE READ: {why}");
        }
        let look = Look {
            title,
            columns: &COLUMNS,
            empty: match &self.error {
                Some(_) => "the entries cannot be listed",
                None => "nothing is queued",
            },
            entry: "Submission",
        };
        self.board.draw(f, area, look, theme);
    }
}

/// Its kind and title, as far as they can be read.
pub(crate) fn heading(e: &QueueEntry) -> (&'static str, String) {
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

/// What `ordo show` and `ordo show --json` print of an entry without a run, from the same code (D187).
fn agent_sees(e: &QueueEntry, project: &Project) -> String {
    let file = e.file.as_deref().map_err(String::as_str);
    match unstarted(project, &e.id, e.state, file) {
        Ok(entry) => {
            let json = serde_json::to_string_pretty(&entry.json()).unwrap_or_default();
            let json = visible::json(&json);
            format!("{}\n-- ordo show --json --\n{json}\n", entry.text())
        }
        Err(f) => format!("ordo show exits {}: {}\n", f.exit.code(), field(&f.message)),
    }
}

/// The submission, read as the take reads it, and where its script is in that text.
fn describe(e: &QueueEntry, state: &str, project: &Project) -> (String, Option<Region>) {
    let mut out = Lines::default();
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
            return (out.0, None);
        }
    };
    let mut region = None;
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
            let executor = project.config.executors.get(&submission.executor);
            let dialect = executor.map(|e| e.dialect);
            let (shown, script) = script(&out.0, &submission.script, dialect);
            out.0.push_str(&shown);
            region = script;
        }
        Submitted::Start(request) => start(&mut out, &request, project),
        Submitted::Invalid(why) => {
            out.add("REFUSED", &format!("a take ends it now: exit 10: {why}"));
            out.head("the file as written");
            out.0.push_str(&visible::bytes(bytes));
        }
    }
    (out.0, region)
}

/// The script of a block as it is shown behind `before`, and its lines as a region of that text:
/// numbered from 1, as a lint names them, and in the dialect of the block's executor (D207). A
/// block that names an executor the project does not have has no dialect: it gets numbers and no
/// colours, for nothing says what its script is written in.
fn script(before: &str, script: &str, dialect: Option<Dialect>) -> (String, Option<Region>) {
    if script.is_empty() {
        return (String::new(), None);
    }
    // A region is whole lines, so the last line gets its end.
    let mut text = script.to_owned();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let Some(dialect) = dialect else {
        let shown = visible::text(&text);
        let plain = |line: &str| {
            vec![Piece {
                kind: Kind::Plain,
                text: line.to_owned(),
            }]
        };
        let region = Region {
            at: before.len()..before.len() + shown.len(),
            numbered_from: 0,
            lines: shown.lines().map(plain).collect(),
        };
        return (shown, Some(region));
    };
    let script = ScriptText {
        dialect,
        text: &text,
        numbered_from: 0,
    };
    match script.region(before) {
        Some((shown, region)) => (shown, Some(region)),
        None => (script.shown(), None),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cells, draw, plain};
    use crate::text::Text;
    use ratatui::style::Color;

    /// The detail of a block with `text` as its script, drawn in 30 columns.
    fn detail(text: &str, dialect: Option<Dialect>) -> Text {
        let before = "title         a block\n-- script as submitted --\n";
        let (shown, region) = script(before, text, dialect);
        let mut pane = Text::default();
        pane.set_document(
            &format!("{before}{shown}"),
            &Arc::new(region.into_iter().collect()),
        );
        pane
    }

    fn colour_of(pane: &mut Text, word: &str) -> Color {
        let theme = Theme::new(true, false);
        let buffer = cells(30, 6, |f| pane.draw(f, f.area(), theme));
        let all: String = buffer.content.iter().map(|c| c.symbol()).collect();
        let at = all
            .find(word)
            .unwrap_or_else(|| panic!("no {word} in {all}"));
        buffer.content[all[..at].chars().count()].fg
    }

    #[test]
    fn the_script_as_submitted_has_numbers_from_one_and_the_colours_of_its_dialect_d207() {
        // The last line has no end: it is a line of the script all the same.
        let text = "echo \"$A\" # sh\nWrite-Host 'b'";
        let mut sh = detail(text, Some(Dialect::Sh));
        let seen = draw(30, 6, |f| sh.draw(f, f.area(), plain()));
        assert!(seen.contains("\"   title         a block"), "{seen}");
        assert!(seen.contains("\"1  echo \"$A\" # sh"), "{seen}");
        assert!(seen.contains("\"2  Write-Host 'b'"), "{seen}");
        assert_eq!(colour_of(&mut sh, "# sh"), Color::Green);
        assert_eq!(colour_of(&mut sh, "$A"), Color::Cyan);
        assert_eq!(colour_of(&mut sh, "'b'"), Color::Yellow);
        assert_eq!(colour_of(&mut sh, "a block"), Color::Reset);
        // The same text in another dialect: `#` behind a quote is a comment there too, and the
        // characters are the same ones.
        let mut pwsh = detail(text, Some(Dialect::Pwsh));
        assert_eq!(draw(30, 6, |f| pwsh.draw(f, f.area(), plain())), seen);
        assert_eq!(colour_of(&mut pwsh, "# sh"), Color::Green);
    }

    #[test]
    fn a_script_for_an_executor_that_the_project_does_not_have_has_numbers_and_no_colours() {
        let text = "echo \"$A\" # sh\nWrite-Host 'b'";
        let mut unknown = detail(text, None);
        let mut sh = detail(text, Some(Dialect::Sh));
        let seen = draw(30, 6, |f| unknown.draw(f, f.area(), plain()));
        assert_eq!(seen, draw(30, 6, |f| sh.draw(f, f.area(), plain())));
        for word in ["# sh", "$A", "'b'", "echo"] {
            assert_eq!(colour_of(&mut unknown, word), Color::Reset, "{word}");
        }
        // No script, no lines.
        assert_eq!(script("a\n", "", Some(Dialect::Sh)), (String::new(), None));
    }
}
