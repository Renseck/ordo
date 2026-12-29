//! Version 2 of the reader (spec section 9.3): the stream of a pseudo-terminal, read as the rows of
//! a terminal of a fixed size that starts empty. ConPTY can draw an empty line as a cursor position,
//! and jumped-over cells as a movement; a reader that drops movements glues lines together.
//!
//! Rows are written from top to bottom. While no lower row has text a row may be drawn again, as a
//! progress line is. After that a change of what a row shows is unresolved, and so is every
//! sequence that is not known to move or to change nothing.

use std::collections::VecDeque;

use crate::pty::{COLUMNS, ROWS};
use crate::tokens::{Op, Part, Tokens};

/// The size of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) columns: usize,
    pub(crate) rows: usize,
}

/// The size of every pseudo-terminal of ordo.
pub(crate) const SIZE: Size = Size {
    columns: COLUMNS as usize,
    rows: ROWS as usize,
};

/// What a stream did that the reader does not follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// The first one, in words without any output.
    pub what: &'static str,
    /// The line it was in, from 1.
    pub line: u64,
    /// How many there were.
    pub count: u64,
}

impl std::fmt::Display for Unresolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.what)?;
        match self.count {
            1 => Ok(()),
            n => write!(f, " (the first of {n})"),
        }
    }
}

const CHANGED: &str = "text above other text was changed";
const CLEARED: &str = "text above other text was cleared";
const COLUMN: &str = "a column in a row with characters of unknown width";
const WIDTH: &str = "a row with characters of unknown width that may reach the last column";

/// One cell that was drawn or cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    /// The character; `None` for one that was jumped over or cleared.
    pub(crate) c: Option<char>,
    /// Where in the stream it was drawn.
    pub(crate) at: u64,
}

const EMPTY: Cell = Cell { c: None, at: 0 };

impl Cell {
    pub(crate) fn shown(self) -> char {
        self.c.unwrap_or(' ')
    }

    /// Whether it may take another number of columns than one.
    fn vague(self) -> bool {
        self.c.is_some_and(vague)
    }

    /// The most columns that it can take: two for a character that is not ASCII, eight for a tab.
    fn widest(self) -> usize {
        match self.c {
            Some('\t') => 8,
            Some(c) if vague(c) => 2,
            _ => 1,
        }
    }
}

fn vague(c: char) -> bool {
    !(' '..='~').contains(&c)
}

#[derive(Debug, Default)]
pub(crate) struct Row {
    pub(crate) cells: Vec<Cell>,
    /// How many cells are of unknown width, and the most columns that all cells can take.
    vague: usize,
    widest: usize,
    /// The line of the row above goes on in it.
    pub(crate) continued: bool,
    /// Operations that began in it and whose bytes are held ([`crate::hold`]).
    pub(crate) held: usize,
    /// The number of the last of them.
    pub(crate) last: u64,
    /// Text ran over the last column out of it or into it, also when that was cleared since.
    pub(crate) wrapped: bool,
    /// Bytes of it are stored already, though it can still change.
    pub(crate) forced: bool,
}

impl Row {
    fn has_text(&self) -> bool {
        self.cells.iter().any(|c| c.shown() != ' ')
    }

    fn cell(&self, column: usize) -> Cell {
        self.cells.get(column).copied().unwrap_or(EMPTY)
    }

    /// Puts `cell` at `column`, which is drawn already or after the last one.
    fn set(&mut self, column: usize, cell: Cell) {
        if self.cells.len() <= column {
            self.widest += column + 1 - self.cells.len();
            self.cells.resize(column + 1, EMPTY);
        }
        let old = std::mem::replace(&mut self.cells[column], cell);
        self.vague += usize::from(cell.vague());
        self.vague -= usize::from(old.vague());
        self.widest += cell.widest();
        self.widest -= old.widest();
    }

