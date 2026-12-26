//! A list with columns, a filter and one selected row (spec 17.2, 17.4). The selection belongs
//! to an entry, not to a place: a list that changes under the human keeps the entry selected.

use ordo_exec::visible::field;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::fit;
use crate::pane::{below, row};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// A column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    /// Its heading.
    pub title: &'static str,
    /// Its width; `None` shares what the others leave.
    pub width: Option<u16>,
}

/// What a row has in a column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// Text; it may be anybody's.
    Text(String),
    /// A state.
    Mark(Mark),
    /// A state, and the glyphs of what else holds for it.
    Marks(Mark, Vec<Token>),
}

/// A row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is about: the same entry has the same id in every version of the list.
    pub id: String,
    /// One per column.
    pub cells: Vec<Cell>,
}

impl Row {
    fn has(&self, filter: &str) -> bool {
        let text = |c: &Cell| match c {
            Cell::Text(t) => t.to_lowercase(),
            Cell::Mark(m) | Cell::Marks(m, _) => m.word.to_lowercase(),
        };
        self.cells.iter().any(|c| text(c).contains(filter))
    }
}

/// A move in a list or a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// One row up.
    Up,
    /// One row down.
    Down,
    /// One page up.
    PageUp,
    /// One page down.
    PageDown,
    /// To the first row.
    Home,
    /// To the last row.
    End,
}

impl Move {
    /// Where it leads from `at` in `len` rows, with `page` of them on the screen.
    pub(crate) fn from(self, at: usize, len: usize, page: usize) -> usize {
        let page = page.max(1);
        let to = match self {
            Move::Up => at.saturating_sub(1),
            Move::Down => at.saturating_add(1),
            Move::PageUp => at.saturating_sub(page),
            Move::PageDown => at.saturating_add(page),
            Move::Home => 0,
            Move::End => len,
        };
        to.min(len.saturating_sub(1))
    }
}

/// A list as the human left it.
#[derive(Debug, Default)]
pub struct List {
    rows: Vec<Row>,
    filter: String,
    /// The selected entry and its place, for when the entry goes.
    selected: Option<String>,
    at: usize,
    top: usize,
    page: usize,
    /// Whether the human saw it, or an entry was chosen: before that the first one is selected,
    /// after that the selection never jumps.
    seen: bool,
}

impl List {
    /// The rows as they are now. The selected entry stays selected; when it is gone, the one
    /// in its place is.
    pub fn set(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.settle();
    }

    /// Shows only the rows with this text in a column, in any case; an empty one shows all.
    pub fn filter(&mut self, text: &str) {
        self.filter = text.to_lowercase();
        self.settle();
    }

    /// Moves the selection.
    pub fn go(&mut self, to: Move) {
        let (len, page) = (self.shown().count(), self.page);
        self.seen = true;
        self.at = to.from(self.at, len, page);
        self.selected = self.id_at(self.at);
    }

    /// Selects the entry `id`, if it is shown.
    pub fn select(&mut self, id: &str) -> bool {
        let at = self.shown().position(|r| r.id == id);
        let Some(at) = at else {
            return false;
        };
        self.at = at;
        self.seen = true;
        self.selected = Some(id.to_owned());
        true
    }

    /// How many entries it shows.
    pub fn len(&self) -> usize {
        self.shown().count()
    }

    /// Whether it shows none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What it is filtered by.
    pub fn filtered(&self) -> &str {
        &self.filter
    }

