//! A text pane that scrolls: a document, a stored output, a flow's messages. Every line of the
//! text is there in full; one that does not fit goes on in the next row, marked in the gutter,
//! so that it cannot pass for a line of its own.

use ordo_exec::visible;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::fit;
use crate::list::Move;
use crate::pane::row;
use crate::theme::Theme;

/// The gutter of a row that continues the line above it.
const GOES_ON: &str = "+ ";
const STARTS: &str = "  ";

/// A text as the human left it.
#[derive(Debug, Default)]
pub struct Text {
    /// The text as it was set.
    whole: String,
    lines: Vec<String>,
    /// How many rows each line takes in `columns` columns. Counted once for a text and a width:
    /// a drawing wraps only the lines on the screen, however long the text is.
    counts: Vec<usize>,
    columns: usize,
    top: usize,
    /// Stays at the end while the text grows.
    follow: bool,
    /// The rows and the page of the last drawing.
    rows: usize,
    page: usize,
}

impl Text {
    /// The text as it is now; the place in it stays.
    pub fn set(&mut self, text: &str) {
        if self.whole == text {
            return;
        }
        text.clone_into(&mut self.whole);
        self.lines = visible::text(text).lines().map(str::to_owned).collect();
        self.columns = 0;
    }

    /// Whether the end stays in view while the text grows.
    pub fn follow(&mut self, on: bool) {
        self.follow = on;
    }

    /// Whether it does.
    pub fn follows(&self) -> bool {
        self.follow
    }

    /// Scrolls. Away from the end it no longer follows.
    pub fn go(&mut self, to: Move) {
        let last = self.rows.saturating_sub(self.page);
        self.top = to.from(self.top.min(last), last + 1, self.page);
        self.follow &= self.top == last;
    }

    /// Whether its end was on the screen when it was last drawn.
    pub fn at_end(&self) -> bool {
        self.top + self.page >= self.rows
    }

    /// Draws the rows from its place on.
    pub fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let columns = usize::from(area.width).saturating_sub(STARTS.len()).max(1);
        if self.columns != columns {
            self.columns = columns;
            let count = |line: &String| fit::count(line, columns);
            self.counts = self.lines.iter().map(count).collect();
            self.rows = self.counts.iter().sum();
        }
        self.page = usize::from(area.height);
        let last = self.rows.saturating_sub(self.page);
        self.top = if self.follow {
            last
        } else {
            self.top.min(last)
        };
        // The line that the first row belongs to, and that row's place in it.
        let (mut first, mut skip) = (0, self.top);
        while self.counts.get(first).is_some_and(|n| *n <= skip) {
            skip -= self.counts[first];
            first += 1;
        }
        let rows = self.lines.iter().skip(first).flat_map(|line| {
            let rows = fit::rows(line, columns).into_iter().enumerate();
            rows.map(|(n, r)| (if n == 0 { STARTS } else { GOES_ON }, r))
        });
        for (n, (gutter, text)) in (0..area.height).zip(rows.skip(skip)) {
            let gutter = Span::styled(gutter, theme.dim());
            f.render_widget(Line::from(vec![gutter, Span::raw(text)]), row(area, n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{draw, plain};

    fn shown(text: &mut Text, width: u16, height: u16) -> String {
        draw(width, height, |f| text.draw(f, f.area(), plain()))
    }

    #[test]
    fn a_long_line_goes_on_marked_and_a_control_is_shown_d110() {
        let mut text = Text::default();
        text.set(
            "rm -rf build                    + /\n\u{1b}[1A\ttab\r\n漢字漢字漢字漢字漢字漢字\n",
        );
        insta::assert_snapshot!(shown(&mut text, 24, 8));
    }

    #[test]
    fn a_place_in_a_long_text_is_the_same_as_when_all_of_it_was_wrapped() {
        let line = |i: usize| format!("{i} {}\n", "漢x".repeat(i % 40));
        let whole: String = (0..5000).map(line).collect();
        let all = whole.lines().flat_map(|l| fit::rows(l, 18));
        let all: Vec<String> = all.collect();
        let mut text = Text::default();
        text.set(&whole);
        shown(&mut text, 20, 3);
        assert_eq!(text.rows, all.len());
        for _ in 0..700 {
            text.go(Move::PageDown);
        }
        let seen = shown(&mut text, 20, 3);
        let row = |n: usize| all[text.top + n].trim_end();
        assert!((0..3).all(|n| seen.contains(row(n))), "{seen}");
    }

    #[test]
    fn it_follows_the_end_until_the_human_leaves_it() {
        let lines = |n: usize| (0..n).map(|i| format!("line {i}\n")).collect::<String>();
        let mut text = Text::default();
        text.set(&lines(10));
        text.follow(true);
        assert!(shown(&mut text, 20, 3).contains("line 9"));
        text.set(&lines(12));
        assert!(shown(&mut text, 20, 3).contains("line 11"));
        text.go(Move::Up);
        assert!(!text.follows());
        text.set(&lines(20));
        assert!(shown(&mut text, 20, 3).contains("line 8 "));
        assert!(!text.at_end());
        text.go(Move::End);
        assert!(shown(&mut text, 20, 3).contains("line 19"));
        assert!(text.at_end());
        // A shorter text, and a text that fits.
        text.set(&lines(2));
        assert!(shown(&mut text, 20, 3).contains("line 0"));
    }
}