    /// Clears cells; whether that changed what the row shows.
    fn clear(&mut self, from: usize, to: usize) -> bool {
        let to = to.min(self.cells.len());
        let mut changed = false;
        for column in from..to {
            changed |= self.cells[column].shown() != ' ';
            self.set(column, EMPTY);
        }
        while self.cells.last().is_some_and(|c| c.c.is_none()) {
            self.cells.pop();
            self.widest -= 1;
        }
        changed
    }
}

/// What one operation did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Did {
    /// The row and the column of the cursor before it; of a character, the cell it was drawn in.
    pub(crate) row: usize,
    pub(crate) column: usize,
    /// It changed what its own row shows.
    pub(crate) changed: bool,
}

/// The rows of a terminal.
#[derive(Debug)]
pub(crate) struct Terminal {
    size: Size,
    /// The rows from `first` on; what is above was taken.
    rows: VecDeque<Row>,
    first: usize,
    /// How many lines began above `first`.
    lines_above: u64,
    /// The first row of the window.
    top: usize,
    row: usize,
    column: usize,
    /// The last column is drawn, and the next character goes to the next row.
    full: bool,
    /// A character of unknown width is left of the cursor, and nothing set the column since.
    adrift: bool,
    /// The lowest row with text.
    lowest: Option<usize>,
    unresolved: Option<Unresolved>,
    pub(crate) lossy: u64,
}

impl Terminal {
    pub(crate) fn new(size: Size) -> Terminal {
        Terminal {
            size,
            rows: VecDeque::from([Row::default()]),
            first: 0,
            lines_above: 0,
            top: 0,
            row: 0,
            column: 0,
            full: false,
            adrift: false,
            lowest: None,
            unresolved: None,
            lossy: 0,
        }
    }

    /// The first row of the window: a row above it cannot change any more.
    pub(crate) fn top(&self) -> usize {
        self.top
    }

    /// The first row that was not taken.
    pub(crate) fn first(&self) -> usize {
        self.first
    }

    /// The cursor's row and column.
    pub(crate) fn cursor(&self) -> (usize, usize) {
        (self.row, self.column)
    }

    pub(crate) fn columns(&self) -> usize {
        self.size.columns
    }

    pub(crate) fn row(&self, row: usize) -> Option<&Row> {
        self.rows.get(row.checked_sub(self.first)?)
    }

    pub(crate) fn row_mut(&mut self, row: usize) -> Option<&mut Row> {
        self.rows.get_mut(row.checked_sub(self.first)?)
    }

    pub(crate) fn rows_mut(&mut self) -> impl Iterator<Item = &mut Row> {
        self.rows.iter_mut()
    }

    /// The rows of the line that `row` belongs to: the first, and the one after the last.
    pub(crate) fn line(&self, row: usize) -> (usize, usize) {
        let continued = |r: usize| self.row(r).is_some_and(|r| r.continued);
        let mut from = row;
        while continued(from) && from > self.first {
            from -= 1;
        }
        let mut to = row + 1;
        while continued(to) {
            to += 1;
        }
        (from, to)
    }

    /// Takes the first row away.
    pub(crate) fn take(&mut self) -> Option<Row> {
        let row = self.rows.pop_front()?;
        self.first += 1;
        self.lines_above += u64::from(!row.continued);
        Some(row)
    }

    /// The row after the last one that counts: every row with cells, and those above the cursor.
    pub(crate) fn end(&self) -> usize {
        let drawn = self.rows.iter().rposition(|r| !r.cells.is_empty());
        let drawn = drawn.map_or(0, |r| self.first + r + 1);
        drawn.max(self.row + usize::from(self.column > 0))
    }

    fn note(&mut self, row: usize, what: &'static str) {
        if let Some(u) = &mut self.unresolved {
            u.count += 1;
            return;
        }
        let shown = self.rows.iter().take((row + 1).saturating_sub(self.first));
        let line = self.lines_above + shown.filter(|r| !r.continued).count() as u64;
        self.unresolved = Some(Unresolved {
            what,
            line: line.max(1),
            count: 1,
        });
    }

