//! A tab that is a list above what its selected entry is about, and what its keys ask for.

use ordo_exec::visible::field;
use ordo_operator::supervisor::{FlowKind, FlowView};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::list::{Column, List, Move};
use crate::pane::{pane, stacked};
use crate::text::Text;
use crate::theme::Theme;

/// What a key of a tab asks the console to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Take this entry.
    Take(String),
    /// Open this run's recovery offer, or try again to prepare it.
    Offer(String),
    /// Look for the interrupted runs again.
    Look,
    /// Ask whether to release this run's record.
    Release(String),
    /// Ask this flow's question about its blackout window.
    Window(u64),
    /// Give this flow the terminal.
    Terminal(u64),
    /// Show this flow; its question gets the keys, or its view does.
    Watch(u64, bool),
    /// Go to this run.
    Run(String),
    /// Show this run's record.
    Record(String),
    /// Say this.
    Say(String),
    /// Show this text under this title.
    Read(String, String),
}

/// A tab of this form.
pub(crate) trait Tabbed {
    fn board(&mut self) -> &mut Board;

    /// Enter on the selected entry.
    fn enter(&self) -> Option<Act>;

    /// A key of this tab; `None` for one that is not.
    fn key(&mut self, key: char) -> Option<Option<Act>>;

    /// Selects the entry that `id` names; whether it is there.
    fn select(&mut self, id: &str) -> bool {
        self.board().select(id)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme);
}

/// The two panes as the human left them.
#[derive(Default)]
pub(crate) struct Board {
    pub(crate) list: List,
    detail: Text,
    /// What the detail is of.
    of: Option<String>,
    said: String,
    /// The detail has the focus.
    reading: bool,
}

/// What a drawing of a board needs besides its entries.
pub(crate) struct Look<'a> {
    pub(crate) title: String,
    pub(crate) columns: &'a [Column],
    /// Why there are no entries.
    pub(crate) empty: &'a str,
    /// What an entry is called.
    pub(crate) entry: &'a str,
}

impl Board {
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

    pub(crate) fn select(&mut self, id: &str) -> bool {
        self.reading = false;
        self.list.select(id)
    }

    /// The detail as it is now; the place in it stays while it is of the same entry.
    pub(crate) fn describe(&mut self, of: Option<&str>, text: &str) {
        if self.of.as_deref() != of {
            self.of = of.map(str::to_owned);
            self.detail = Text::default();
            self.said.clear();
        }
        if self.said != text {
            self.detail.set(text);
            self.said = text.to_owned();
        }
    }

    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, look: Look, theme: Theme) {
        let mut title = look.title;
        let filter = self.list.filtered();
        if !filter.is_empty() {
            title.push_str(&format!(" {} filter: {}", theme.dot(), field(filter)));
        }
        let (above, under) = stacked(area, self.list.len() + 2);
        let above = pane(f, above, &title, !self.reading, theme);
        self.list.draw(f, above, look.columns, look.empty, theme);
        let title = self.of.as_ref().map(|id| format!("{} {id}", look.entry));
        let title = title.unwrap_or_else(|| look.entry.to_owned());
        let under = pane(f, under, &title, self.reading, theme);
        self.detail.draw(f, under, theme);
    }
}

/// Lines of a name and a value.
#[derive(Default)]
pub(crate) struct Lines(pub(crate) String);

impl Lines {
    pub(crate) fn add(&mut self, name: &str, value: &str) {
        self.0.push_str(&format!("{name:<14}{}\n", field(value)));
    }

    pub(crate) fn head(&mut self, text: &str) {
        self.0.push_str(&format!("-- {text} --\n"));
    }
}

/// How a flow ended, for the line that says so.
pub(crate) fn outcome(flow: &FlowView) -> Option<String> {
    let end = flow.ended.as_ref()?;
    let run = flow.run.as_deref().filter(|_| !names_its_run(&flow.kind));
    let run = run.map(|r| format!(" ({r})")).unwrap_or_default();
    let what = format!("{}{run}: exit {}", flow.kind, end.exit.code());
    let message = end.message.as_deref();
    Some(message.map_or_else(|| what.clone(), |m| format!("{what}: {m}")))
}

fn names_its_run(kind: &FlowKind) -> bool {
    matches!(kind, FlowKind::Release(_))
}
