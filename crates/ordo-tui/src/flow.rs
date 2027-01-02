//! The view of one flow: the document its question is about, exactly as line mode prints it, or
//! the text the flow wrote so far (D136).

use ordo_operator::human::{Kind, Phase};
use ordo_operator::supervisor::{About, Asked, FlowKind, FlowView, Supervisor};
use ordo_operator::view::Clock;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::area::Area;
use crate::frame::Tab;
use crate::list::Move;
use crate::pane::pane;
use crate::read::Snapshot;
use crate::refreshing::Refreshing;
use crate::text::Text;
use crate::theme::Theme;

/// A flow as the human left its view.
pub(crate) struct FlowPane {
    pub(crate) flow: u64,
    /// Keys go to the prompt line while the flow asks something, else to the view.
    pub(crate) typing: bool,
    text: Text,
    /// Once a refresh is approved: its runs.
    runs: Option<Refreshing>,
    /// A run of the document in full, over it, by its title.
    full: Option<(String, Text)>,
    /// Whether the text is a document: it opens at its first line, the messages at their last.
    document: bool,
}

impl FlowPane {
    pub(crate) fn new(flow: u64, typing: bool) -> FlowPane {
        let mut text = Text::default();
        text.follow(true);
        FlowPane {
            flow,
            typing,
            text,
            runs: None,
            full: None,
            document: false,
        }
    }

    /// Takes in how far a refresh is.
    pub(crate) fn update(
        &mut self,
        supervisor: &Supervisor,
        flow: &FlowView,
        seen: &Snapshot,
        clock: &Clock,
    ) {
        let Some(doc) = supervisor.refreshed(self.flow) else {
            return;
        };
        let said = supervisor.text(self.flow);
        let runs = self.runs.get_or_insert_default();
        runs.update(&doc, flow, &said, seen, clock);
    }

    /// The runs of the refresh, when they are what it shows.
    pub(crate) fn runs(&self) -> Option<&Refreshing> {
        self.runs.as_ref().filter(|_| !self.document)
    }

    /// Shows the messages of the refresh, or the output of its runs again; whether it is one.
    pub(crate) fn messages(&mut self) -> bool {
        let runs = self.runs.as_mut().filter(|_| !self.document);
        runs.map(Refreshing::messages).is_some()
    }

    pub(crate) fn go(&mut self, to: Move) {
        match (&mut self.full, &mut self.runs) {
            (Some((_, text)), _) => text.go(to),
            (None, Some(runs)) if !self.document => runs.go(to),
            _ => self.text.go(to),
        }
    }

    pub(crate) fn draw(
        &mut self,
        f: &mut Frame,
        area: Rect,
        supervisor: &Supervisor,
        flow: &FlowView,
        hash: Option<&str>,
        theme: Theme,
    ) {
        if let Some((title, text)) = supervisor.in_full(self.flow) {
            self.draw_full(f, area, title, &text, theme);
            return;
        }
        self.full = None;
        let view = supervisor.document(self.flow);
        if view.is_some() != self.document {
            self.document = view.is_some();
            self.text = Text::default();
            self.text.follow(!self.document);
        }
        let head = title(flow, theme);
        if let Some(runs) = self.runs.as_mut().filter(|_| view.is_none()) {
            runs.draw(f, area, &head, !self.typing, theme);
            return;
        }
        self.text.asks_for(hash);
        match &view {
            Some(document) => self.text.set_document(&document.text, &document.scripts),
            None => self.text.set(&supervisor.text(self.flow)),
        }
        let area = pane(f, area, &head, !self.typing, theme);
        self.text.draw(f, area, theme);
    }

    fn draw_full(&mut self, f: &mut Frame, area: Rect, title: String, text: &str, theme: Theme) {
        let same = self.full.take().filter(|(t, _)| *t == title);
        let (title, mut shown) = same.unwrap_or_else(|| (title, Text::default()));
        shown.set(text);
        let head = format!("{title} {} Esc: back to the document", theme.dot());
        let area = pane(f, area, &head, !self.typing, theme);
        shown.draw(f, area, theme);
        self.full = Some((title, shown));
    }
}

/// The panes of a refresh, as `keys.rs` names them.
const COMMAND: &str = "command of a refresh";
const DOCUMENT: &str = "refresh document";
pub(crate) const RUNNING: &str = "running refresh";

fn title(flow: &FlowView, theme: Theme) -> String {
    let dot = theme.dot();
    let run = flow.run.as_deref();
    let run = run.map(|r| format!(" {dot} {r}")).unwrap_or_default();
    let at = match (&flow.ended, &flow.phase) {
        (Some(end), _) => format!("ended, exit {}", end.exit.code()),
        (None, Phase::Taken) => "being prepared".to_owned(),
        (None, Phase::Form) => "input form".to_owned(),
        (None, Phase::Choices) => "choices command".to_owned(),
        (None, Phase::Approval) => "approval".to_owned(),
        (None, Phase::Run) => "runs".to_owned(),
        (None, Phase::Step { id, .. }) => format!("step {id} runs"),
        (None, Phase::Terminal { id }) => {
            format!("step {id} waits for the terminal; f in 1 or 3 gives it")
        }
        (None, Phase::Blackout) => "waits for the end of a blackout window".to_owned(),
        (None, Phase::Repair) => "the run is repaired".to_owned(),
    };
    format!("{}{run} {dot} {at}", flow.kind)
}

/// The pane whose keys answer `asked`.
pub(crate) fn answers(asked: &Asked, flow: Option<&FlowView>) -> (Area, &'static str) {
    let form = |f: &FlowView| matches!(f.phase, Phase::Form | Phase::Choices);
    if asked.about != About::Flow {
        return (Area::PromptLine, "yes or no");
    }
    let refresh = flow.is_some_and(|f| f.kind == FlowKind::Refresh);
    if refresh && flow.is_some_and(form) {
        return (Area::Tab(Tab::Status), COMMAND);
    }
    if refresh && asked.question.kind == Kind::RunHash {
        return (Area::Tab(Tab::Status), DOCUMENT);
    }
    if flow.is_some_and(form) {
        return (Area::InputForm, "");
    }
    match asked.question.kind {
        Kind::RunHash if flow.is_some_and(|f| matches!(f.kind, FlowKind::Offer(_))) => {
            (Area::Approval, "recovery offer")
        }
        Kind::RunHash => (Area::Approval, ""),
        Kind::StepHash => (Area::PromptLine, "approve step"),
        Kind::YesNo | Kind::Cancel => (Area::PromptLine, "yes or no"),
        Kind::Finally => (Area::PromptLine, "finally offer"),
        Kind::Note => (Area::PromptLine, "note"),
        Kind::Blackout => (Area::PromptLine, "blackout wait"),
        Kind::Input | Kind::Pick => (Area::InputForm, ""),
    }
}