    /// Does `op`, whose bytes begin at `at`.
    pub(crate) fn apply(&mut self, op: Op, at: u64) -> Did {
        let before = Did {
            row: self.row,
            column: self.column,
            changed: false,
        };
        match op {
            Op::Char { c, lossy } => {
                self.lossy += u64::from(lossy);
                return self.draw(c, at);
            }
            Op::Quiet | Op::Body => {}
            Op::Unknown(what) => self.note(self.row, what),
            Op::Down => {
                self.leave();
                self.down();
            }
            Op::Return => self.place(self.row, 0),
            Op::Columns(by) => self.sideways(by),
            Op::Column(column) => self.go(self.row, column),
            Op::To(row, column) => self.go(self.window_row(row), column),
            Op::Row(row) => {
                self.leave();
                self.place_row(self.window_row(row));
            }
            Op::Rows(by) => {
                self.leave();
                self.place_row(self.rows_away(by));
            }
            Op::Lines(by) => self.place(self.rows_away(by), 0),
            Op::Erase(count) => {
                let to = self.column.saturating_add(count);
                let changed = self.clear_cells(self.column, to);
                return Did { changed, ..before };
            }
            Op::ClearRow(part) => {
                let (from, to) = self.span(part);
                let changed = self.clear_cells(from, to);
                return Did { changed, ..before };
            }
            Op::ClearWindow(part) => {
                let changed = self.clear_window(part);
                return Did { changed, ..before };
            }
            Op::ClearHistory => {
                if self.top > 0 {
                    self.note(self.row, CLEARED);
                }
            }
        }
        before
    }

    fn window_row(&self, row: usize) -> usize {
        self.top + row.min(self.size.rows - 1)
    }

    fn rows_away(&self, by: i64) -> usize {
        let far = usize::try_from(by.unsigned_abs()).unwrap_or(usize::MAX);
        match by < 0 {
            true => self.row.saturating_sub(far).max(self.top),
            false => self
                .row
                .saturating_add(far)
                .min(self.top + self.size.rows - 1),
        }
    }

    /// The cursor goes to another row and keeps its column, which must be known.
    fn leave(&mut self) {
        if self.adrift {
            self.note(self.row, COLUMN);
        }
        self.adrift = false;
    }

    fn need(&mut self, row: usize) {
        while self.first + self.rows.len() <= row {
            self.rows.push_back(Row::default());
        }
    }

    fn place_row(&mut self, row: usize) {
        self.need(row);
        self.row = row;
        self.full = false;
    }

    fn place(&mut self, row: usize, column: usize) {
        self.place_row(row);
        self.column = column;
        self.adrift = false;
    }

    /// To a cell that is named by its column.
    fn go(&mut self, row: usize, column: usize) {
        self.need(row);
        let vague = self.row(row).is_some_and(|r| r.vague > 0);
        if vague && column > 0 {
            self.note(row, COLUMN);
        }
        self.place(row, column.min(self.size.columns - 1));
    }

    fn sideways(&mut self, by: i64) {
        let far = usize::try_from(by.unsigned_abs()).unwrap_or(usize::MAX);
        let to = match by < 0 {
            true => self.column.saturating_sub(far),
            false => self.column.saturating_add(far).min(self.size.columns - 1),
        };
        let (left, right) = (self.column.min(to), self.column.max(to));
        let crossed = self.row(self.row).is_some_and(|r| {
            let cells = r
                .cells
                .iter()
                .skip(left)
                .take(right - left + usize::from(self.full));
            cells.copied().any(Cell::vague)
        });
        if crossed {
            self.note(self.row, COLUMN);
        }
        self.column = to;
        self.full = false;
    }

    fn down(&mut self) {
        self.place_row(self.row + 1);
        self.top = self.top.max((self.row + 1).saturating_sub(self.size.rows));
    }

    /// Whether a row below `row` has text.
    fn above_text(&self, row: usize) -> bool {
        self.lowest.is_some_and(|l| l > row)
    }

