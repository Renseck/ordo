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

#[cfg(test)]
mod tests {
    use super::*;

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
