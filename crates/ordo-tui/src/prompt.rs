//! The prompt line (spec 17.2, 17.5): the active question in line mode's words, what it needs
//! the human to know, and what was typed.

use ordo_exec::visible::field;
use ordo_operator::prompt::Prompt;
use ordo_operator::supervisor::Asked;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;

use crate::fit;
use crate::pane::row;
use crate::theme::Theme;
use crate::token::Token;

/// The prompt line, laid out for a width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLine {
    /// Whether keys go to it.
    open: bool,
    hints: Vec<String>,
    rows: Vec<String>,
}

impl PromptLine {
    /// Of the active question, or of none. A question longer than the line goes on in the next
    /// one: a gate's words are never cut. What was typed shows its end. Without `typed` the
    /// question only waits: keys do not go to it.
    pub fn new(
        active: Option<&Asked>,
        typed: Option<&Prompt>,
        width: u16,
        theme: Theme,
    ) -> PromptLine {
        let width = usize::from(width).max(1);
        let Some(asked) = active else {
            return PromptLine {
                open: false,
                hints: Vec::new(),
                rows: Vec::new(),
            };
        };
        let run = asked.question.subject.run.as_deref().unwrap_or_default();
        // Line mode's prompt: on a line of its own, and open at the end.
        let prompt = asked.question.prompt.trim_start_matches(['\r', '\n']);
        let prompt = prompt.trim_end().trim_end_matches([':', '>']).trim_end();
        // Line mode asks about the one run it has; here a prompt names its run.
        let mut text = if run.is_empty() || prompt.contains(run) {
            field(prompt)
        } else {
            field(&format!("{run}: {prompt}"))
        };
        let Some(typed) = typed else {
            text.insert_str(0, "waits for you (1 Needs you): ");
            return PromptLine {
                open: false,
                hints: Vec::new(),
                rows: fit::rows(&text, width),
            };
        };
        text.push_str(" > ");
        let mut rows = fit::rows(&text, width);
        let used = rows.last().map_or(0, |r| fit::width(r));
        // Typed text and the cursor after it need some room.
        let room = if width - used.min(width) > MIN_TYPED {
            width - used
        } else {
            rows.push(String::new());
            width
        };
        if let Some(last) = rows.last_mut() {
            last.push_str(&end(&field(typed.text()), room - 1, theme));
        }
        let hints = asked.hints.iter().flat_map(|h| fit::rows(&field(h), width));
        PromptLine {
            open: true,
            hints: hints.collect(),
            rows,
        }
    }

    /// A line of the console's own: what a filter or a number is typed in.
    pub fn line(label: &str, text: &str, width: u16, theme: Theme) -> PromptLine {
        let label = format!("{label} > ");
        let room = usize::from(width).saturating_sub(fit::width(&label) + 1);
        PromptLine {
            open: true,
            hints: Vec::new(),
            rows: vec![format!("{label}{}", end(&field(text), room, theme))],
        }
    }

    /// How many rows it takes; at least one.
    pub fn height(&self) -> u16 {
        u16::try_from(self.hints.len() + self.rows.len().max(1)).unwrap_or(u16::MAX)
    }

    /// Draws it, the cursor where the human types.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: Theme) {
        if self.rows.is_empty() {
            f.render_widget(Line::styled("no question is open", theme.dim()), area);
            return;
        }
        let hints = self.hints.iter().map(|h| (h, theme.dim()));
        let rows = self.rows.iter().map(|r| (r, theme.token(Token::NeedsYou)));
        for (n, (text, style)) in (0..area.height).zip(hints.chain(rows)) {
            f.render_widget(Line::styled(text.as_str(), style), row(area, n));
        }
        if !self.open {
            return;
        }
        let last = self.rows.last().map_or(0, |r| fit::width(r));
        let last = u16::try_from(last).unwrap_or(u16::MAX);
        let y = area.y + self.height().min(area.height).saturating_sub(1);
        f.set_cursor_position(Position::new(area.x.saturating_add(last), y));
    }
}

/// What a paste types in one line, and whether a line break ended it.
pub(crate) fn ends_line(paste: &str) -> (&str, bool) {
    match paste.split_once(['\r', '\n']) {
        Some((line, _)) => (line, true),
        None => (paste, false),
    }
}

/// The room typed text gets at least on the last row of a question.
const MIN_TYPED: usize = 12;

/// The end of `text` in `columns`.
fn end(text: &str, columns: usize, theme: Theme) -> String {
    let over = fit::width(text).saturating_sub(columns);
    if over == 0 {
        return text.to_owned();
    }
    let mark = theme.cut();
    let mut skip = over + fit::width(mark);
    let kept = text.chars().skip_while(|c| {
        let gone = skip > 0;
        skip = skip.saturating_sub(fit::width(&c.to_string()));
        gone
    });
    mark.chars().chain(kept).collect()
}

#[cfg(test)]
mod tests {
    use ordo_operator::human::{Kind, Question, Subject};
    use ordo_operator::supervisor::About;

    use super::*;
    use crate::testing::{draw, plain};

    fn asked(kind: Kind, prompt: &str, hints: &[&str]) -> Asked {
        Asked {
            flow: 1,
            question: Question {
                id: 1,
                kind,
                subject: Subject::run("r-1"),
                prompt: prompt.into(),
            },
            about: About::Flow,
            hints: hints.iter().map(|h| (*h).to_owned()).collect(),
            active: true,
        }
    }

    fn typed(text: &str) -> Prompt {
        let mut p = Prompt::default();
        p.follow(Some(1));
        p.drawn(|| {});
        p.insert(text);
        p
    }

    fn shown(asked: Option<&Asked>, text: &str) -> String {
        let line = PromptLine::new(asked, Some(&typed(text)), 60, plain());
        draw(60, line.height(), |f| line.draw(f, f.area(), plain()))
    }

    #[test]
    fn a_question_names_its_run_and_is_never_cut() {
        let hash = asked(
            Kind::RunHash,
            "approve: type the first 8 hex digits of the document sha256, or n to decline: ",
            &[],
        );
        let cancel = asked(
            Kind::YesNo,
            "cancel the run r-1? [y/N] ",
            &["remote executor: its outcome will be unknown_on_target"],
        );
        let note = asked(Kind::Note, "\r\nnote: ", &[]);
        let long = "a note that is a good deal longer than the room there is for it, to its end";
        insta::assert_snapshot!(
            [
                shown(None, ""),
                shown(Some(&hash), "0123ab"),
                shown(Some(&cancel), "y"),
                shown(Some(&note), long),
                shown(Some(&note), "\u{202e}x"),
            ]
            .join("\n")
        );
    }
}
