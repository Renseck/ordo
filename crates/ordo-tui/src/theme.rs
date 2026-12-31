//! What a client may choose about the drawing: colours or not, and which glyphs (spec 17.1,
//! 17.6).

use std::ffi::OsStr;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::token::{Mark, Token};

/// How everything is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    colour: bool,
    ascii: bool,
}

impl Theme {
    /// A theme with or without colours, in Unicode or in ASCII glyphs.
    pub fn new(colour: bool, ascii: bool) -> Theme {
        Theme { colour, ascii }
    }

    /// Whether `NO_COLOR`, as the environment has it, forbids colours: set and not empty.
    /// crossterm does not look at it (V41).
    pub fn no_color(value: Option<&OsStr>) -> bool {
        value.is_some_and(|v| !v.is_empty())
    }

    fn fg(self, colour: Color) -> Style {
        if self.colour {
            Style::new().fg(colour)
        } else {
            Style::new()
        }
    }

    /// Text that matters less.
    pub fn dim(self) -> Style {
        self.fg(Color::DarkGray)
    }

    /// Keys, titles and names.
    pub fn strong(self) -> Style {
        Style::new().add_modifier(Modifier::BOLD)
    }

    /// The selected row, the open tab, the title of the pane that has the focus.
    pub fn chosen(self) -> Style {
        Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    }

    /// Something is wrong or not as usual.
    pub fn alarm(self) -> Style {
        self.fg(Color::Red).add_modifier(Modifier::BOLD)
    }

    /// The digits of a hash that the human types (D198).
    pub fn to_type(self) -> Style {
        let style = self.token(Token::NeedsYou);
        style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    }

    /// The style of a token.
    pub fn token(self, token: Token) -> Style {
        self.fg(token.colour())
    }

    /// The glyph of a token.
    pub fn glyph(self, token: Token) -> &'static str {
        token.glyph(self.ascii)
    }

    /// A state: glyph and word.
    pub fn mark(self, mark: Mark) -> Span<'static> {
        let text = format!("{} {}", self.glyph(mark.token), mark.word);
        Span::styled(text, self.token(mark.token))
    }

    /// The names of keys; arrows in words when the glyphs are ASCII.
    pub fn keys(self, keys: &str) -> String {
        if !self.ascii {
            return keys.to_owned();
        }
        let words = [("↑↓", "Up/Down"), ("←→", "Left/Right")];
        let all = words
            .iter()
            .fold(keys.to_owned(), |k, (a, b)| k.replace(a, b));
        debug_assert!(all.is_ascii(), "{all}");
        all
    }

    /// The horizontal line.
    pub fn rule(self) -> &'static str {
        if self.ascii { "-" } else { "─" }
    }

    /// The vertical line.
    pub fn bar(self) -> &'static str {
        if self.ascii { "|" } else { "│" }
    }

    /// Where something was cut off.
    pub fn cut(self) -> &'static str {
        if self.ascii { "~" } else { "…" }
    }

    /// Between two parts of one field.
    pub fn dot(self) -> &'static str {
        if self.ascii { "-" } else { "·" }
    }

    /// Between a width and a height.
    pub fn times(self) -> &'static str {
        if self.ascii { "x" } else { "×" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_counts_when_it_is_set_and_not_empty() {
        assert!(!Theme::no_color(None));
        assert!(!Theme::no_color(Some(OsStr::new(""))));
        assert!(Theme::no_color(Some(OsStr::new("0"))));
    }
}
