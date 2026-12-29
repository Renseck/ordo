//! A refresh that was approved, while its runs go one after another and after that (spec 16.5): a line
//! per run, and below it what the selected one wrote or the messages of the refresh.

use ordo_exec::visible::field;
use ordo_model::refresh::RefreshDocument;
use ordo_operator::facts::RunSummary;
use ordo_operator::human::Phase;
use ordo_operator::refresh::named;
use ordo_operator::supervisor::FlowView;
use ordo_operator::view::Clock;
use ordo_operator::watched::{Watch, Watched};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::list::{Cell, Column, List, Move, Row};
use crate::pane::{pane, stacked};
use crate::read::Snapshot;
use crate::text::Text;
use crate::theme::Theme;
use crate::token::{Mark, Token};

const COLUMNS: [Column; 5] = [
    Column {
        title: "n",
        width: Some(4),
    },
    Column {
        title: "state",
        width: Some(16),
    },
    Column {
        title: "probe value",
        width: Some(18),
    },
    Column {
        title: "run",
        width: Some(27),
    },
    Column {
        title: "step or reason",
        width: None,
    },
];

/// The view as the human left it.
#[derive(Default)]
pub(crate) struct Refreshing {
    list: List,
    /// The human chose a run; until then it is the one whose turn it is.
    chose: bool,
    /// The messages of the refresh, and not the output of a run.
    messages: bool,
    text: Text,
    /// What `text` is of.
    of: Option<(String, Option<u32>)>,
}

impl Refreshing {
    pub(crate) fn update(
        &mut self,
        doc: &RefreshDocument,
        flow: &FlowView,
        said: &str,
        seen: &Snapshot,
        clock: &Clock,
    ) {
        let turn = flow.run.as_deref();
        let mut rows: Vec<Row> = Vec::new();
        for (n, r) in doc.runs.iter().enumerate() {
            let read = seen.runs.runs.iter().find(|s| s.run == r.run);
            let (mark, at) = state(&r.run, read.map(|s| &**s), flow, clock);
            let name = named(&r.probe, r.value.as_deref());
            let text = |t: &str| Cell::Text(t.to_owned());
            rows.push(Row {
                id: r.run.clone(),
                cells: vec![
                    text(&(n + 1).to_string()),
                    Cell::Mark(mark),
                    text(&name),
                    text(&r.run),
                    text(&at),
                ],
            });
        }
        for m in &doc.not_prepared {
            let name = named(&m.probe, m.value.as_deref());
            let mark = Mark {
                token: Token::NeedsYou,
                word: "not prepared",
            };
            let text = |t: &str| Cell::Text(t.to_owned());
            rows.push(Row {
                id: format!("- {name}"),
                cells: vec![
                    text("-"),
                    Cell::Mark(mark),
                    text(&name),
                    text("-"),
                    text(m.reason.as_str()),
                ],
            });
        }
        self.list.set(rows);
        if let Some(run) = turn.filter(|_| !self.chose) {
            self.list.select(run);
        }
        self.tell(said, seen.watched.as_deref(), flow);
    }

    fn tell(&mut self, said: &str, read: Option<&Watched>, flow: &FlowView) {
        let run = self.run();
        let read = read.filter(|w| Some(&w.watch.id) == run.as_ref() && !self.messages);
        let of = match self.messages {
            true => Some((String::new(), None)),
            false => run.map(|r| (r, read.and_then(|w| w.step))),
        };
        if self.of != of {
            self.text = Text::default();
            self.text.follow(true);
            self.of = of;
        }
        if self.messages {
            self.text.set(said);
            return;
        }
        let Some(w) = read else {
            let ended = flow.ended.is_some();
            self.text
                .set(if ended { "" } else { "no step of it started" });
            return;
        };
        let mut text = String::new();
        for e in &w.errors {
            text.push_str(&format!("CANNOT BE READ: {}\n", field(e)));
        }
        for n in &w.notes {
            text.push_str(&format!("-- {} --\n", field(n)));
        }
        if w.omitted > 0 {
            text.push_str(&format!("-- {} earlier lines omitted --\n", w.omitted));
        }
        text.push_str(&w.output);
        self.text.set(&text);
    }

    /// The selected run; none when what is selected was not prepared.
    pub(crate) fn run(&self) -> Option<String> {
        let id = self.list.selected()?;
        id.starts_with("r-").then(|| id.to_owned())
    }

    /// What is to be read from disk for it.
    pub(crate) fn watch(&self, tail: usize) -> Option<Watch> {
        Some(Watch {
            id: self.run()?,
            step: None,
            stream: ordo_operator::facts::Stream::Merged,
            raw: false,
            tail: Some(tail),
        })
    }

    /// The arrows choose a run, the rest moves in the text below.
    pub(crate) fn go(&mut self, to: Move) {
        if !matches!(to, Move::Up | Move::Down) {
            self.text.go(to);
            return;
        }
        self.chose = true;
        self.list.go(to);
    }

    pub(crate) fn messages(&mut self) {
        self.messages = !self.messages;
    }

    pub(crate) fn draw(
        &mut self,
        f: &mut Frame,
        area: Rect,
        title: &str,
        focused: bool,
        theme: Theme,
    ) {
        let (above, under) = stacked(area, self.list.len() + 2);
        let above = pane(f, above, title, focused, theme);
        self.list.draw(f, above, &COLUMNS, "no run", theme);
        let dot = theme.dot();
        let title = match (&self.of, self.messages) {
            (_, true) => "messages of the refresh".to_owned(),
            (Some((run, Some(step))), _) => format!("{run} {dot} step {step} {dot} output"),
            (Some((run, None)), _) => format!("{run} {dot} output"),
            (None, _) => "output".to_owned(),
        };
        let under = pane(f, under, &title, false, theme);
        self.text.draw(f, under, theme);
    }
}

/// The state of a run, and the step it is at or why it ended.
fn state(run: &str, read: Option<&RunSummary>, flow: &FlowView, clock: &Clock) -> (Mark, String) {
    let read = read.map(|r| (r, r.ended));
    if let Some((r, true)) = read {
        let why = r.why().map(|w| clock.text(&w)).unwrap_or_default();
        return (Mark::from(r.state), why);
    }
    if flow.run.as_deref() != Some(run) {
        let mark = Mark {
            token: Token::Queued,
            word: "waiting",
        };
        return (mark, String::new());
    }
    let blocked = read.and_then(|(r, _)| r.blocked.as_ref());
    let step = match &flow.phase {
        Phase::Step { id, .. } => format!("step {id}"),
        _ => String::new(),
    };
    let at = blocked.map(|b| clock.text(b)).unwrap_or(step);
    let mark = read.map_or(Mark::from(Token::Running), |(r, _)| Mark::from(r.state));
    (mark, at)
}