    fn wrap(&mut self) {
        let left = self.row;
        if let Some(row) = self.row_mut(left) {
            row.wrapped = true;
        }
        self.down();
        self.column = 0;
        self.adrift = false;
        let row = self.row;
        let Some(next) = self.row_mut(row) else {
            return;
        };
        let other = !next.continued && next.has_text();
        next.continued |= !other;
        next.wrapped = true;
        if other {
            self.note(row, CHANGED);
        }
    }

    fn draw(&mut self, c: char, at: u64) -> Did {
        if self.full {
            self.wrap();
        }
        let (row, column) = (self.row, self.column);
        let above = self.above_text(row);
        let last = self.size.columns - 1;
        let Some(cells) = self.row_mut(row) else {
            return Did {
                row,
                column,
                changed: false,
            };
        };
        let old = cells.cell(column);
        let changed = match above {
            true => old.shown() != c,
            false => old.c != Some(c),
        };
        if changed {
            cells.set(column, Cell { c: Some(c), at });
        }
        let wide = changed && cells.vague > 0 && cells.widest > last;
        if changed && above {
            self.note(row, CHANGED);
        }
        if wide {
            self.note(row, WIDTH);
        }
        if changed && c != ' ' {
            self.lowest = self.lowest.max(Some(row));
        }
        // Spaces over its last text: the row has none any more.
        if changed && c == ' ' && old.shown() != ' ' {
            self.settle();
        }
        self.adrift |= vague(c);
        self.full = column == last;
        self.column = (column + 1).min(last);
        Did {
            row,
            column,
            changed,
        }
    }

    fn span(&self, part: Part) -> (usize, usize) {
        match part {
            Part::After => (self.column, usize::MAX),
            Part::Before => (0, self.column + 1),
            Part::All => (0, usize::MAX),
        }
    }

    /// Clears cells of the cursor's row; whether that changed what it shows.
    fn clear_cells(&mut self, from: usize, to: usize) -> bool {
        self.full = false;
        // How far the cells go is known only when none of unknown width is before their end.
        let known = self.row(self.row).is_none_or(|r| {
            let before = r.cells.iter().take(to.min(r.cells.len()));
            to == usize::MAX && !self.adrift || !before.copied().any(Cell::vague)
        });
        let changed = self.clear(self.row, from, to, self.above_text(self.row));
        if changed && !known {
            self.note(self.row, COLUMN);
        }
        self.settle();
        changed
    }

    fn clear(&mut self, row: usize, from: usize, to: usize, above: bool) -> bool {
        let Some(r) = self.row_mut(row) else {
            return false;
        };
        let changed = r.clear(from, to);
        let full = r.cells.len() == self.size.columns;
        // Its line goes on in the next row only while it reaches the last column.
        if let Some(next) = self.row_mut(row + 1) {
            next.continued &= full;
        }
        if changed && above {
            self.note(row, CLEARED);
        }
        changed
    }

    /// Clears the cursor's row in part, and the rows of the window before or after it. Which rows
    /// have text below them is what counted before the clear. Gives whether the cursor's row changed.
    fn clear_window(&mut self, part: Part) -> bool {
        self.full = false;
        let end = self.first + self.rows.len();
        let rows = match part {
            Part::After => self.row..end,
            Part::Before => self.top..self.row + 1,
            Part::All => self.top..end,
        };
        let lowest = self.lowest;
        let mut own = false;
        for row in rows {
            let (from, to) = match row == self.row {
                true => self.span(part),
                false => (0, usize::MAX),
            };
            let changed = self.clear(row, from, to, lowest.is_some_and(|l| l > row));
            own |= changed && row == self.row;
            if let Some(r) = self.row_mut(row).filter(|_| from == 0 && to == usize::MAX) {
                r.continued = false;
            }
        }
        self.settle();
        own
    }

    /// Finds the lowest row with text again, after a clear.
    fn settle(&mut self) {
        let Some(lowest) = self.lowest else {
            return;
        };
        let mut rows = (self.first..=lowest).rev();
        self.lowest = rows.find(|r| self.row(*r).is_some_and(Row::has_text));
    }
}

/// The text of rows, joined to lines.
#[derive(Debug, Default)]
pub(crate) struct Lines {
    pub(crate) lines: Vec<String>,
}

