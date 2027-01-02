//! Text in a given number of columns. Widths are those of the terminal cells, so a wide
//! character counts as two.

use ratatui::style::Style;
use ratatui::text::Span;

/// The columns `text` takes.
pub(crate) fn width(text: &str) -> usize {
    Span::raw(text).width()
}

/// `text` in at most `columns`, with `mark` at the end when it was cut.
pub(crate) fn cut(text: &str, columns: usize, mark: &str) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    let room = columns.saturating_sub(width(mark));
    let mut out = rows(text, room.max(1))
        .into_iter()
        .next()
        .unwrap_or_default();
    if room == 0 {
        out.clear();
    }
    out.push_str(mark);
    out
}

/// How many rows [`rows`] makes of it.
pub(crate) fn count(line: &str, columns: usize) -> usize {
    if line.is_ascii() {
        return line.len().div_ceil(columns.max(1)).max(1);
    }
    rows(line, columns).len()
}

/// One line of text as rows of at most `columns`; at least one row. Nothing is left out.
pub(crate) fn rows(line: &str, columns: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for g in Span::raw(line).styled_graphemes(Style::new()) {
        let w = width(g.symbol);
        if used + w > columns && used > 0 {
            out.push(String::new());
            used = 0;
        }
        if let Some(row) = out.last_mut() {
            row.push_str(g.symbol);
        }
        used += w;
    }
    out
}

/// One line that is made of pieces, as the rows that [`rows`] makes of the whole line; each row
/// as the pieces that it has, with their kinds. A piece that goes on in the next row keeps its
/// kind there.
pub(crate) fn rows_of<K: Copy>(pieces: &[(K, &str)], columns: usize) -> Vec<Vec<(K, String)>> {
    let line: String = pieces.iter().map(|(_, text)| *text).collect();
    let mut end = 0;
    let ends = pieces.iter().map(|(kind, text)| {
        end += text.len();
        (end, *kind)
    });
    let mut ends = ends.peekable();
    let mut at = 0;
    let mut out = Vec::new();
    for row in rows(&line, columns) {
        let row_end = at + row.len();
        let mut parts = Vec::new();
        while at < row_end {
            while ends.next_if(|(end, _)| *end <= at).is_some() {}
            let Some((end, kind)) = ends.peek().copied() else {
                break;
            };
            let upto = end.min(row_end);
            parts.push((kind, line.get(at..upto).unwrap_or_default().to_owned()));
            at = upto;
        }
        at = row_end;
        out.push(parts);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_of_pieces_are_the_rows_of_the_whole_line() {
        let pieces = [('a', "ab"), ('b', "漢字cd"), ('c', ""), ('d', "e")];
        let whole: String = pieces.iter().map(|p| p.1).collect();
        for columns in 1..10 {
            let made = rows_of(&pieces, columns);
            let text = |row: &Vec<(char, String)>| row.iter().map(|p| p.1.as_str()).collect();
            let texts: Vec<String> = made.iter().map(text).collect();
            assert_eq!(texts, rows(&whole, columns), "{columns}");
        }
        // A piece that goes on in the next row keeps its kind, and no piece is empty.
        let made = rows_of(&pieces, 3);
        let own = |k: char, t: &str| (k, t.to_owned());
        assert_eq!(made[0], [own('a', "ab")]);
        assert_eq!(made[1], [own('b', "漢")]);
        assert_eq!(made[2], [own('b', "字c")]);
        assert_eq!(made[3], [own('b', "d"), own('d', "e")]);
        assert_eq!(rows_of::<char>(&[], 3), [vec![]]);
    }

    #[test]
    fn a_wide_character_never_straddles_a_cut_or_a_row() {
        assert_eq!(cut("abc", 3, "…"), "abc");
        assert_eq!(cut("abcd", 3, "…"), "ab…");
        assert_eq!(cut("a漢字", 4, "…"), "a漢…");
        assert_eq!(cut("漢字x", 4, "…"), "漢…");
        assert_eq!(rows("a漢字b", 3), ["a漢", "字b"]);
        assert_eq!(rows("", 3), [""]);
        assert_eq!(rows("abcdef", 4).concat(), "abcdef");
        for line in ["", "abcd", "abcde", "abcdefgh", "a漢字b", "漢字漢字"] {
            assert_eq!(count(line, 4), rows(line, 4).len(), "{line}");
        }
    }
}
