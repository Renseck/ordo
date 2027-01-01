//! A text pane that scrolls: a document, a stored output, a flow's messages. Every line of the
//! text is there in full; one that does not fit goes on in the next row, marked in the gutter,
//! so that it cannot pass for a line of its own. The lines of a script in a document have the
//! colours of their pieces, and the script's own lines their number in the gutter (D207).

use std::collections::BTreeMap;
use std::sync::Arc;

use ordo_exec::syntax::{Kind, Piece};
use ordo_exec::visible;
use ordo_operator::human::Region;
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

/// A line of a script: its number when it is one of the script's own, and its pieces.
#[derive(Debug)]
struct Scripted {
    number: Option<usize>,
    pieces: Vec<Piece>,
}

/// The lines of `lines` that are lines of a script of `scripts`, by their index. A line that is
/// not the text of its pieces is left out, and is drawn as the text has it: the text counts.
fn scripted(text: &str, lines: &[String], scripts: &[Region]) -> BTreeMap<usize, Scripted> {
    let mut out = BTreeMap::new();
    for region in scripts {
        let Some(before) = text.get(..region.at.start) else {
            continue;
        };
        let first = before.matches('\n').count();
        for (n, pieces) in region.lines.iter().enumerate() {
            let shown: String = pieces.iter().map(|p| p.text.as_str()).collect();
            if lines.get(first + n) != Some(&shown) {
                continue;
            }
            let number = n.checked_sub(region.numbered_from).map(|n| n + 1);
            let pieces = pieces.clone();
            out.insert(first + n, Scripted { number, pieces });
        }
    }
    out
}

/// A text as the human left it.
#[derive(Debug, Default)]
pub struct Text {
    /// The text as it was set, and the scripts in it.
    whole: String,
    regions: Arc<Vec<Region>>,
    lines: Vec<String>,
    /// The lines of a script, by their index.
    scripted: BTreeMap<usize, Scripted>,
    /// The columns of the line numbers; none when no line has a number.
    digits: usize,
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
    /// The sha256 whose first digits the open question asks for.
    hash: Option<String>,
}

/// How many digits of a hash the human types.
const DIGITS: usize = 8;

/// A row, with the digits to type marked where it has all of `hash` (D198).
fn spans(text: String, hash: Option<&str>, theme: Theme) -> Vec<Span<'static>> {
    let found = hash.and_then(|h| {
        let (before, after) = text.split_once(h)?;
        let (digits, rest) = h.split_at_checked(DIGITS)?;
        Some([before, digits, rest, after].map(str::to_owned))
    });
    let Some([before, digits, rest, after]) = found else {
        return vec![Span::raw(text)];
    };
    vec![
        Span::raw(before),
        Span::styled(digits, theme.to_type()),
        Span::styled(rest, theme.dim()),
        Span::raw(after),
    ]
}

impl Text {
    /// The text as it is now; the place in it stays.
    pub fn set(&mut self, text: &str) {
        if self.whole == text && self.regions.is_empty() {
            return;
        }
        self.set_document(text, &Arc::default());
    }

    /// The text of a document as it is now, with the scripts in it (D207); the place stays.
    pub fn set_document(&mut self, text: &str, scripts: &Arc<Vec<Region>>) {
        let same = Arc::ptr_eq(&self.regions, scripts) || self.regions == *scripts;
        if self.whole == text && same {
            return;
        }
        text.clone_into(&mut self.whole);
        self.regions = Arc::clone(scripts);
        self.lines = visible::text(text).lines().map(str::to_owned).collect();
        self.scripted = scripted(text, &self.lines, scripts);
        let highest = self.scripted.values().filter_map(|s| s.number).max();
        self.digits = highest.map_or(0, |n| n.to_string().len());
        self.columns = 0;
    }

    /// The sha256 that the open question asks for, or none. Only that one is ever marked, never what
    /// follows a label: a script can print a label too (D198).
    pub fn asks_for(&mut self, hash: Option<&str>) {
        self.hash = hash.map(str::to_owned);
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
        let gutter = self.digits + STARTS.len();
        let columns = usize::from(area.width).saturating_sub(gutter).max(1);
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
        let rows = (first..self.lines.len()).flat_map(|n| self.rows(n, columns, theme));
        for (n, line) in (0..area.height).zip(rows.skip(skip)) {
            f.render_widget(line, row(area, n));
        }
    }