impl Lines {
    pub(crate) fn add(&mut self, row: &Row) {
        let text = row.cells.iter().map(|c| c.shown());
        match self.lines.last_mut() {
            Some(line) if row.continued => line.extend(text),
            _ => self.lines.push(text.collect()),
        }
    }
}

/// A stream read to its end.
#[derive(Debug, Default)]
pub(crate) struct Read {
    pub(crate) lines: Vec<String>,
    pub(crate) lossy: u64,
    pub(crate) unresolved: Option<Unresolved>,
}

/// Reads `bytes` as a terminal of `size`.
pub(crate) fn read(bytes: &[u8], size: Size) -> Read {
    let mut terminal = Terminal::new(size);
    let mut lines = Lines::default();
    let mut tokens = Tokens::default();
    let mut step = |op: Op, _: usize| {
        terminal.apply(op, 0);
        while terminal.first() < terminal.top() {
            let Some(row) = terminal.take() else {
                break;
            };
            lines.add(&row);
        }
    };
    tokens.push(bytes, &mut step);
    tokens.finish(&mut step);
    let end = terminal.end();
    while terminal.first() < end {
        let Some(row) = terminal.take() else {
            break;
        };
        lines.add(&row);
    }
    Read {
        lines: lines.lines,
        lossy: terminal.lossy,
        unresolved: terminal.unresolved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(bytes: &[u8]) -> Vec<String> {
        let read = read(bytes, SIZE);
        assert_eq!(
            read.unresolved,
            None,
            "{:?}",
            String::from_utf8_lossy(bytes)
        );
        read.lines
    }

    #[test]
    fn rows_are_lines_wherever_the_cursor_went() {
        let cases: &[(&[u8], &[&str])] = &[
            (b"plain\r\nlines\r\n", &["plain", "lines"]),
            (b"no final newline", &["no final newline"]),
            (b"a\x1b[3;1Hb\r\n", &["a", "", "b"]),
            (b"\x1b[3;1Ha\r\nb\x1b[7;1H", &["", "", "a", "b", "", ""]),
            (b"a\x1b[4C\x1b[31mb\x1b[m\r\n", &["a    b"]),
            (b"a\x1b[5X\x1b[5Cb\r\n", &["a     b"]),
            // A line feed keeps the column.
            (b"abcd\n    efgh\r\n", &["abcd", "        efgh"]),
            (b"a\x1b[2;9Hc\r\n", &["a", "        c"]),
            // A row may be drawn again while no lower row has text.
            (b" 10%\r 50% half\r100%     \r\n", &["100%     "]),
            (b"ab\x08\x08XY\r\n", &["XY"]),
            (b"one\r\n\x1b[Atwo\r\n", &["two"]),
            (b"\x1b[H\x1b[2J\x1b[3Ja\r\n", &["a"]),
            // A lower row whose text was drawn over with spaces has none.
            (b"\r\nx\r \x1b[1;1Ha \r\n", &["a ", " "]),
            // The same text again, and spaces over empty cells, change nothing.
            (b"a\r\nb\x1b[1;1Ha  \r\nb\r\n", &["a", "b"]),
            (
                b"\x1b]0;title\x07a\x1b(Bb\x1b=c\x1b[?25l\x1b[?2004h\x1b[6n\r\n",
                &["abc"],
            ),
            (b"", &[]),
            (b"\n\n", &["", ""]),
        ];
        for (input, want) in cases {
            assert_eq!(lines(input), *want, "{:?}", String::from_utf8_lossy(input));
        }
    }

    #[test]
    fn a_line_feed_at_the_bottom_scrolls_and_the_rows_above_stay() {
        let mut raw = String::new();
        for i in 1..=60 {
            raw.push_str(&format!("line {i}\r\n"));
        }
        // The window's rows are 12 to 60 and the empty one of the cursor.
        raw.push_str("\x1b[50;1Hlast\r\n\n\x1b[50;1Hend\r\n");
        let lines = lines(raw.as_bytes());
        assert_eq!(lines.len(), 63);
        assert_eq!((&*lines[0], &*lines[59]), ("line 1", "line 60"));
        assert_eq!(lines[60..], ["last", "", "end"]);
    }

    #[test]
    fn a_row_that_runs_over_the_last_column_goes_on_as_the_same_line() {
        let long = "7".repeat(40_000);
        let wide = "w".repeat(SIZE.columns);
        let raw = format!("{long}\x1b[4;1H{wide}\r\nafter\r\n");
        assert_eq!(lines(raw.as_bytes()), [&*long, "", &*wide, "after"]);
    }

    #[test]
    fn a_line_does_not_go_on_behind_a_row_whose_end_was_cleared() {
        let size = Size {
            columns: 4,
            rows: 3,
        };
        for (raw, want) in [
            (&b"abcd \x1b[1;1H\x1b[2Ke\r\n"[..], &["e", " "][..]),
            (b"abcd \x1b[1;2H\x1b[Ke\r\n\n", &["ae", " "]),
            (b"abcd \x1b[1;2H\x1b[Xe\r\n\n", &["aecd "]),
        ] {
            let read = read(raw, size);
            assert_eq!(
                (read.lines, read.unresolved),
                (want.iter().map(|l| (*l).into()).collect(), None)
            );
        }
    }

    #[test]
    fn what_cannot_be_followed_is_unresolved() {
        let wide = "\u{4f60}".repeat(SIZE.columns / 2 + 1);
        let cases: &[(&str, &str, u64)] = &[
            ("a\r\nb\x1b[1;1Hc", CHANGED, 1),
            ("a\r\n\r\nb\x1b[2;1Hc", CHANGED, 2),
            ("a\r\nb\x1b[1;1H\x1b[K", CLEARED, 1),
            ("a\r\nb\x1b[2J", CLEARED, 1),
            ("\u{e9}\x1b[1;5Hb", COLUMN, 1),
            ("\u{e9}\nb", COLUMN, 1),
            ("\u{e9}b\x1b[2Dc", COLUMN, 1),
            (&wide, WIDTH, 1),
            ("a\r\n\x1b[?1049h", "the alternate screen", 2),
            ("\x1b[2L", "an insert or a delete", 1),
            ("\x1b[2;5r", "a scroll region", 1),
            ("\x1b[T", "a scroll", 1),
            ("\x1bM", "a reverse line feed", 1),
            ("\x1b7", "a saved cursor", 1),
            ("\x1b[s", "a saved cursor", 1),
            ("\x1bc", "a reset", 1),
            ("\x1b[?7l", "a sequence that ordo does not follow", 1),
            ("\x1b[4h", "a sequence that ordo does not follow", 1),
            ("\x1b#8", "a sequence that ordo does not follow", 1),
            ("\x1bPq\x1b\\", "a sequence that ordo does not follow", 1),
            ("\x1b]0;no end", "a control string without its end", 1),
        ];
        for (raw, what, line) in cases {
            let got = read(raw.as_bytes(), SIZE).unresolved;
            let got = got.unwrap_or_else(|| panic!("{raw:?} is resolved"));
            assert_eq!((got.what, got.line), (*what, *line), "{raw:?}");
        }
        let two = read(b"\x1b7\x1b8", SIZE).unresolved;
        let two = two.map(|u| u.to_string()).unwrap_or_default();
        assert_eq!(two, "line 1: a saved cursor (the first of 2)");
    }

    #[test]
    fn a_non_ascii_row_is_read_where_no_column_is_needed() {
        let raw = "h\u{e4}\u{20ac}\x1b[3;1H\u{4f60} y\x1b[20Cz\r\n\ta\tb\r\n";
        let gap = " ".repeat(20);
        assert_eq!(
            lines(raw.as_bytes()),
            [
                "h\u{e4}\u{20ac}",
                "",
                &format!("\u{4f60} y{gap}z"),
                "\ta\tb"
            ]
        );
        assert_eq!(read(b"a\xffb\xc3", SIZE).lossy, 2);
    }
}