    /// The id of the selected entry.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    fn id_at(&self, at: usize) -> Option<String> {
        self.shown().nth(at).map(|r| r.id.clone())
    }

    fn shown(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| r.has(&self.filter))
    }

    fn settle(&mut self) {
        let len = self.shown().count();
        if !self.seen {
            self.at = 0;
            self.selected = self.id_at(0);
            return;
        }
        let known = self
            .shown()
            .position(|r| Some(&r.id) == self.selected.as_ref());
        self.at = known.unwrap_or(self.at.min(len.saturating_sub(1)));
        self.selected = self.id_at(self.at);
    }

    /// Draws the headings and the rows around the selected one. `empty` says why there are
    /// none.
    pub fn draw(
        &mut self,
        f: &mut Frame,
        area: Rect,
        columns: &[Column],
        empty: &str,
        theme: Theme,
    ) {
        let widths = widths(columns, usize::from(area.width).saturating_sub(2));
        let titles = columns.iter().zip(&widths);
        let titles = titles.map(|(c, w)| Span::raw(cell(c.title, *w, theme)));
        let head: Line = std::iter::once(Span::raw("  ")).chain(titles).collect();
        f.render_widget(head.style(theme.dim()), row(area, 0));
        let area = below(area, 1);
        self.page = usize::from(area.height);
        self.seen = true;
        let len = self.shown().count();
        self.top = top(self.top, self.at, self.page, len);
        if len == 0 {
            let filtered = format!("no entry has {:?}; Esc clears the filter", self.filter);
            let why = if self.rows.is_empty() {
                empty
            } else {
                &filtered
            };
            let rows = fit::rows(&field(why), usize::from(area.width).max(1));
            for (n, text) in (0..area.height).zip(rows) {
                f.render_widget(Line::styled(text, theme.dim()), row(area, n));
            }
            return;
        }
        let rows = self.shown().enumerate().skip(self.top);
        for (n, (i, r)) in (0..area.height).zip(rows) {
            draw_row(f, row(area, n), r, &widths, i == self.at, theme);
        }
    }
}

fn draw_row(f: &mut Frame, at: Rect, r: &Row, widths: &[usize], selected: bool, theme: Theme) {
    let mut line = Line::from(if selected { "> " } else { "  " });
    for (c, w) in r.cells.iter().zip(widths) {
        line.push_span(match c {
            Cell::Text(t) => Span::raw(cell(t, *w, theme)),
            Cell::Mark(m) => {
                let mark = theme.mark(*m);
                Span::styled(cell(&mark.content, *w, theme), mark.style)
            }
            Cell::Marks(m, with) => {
                let mark = theme.mark(*m);
                let with = with.iter().map(|t| format!(" {}", theme.glyph(*t)));
                let text = std::iter::once(mark.content.into_owned()).chain(with);
                Span::styled(cell(&text.collect::<String>(), *w, theme), mark.style)
            }
        });
    }
    if selected {
        f.buffer_mut().set_style(at, theme.chosen());
        line = line.patch_style(theme.chosen());
    }
    f.render_widget(line, at);
}

/// The first row on the screen, so that row `at` is on it.
fn top(top: usize, at: usize, page: usize, len: usize) -> usize {
    let last = len.saturating_sub(page);
    top.max((at + 1).saturating_sub(page)).min(at).min(last)
}

fn widths(columns: &[Column], room: usize) -> Vec<usize> {
    let fixed: usize = columns
        .iter()
        .filter_map(|c| c.width)
        .map(usize::from)
        .sum();
    let open = columns.iter().filter(|c| c.width.is_none()).count().max(1);
    let share = room.saturating_sub(fixed) / open;
    let width = |c: &Column| c.width.map_or(share, usize::from);
    columns.iter().map(width).collect()
}

