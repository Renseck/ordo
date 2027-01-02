//! A tab that is a list above what its selected entry is about, and what its keys ask for.

use std::sync::Arc;

use clap::ArgMatches;
use ordo_exec::visible::field;
use ordo_operator::human::Region;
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
    /// Start this pipeline.
    Start(String),
    /// Refresh these probes.
    Refresh(Vec<String>),
    /// Open this run's recovery offer, or try again to prepare it.
    Offer(String),
    /// Ask whether to run the executor checks again.
    Checks,
    /// Ask whether to try again to delete the sensitive files that are left.
    Leftovers,
    /// List the runs past the retention, and ask whether to delete them.
    Prune,
    /// Look for the interrupted runs again.
    Look,
    /// Show or hide the runs of probes that were not released.
    Probes,
    /// Ask whether to release this run's record.
    Release(String),
    /// Ask for the note that dismisses this obligation.
    Dismiss(String),
    /// Ask this flow's question about its blackout window.
    Window(u64),
    /// Give this flow the terminal.
    Terminal(u64),
    /// Show this flow; its question gets the keys, or its view does.
    Watch(u64, bool),
    /// Go to this run.
    Run(String),
    /// Go to this entry of the queue.
    Entry(String),
    /// Ask whether to cancel this flow's run.
    Cancel(u64),
    /// Show this run's record; as the agent sees it, or all of it, or as the settings have it.
    Record(String, Option<bool>),
    /// Validate this file, or this text.
    Validate(Option<String>, String),
    /// Let the human type a text to validate.
    Type,
    /// Change the selected view default.
    Change,
    /// Ask whether to write the view defaults.
    Save,
    /// Go to the project with this root.
    Switch(std::path::PathBuf),
    /// Let the human type a line.
    Ask(LineFor),
    /// Say this.
    Say(String),
    /// Show this text under this title.
    Read(String, String),
}

/// What a line of the console's own is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineFor {
    /// The filter of the tab's list.
    Filter,
    /// The state of the runs that are listed.
    State,
    /// How many runs are listed.
    Limit,
    /// How many lines of an output are shown.
    Tail,
    /// The file to validate.
    Path,
    /// The value of the selected view default.
    Number,
    /// The directory of the project to go to.
    Project,
}

impl LineFor {
    pub(crate) fn label(self) -> &'static str {
        match self {
            LineFor::Filter => "filter",
            LineFor::State => "state (all, or a run state)",
            LineFor::Limit => "how many runs",
            LineFor::Tail => "how many lines (all, or a number)",
            LineFor::Path => "file to validate (from the project root)",
            LineFor::Number => "a number above 0",
            LineFor::Project => "directory of the project",
        }
    }
}

/// A tab of this form.
pub(crate) trait Tabbed {
    fn board(&mut self) -> &mut Board;

    /// The pane that has the focus, as `keys.rs` names it.
    fn pane(&self) -> &'static str {
        ""
    }

    /// Gives this pane the focus.
    fn show_pane(&mut self, _name: &'static str) {}

    fn go(&mut self, to: Move) {
        self.board().go(to);
    }

    fn next_pane(&mut self, _back: bool) {
        self.board().next_pane();
    }

    /// Cancels the selected run, when it is one that can be.
    fn cancel(&self) -> Option<Act> {
        None
    }

    /// What was typed in a line of the console's own, or why it cannot be.
    fn typed(&mut self, what: LineFor, text: &str) -> Result<(), String> {
        if what == LineFor::Filter {
            self.board().filter(text);
        }
        Ok(())
    }

    /// The options of a typed command and what they ask for, or why they cannot be.
    fn given(&mut self, _args: &ArgMatches) -> Result<Option<Act>, String> {
        Ok(None)
    }

    /// Esc: leaves what is open in the tab itself; whether something was.
    fn leave(&mut self) -> bool {
        false
    }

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
        self.describe_document(of, text, &Arc::default());
    }

    /// The detail as it is now, with the scripts in it (D207). The scripts follow from the text
    /// and from what the text was made of, so the same text has the same ones.
    pub(crate) fn describe_document(
        &mut self,
        of: Option<&str>,
        text: &str,
        scripts: &Arc<Vec<Region>>,
    ) {
        if self.of.as_deref() != of {
            self.of = of.map(str::to_owned);
            self.detail = Text::default();
            self.said.clear();
        }
        if self.said != text {
            self.detail.set_document(text, scripts);
            self.said = text.to_owned();
        }
    }

    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, look: Look, theme: Theme) {
        let (above, under) = stacked(area, self.list.len() + 2);
        let (entry, reading) = (look.entry, self.reading);
        self.draw_list(f, above, look, !reading, theme);
        self.draw_detail(f, under, entry, reading, theme);
    }

    /// Whether the detail has the focus.
    pub(crate) fn reads(&self) -> bool {
        self.reading
    }

    /// The list alone; `focused` is whether the keys go to it.
    pub(crate) fn draw_list(
        &mut self,
        f: &mut Frame,
        area: Rect,
        look: Look,
        focused: bool,
        theme: Theme,
    ) {
        let mut title = look.title;
        let filter = self.list.filtered();
        if !filter.is_empty() {
            title.push_str(&format!(" {} filter: {}", theme.dot(), field(filter)));
        }
        let area = pane(f, area, &title, focused, theme);
        self.list.draw(f, area, look.columns, look.empty, theme);
    }

    /// The detail alone.
    pub(crate) fn draw_detail(
        &mut self,
        f: &mut Frame,
        area: Rect,
        entry: &str,
        focused: bool,
        theme: Theme,
    ) {
        let title = self.of.as_ref().map(|id| format!("{entry} {id}"));
        let title = title.unwrap_or_else(|| entry.to_owned());
        let under = pane(f, area, title.trim(), focused, theme);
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
