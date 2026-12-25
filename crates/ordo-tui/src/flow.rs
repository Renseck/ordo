//! The view of one flow: the document its question is about, exactly as line mode prints it, or
//! the text the flow wrote so far (D136).

use ordo_operator::human::{Kind, Phase};
use ordo_operator::supervisor::{About, Asked, FlowKind, FlowView, Supervisor};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::area::Area;
use crate::list::Move;
use crate::pane::pane;
use crate::text::Text;
use crate::theme::Theme;

/// A flow as the human left its view.
pub(crate) struct FlowPane {
    pub(crate) flow: u64,
    /// Keys go to the prompt line while the flow asks something, else to the view.
    pub(crate) typing: bool,
    text: Text,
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
            document: false,
        }
    }

    pub(crate) fn go(&mut self, to: Move) {
        self.text.go(to);
    }

    pub(crate) fn draw(
        &mut self,
        f: &mut Frame,
        area: Rect,
        supervisor: &Supervisor,
        flow: &FlowView,
        theme: Theme,
    ) {
        let view = supervisor.view(self.flow);
        if view.is_some() != self.document {
            self.document = view.is_some();
            self.text = Text::default();
            self.text.follow(!self.document);
        }
        self.text
            .set(&view.unwrap_or_else(|| supervisor.text(self.flow)));
        let area = pane(f, area, &title(flow, theme), !self.typing, theme);
        self.text.draw(f, area, theme);
    }
}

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