/// `text` in a column of `width`, the last cell left empty.
fn cell(text: &str, width: usize, theme: Theme) -> String {
    let mut out = fit::cut(&field(text), width.saturating_sub(1), theme.cut());
    out.extend(std::iter::repeat_n(
        ' ',
        width.saturating_sub(fit::width(&out)),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{draw, plain};

    const COLUMNS: [Column; 3] = [
        Column {
            title: "state",
            width: Some(16),
        },
        Column {
            title: "run",
            width: Some(8),
        },
        Column {
            title: "title",
            width: None,
        },
    ];

    fn entry(id: &str, title: &str) -> Row {
        Row {
            id: id.into(),
            cells: vec![
                Cell::Mark(Token::Queued.into()),
                Cell::Text(id.into()),
                Cell::Text(title.into()),
            ],
        }
    }

    fn many(n: usize) -> Vec<Row> {
        (0..n)
            .map(|i| entry(&format!("r-{i}"), &format!("title {i}")))
            .collect()
    }

    fn shown(list: &mut List, height: u16) -> String {
        draw(48, height, |f| {
            list.draw(f, f.area(), &COLUMNS, "nothing here", plain());
        })
    }

    #[test]
    fn an_untrusted_title_stays_in_its_cell_d110() {
        let mut list = List::default();
        list.set(vec![
            entry("r-1", "one\n> forged \u{1b}[2J\u{202e}txet"),
            entry("r-2", "漢字漢字漢字漢字漢字漢字漢字"),
        ]);
        insta::assert_snapshot!(shown(&mut list, 4));
    }

    #[test]
    fn the_first_entry_is_selected_until_the_list_was_seen() {
        let row = |id: &str| Row {
            id: id.to_owned(),
            cells: vec![Cell::Text(id.to_owned())],
        };
        let mut list = List::default();
        list.set(vec![row("b")]);
        list.set(vec![row("a"), row("b")]);
        assert_eq!(list.selected(), Some("a"));
        draw(20, 3, |f| list.draw(f, f.area(), &[], "none", plain()));
        list.set(vec![row("0"), row("a"), row("b")]);
        assert_eq!(list.selected(), Some("a"));
    }

    #[test]
    fn the_selection_belongs_to_the_entry() {
        let mut list = List::default();
        list.set(many(5));
        list.go(Move::Down);
        list.go(Move::Down);
        assert_eq!(list.selected(), Some("r-2"));
        // An entry above it goes, one comes: r-2 stays selected.
        let mut rows = many(5);
        rows.remove(0);
        list.set(rows);
        assert_eq!(list.selected(), Some("r-2"));
        // It goes itself: the next one takes its place, and the last row at the end.
        list.set(vec![entry("r-1", ""), entry("r-3", ""), entry("r-4", "")]);
        assert_eq!(list.selected(), Some("r-3"));
        list.set(vec![entry("r-1", "")]);
        assert_eq!(list.selected(), Some("r-1"));
        list.set(Vec::new());
        assert_eq!(list.selected(), None);
        assert!(shown(&mut list, 3).contains("nothing here"));
    }

    #[test]
    fn a_filter_selects_only_what_it_shows() {
        let mut list = List::default();
        list.set(many(12));
        list.filter("TITLE 1");
        assert_eq!(list.selected(), Some("r-1"));
        list.go(Move::End);
        assert_eq!(list.selected(), Some("r-11"));
        assert!(!shown(&mut list, 9).contains("title 2"));
        list.filter("none of them");
        assert_eq!(list.selected(), None);
        assert!(shown(&mut list, 3).contains("Esc clears the"));
    }

    #[test]
    fn the_selected_row_is_on_the_screen() {
        let mut list = List::default();
        list.set(many(20));
        for (to, id) in [
            (Move::PageDown, "r-1"),
            (Move::End, "r-19"),
            (Move::PageUp, "r-15"),
            (Move::Home, "r-0"),
            (Move::Up, "r-0"),
        ] {
            list.go(to);
            assert_eq!(list.selected(), Some(id));
            let seen = shown(&mut list, 5);
            let line = seen.lines().find(|l| l.contains("> "));
            assert!(
                line.is_some_and(|l| l.contains(&format!("{id} "))),
                "{seen}"
            );
        }
        // A longer screen shows no empty rows below the last entry.
        list.go(Move::End);
        shown(&mut list, 5);
        assert!(shown(&mut list, 11).contains("title 10"));
    }
}