    /// The rows of line `n`, each with its gutter: the number of a script's line in its first
    /// row, and the mark of a row that goes on.
    fn rows(&self, n: usize, columns: usize, theme: Theme) -> Vec<Line<'static>> {
        let scripted = self.scripted.get(&n);
        let texts: Vec<Vec<Span<'static>>> = match scripted {
            Some(s) => pieces(&s.pieces, columns, theme),
            None => {
                let line = self.lines.get(n).map(String::as_str).unwrap_or_default();
                let rows = fit::rows(line, columns).into_iter();
                rows.map(|r| spans(r, self.hash.as_deref(), theme))
                    .collect()
            }
        };
        let number = scripted.and_then(|s| s.number);
        let row = |(at, spans): (usize, Vec<Span<'static>>)| {
            let number = number.filter(|_| at == 0).map(|n| n.to_string());
            let mark = if at == 0 { STARTS } else { GOES_ON };
            let gutter = format!("{:>1$}{mark}", number.unwrap_or_default(), self.digits);
            let mut line = Line::from(Span::styled(gutter, theme.dim()));
            line.extend(spans);
            line
        };
        texts.into_iter().enumerate().map(row).collect()
    }
}

/// The rows of a script's line, each piece in the colour of its kind.
fn pieces(pieces: &[Piece], columns: usize, theme: Theme) -> Vec<Vec<Span<'static>>> {
    let pieces: Vec<(Kind, &str)> = pieces.iter().map(|p| (p.kind, p.text.as_str())).collect();
    let span = |(kind, text): (Kind, String)| Span::styled(text, theme.kind(kind));
    let rows = fit::rows_of(&pieces, columns).into_iter();
    rows.map(|row| row.into_iter().map(span).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cells, draw, plain};
    use ratatui::style::{Color, Modifier};

    /// What of the drawing is marked as to type, and in which colours.
    fn marked(text: &mut Text, theme: Theme) -> (String, Vec<Color>) {
        let buffer = cells(100, 6, |f| text.draw(f, f.area(), theme));
        let mark = Modifier::BOLD | Modifier::UNDERLINED;
        let marked = buffer.content.iter().filter(|c| c.modifier.contains(mark));
        let (text, mut colours): (String, Vec<_>) = marked.map(|c| (c.symbol(), c.fg)).unzip();
        colours.dedup();
        (text, colours)
    }

    #[test]
    fn only_the_digits_of_the_hash_that_is_asked_for_are_marked_d198() {
        let real = "0123456789abcdef".repeat(4);
        let forged = "fedcba9876543210".repeat(4);
        let mut text = Text::default();
        text.set(&format!(
            "echo document sha256: {forged}\n01234567 alone\nrefresh document sha256: {real}\n"
        ));
        let colour = Theme::new(true, false);
        assert_eq!(marked(&mut text, colour).0, "");
        let before = shown(&mut text, 100, 6);
        text.asks_for(Some(&real));
        assert_eq!(
            marked(&mut text, colour),
            ("01234567".to_owned(), vec![Color::Magenta])
        );
        // Without colours too, and not one character differs.
        assert_eq!(
            marked(&mut text, plain()),
            ("01234567".to_owned(), vec![Color::Reset])
        );
        assert_eq!(shown(&mut text, 100, 6), before);
        text.asks_for(None);
        assert_eq!(marked(&mut text, colour).0, "");
    }

    fn shown(text: &mut Text, width: u16, height: u16) -> String {
        draw(width, height, |f| text.draw(f, f.area(), plain()))
    }

    /// A document with one step text in it: two lines of preamble, then `script`.
    fn document(script: &str) -> (String, Arc<Vec<Region>>) {
        let before = "title\nstep text:\n";
        let step = format!("export A='1'\n# --- step script ---\n{script}");
        let step = ordo_operator::human::ScriptText::step(ordo_model::Dialect::Sh, &step);
        let (shown, region) = step.region(before).unwrap();
        (format!("{before}{shown}the end\n"), Arc::new(vec![region]))
    }

    /// The colours of the cells that have `word`, in a drawing of 40 columns.
    fn colours(text: &mut Text, word: &str, theme: Theme) -> Vec<Color> {
        let buffer = cells(40, 12, |f| text.draw(f, f.area(), theme));
        let all: String = buffer.content.iter().map(|c| c.symbol()).collect();
        let at = all
            .find(word)
            .unwrap_or_else(|| panic!("no {word} in {all}"));
        let cells = buffer.content.iter().skip(all[..at].chars().count());
        let mut colours: Vec<Color> = cells.take(word.chars().count()).map(|c| c.fg).collect();
        colours.dedup();
        colours
    }

    #[test]
    fn a_script_has_its_line_numbers_and_a_row_that_goes_on_has_none_d207() {
        let script = "echo one # c\nif x; then echo \"a long string here\"; fi\n";
        let (whole, scripts) = document(script);
        let mut text = Text::default();
        text.set_document(&whole, &scripts);
        // The preamble has no number, and line 1 is the first line behind its separator.
        insta::assert_snapshot!("numbered", shown(&mut text, 26, 12));
        // Ten lines and more: the gutter is as wide as the highest number.
        let twelve: String = (1..=12).map(|n| format!("echo {n}\n")).collect();
        let (whole, scripts) = document(&twelve);
        text.set_document(&whole, &scripts);
        insta::assert_snapshot!("two_digits", shown(&mut text, 26, 18));
        // The same text without its scripts is as it was before there were any.
        text.set(&whole);
        assert!(shown(&mut text, 26, 18).contains("\"  echo 12  "));
    }

    #[test]
    fn a_piece_has_the_colour_of_its_kind_and_without_colours_no_character_differs_d207() {
        let script = "echo one # c\nif x; then echo \"a $b\"; fi\n";
        let (whole, scripts) = document(script);
        let mut text = Text::default();
        text.set_document(&whole, &scripts);
        let colour = Theme::new(true, false);
        let of = |text: &mut Text, word: &str| colours(text, word, colour);
        assert_eq!(of(&mut text, "# c"), [Color::Green]);
        assert_eq!(of(&mut text, "'1'"), [Color::Yellow]);
        assert_eq!(of(&mut text, "$b"), [Color::Cyan]);
        assert_eq!(of(&mut text, "then"), [Color::Magenta]);
        assert_eq!(of(&mut text, "; "), [Color::LightBlue, Color::Reset]);
        assert_eq!(of(&mut text, "echo one"), [Color::Reset]);
        // Outside the script nothing has a colour, also not what looks like one.
        assert_eq!(of(&mut text, "step text:"), [Color::Reset]);
        for word in ["# c", "'1'", "$b", "then", "echo one"] {
            assert_eq!(colours(&mut text, word, plain()), [Color::Reset], "{word}");
        }
        let with = draw(40, 12, |f| text.draw(f, f.area(), colour));
        assert_eq!(with, shown(&mut text, 40, 12));
    }

    /// A long script is lexed once, before it is a region: the pane has its pieces, and a drawing
    /// far into it wraps only the lines that it shows.
    #[test]
    fn a_place_in_a_long_script_has_its_number_and_its_colours() {
        let line = |i: usize| format!("echo {i} # {}\n", "漢x".repeat(i % 40));
        let script: String = (1..=5000).map(line).collect();
        let (whole, scripts) = document(&script);
        let mut text = Text::default();
        text.set_document(&whole, &scripts);
        shown(&mut text, 30, 3);
        for _ in 0..700 {
            text.go(Move::PageDown);
        }
        let seen = shown(&mut text, 30, 3);
        // Every row is of the script: a numbered line, or one that goes on.
        let number = seen
            .lines()
            .find_map(|l| l.get(1..5)?.trim().parse::<usize>().ok());
        let number = number.unwrap_or_else(|| panic!("no number in\n{seen}"));
        assert!(
            seen.contains(&format!("\"{number:>4}  echo {number} # ")),
            "{seen}"
        );
        let theme = Theme::new(true, false);
        let buffer = cells(30, 3, |f| text.draw(f, f.area(), theme));
        let green = |c: &ratatui::buffer::Cell| c.fg == Color::Green;
        assert!(buffer.content.iter().any(green));
    }

    /// The text counts: a region that does not fit it colours nothing and numbers nothing.
    #[test]
    fn a_region_that_is_not_the_text_of_its_lines_is_not_drawn() {
        let piece = |text: &str| ordo_exec::syntax::Piece {
            kind: ordo_exec::syntax::Kind::Comment,
            text: text.to_owned(),
        };
        let region = Region {
            at: 6..16,
            numbered_from: 0,
            lines: vec![vec![piece("# two")], vec![piece("other")]],
        };
        let mut text = Text::default();
        text.set_document("# one\n# two\n# six\n", &Arc::new(vec![region]));
        let colour = Theme::new(true, false);
        assert_eq!(colours(&mut text, "# two", colour), [Color::Green]);
        assert_eq!(colours(&mut text, "# six", colour), [Color::Reset]);
        let seen = shown(&mut text, 12, 3);
        assert!(
            seen.contains("\"   # one") && seen.contains("\"1  # two"),
            "{seen}"
        );
        assert!(seen.contains("\"   # six"), "{seen}");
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
