use proptest::prelude::*;

use super::*;

mod corpus;
mod pwsh;
mod sh;

/// The pieces as one text again.
pub(super) fn joined(lines: &[Vec<Piece>]) -> String {
    let line = |l: &Vec<Piece>| l.iter().map(|p| p.text.as_str()).collect::<String>();
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The pieces of one line as `kind:text`.
pub(super) fn said(line: &[Piece]) -> Vec<String> {
    let one = |p: &Piece| format!("{:?}:{}", p.kind, p.text);
    line.iter().map(one).collect()
}

#[test]
fn the_pieces_are_the_visible_text_with_a_kind_each() {
    // A tab takes the columns that it takes in the whole line, also behind another piece.
    let text = "ab\tc\n\u{1b}x\n\n漢字z";
    let spans = [
        (1, Kind::Comment),
        (4, Kind::String),
        (7, Kind::Plain),
        (12, Kind::Keyword),
    ];
    let lines = pieces(text, &spans);
    assert_eq!(joined(&lines), visible::text(text));
    assert_eq!(said(&lines[0]), ["Comment:a", "String:b      c"]);
    assert_eq!(said(&lines[1]), ["Plain:\\x1bx"]);
    assert!(lines[2].is_empty());
    // A span that ends inside a character: the character has the kind of its first byte.
    assert_eq!(said(&lines[3]), ["Keyword:漢", "Plain:字z"]);
    // A text that ends with a line end has an empty last line, as the text has.
    assert_eq!(pieces("a\n", &[]).len(), 2);
    assert_eq!(pieces("", &[]), [vec![]]);
}

/// Texts with much of what a lexer looks at, and anything else.
fn scripts() -> impl Strategy<Value = String> {
    let parts = prop_oneof![
        8 => proptest::sample::select(vec![
            "'", "\"", "`", "$", "$(", "$((", "${", "(", ")", "))", "{", "}", "#", "<#", "#>",
            "<<", "<<-", "<<<", "EOF", "\n", "\r\n", "\t", " ", "\\", ";", "|", "&&", ">", "@'",
            "'@", "@\"", "\"@", "@(", "if", "case", "in", "esac", "foreach", "[[", "]]", "=",
            "x", "$x", "--%", "\u{201c}", "\u{2019}", "漢", "\u{1b}[31m",
        ]).prop_map(str::to_owned),
        1 => any::<char>().prop_map(String::from),
    ];
    proptest::collection::vec(parts, 0..60).prop_map(|p| p.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn no_character_changes_whatever_the_text_is(text in scripts()) {
        for dialect in [Dialect::Bash, Dialect::Sh, Dialect::Pwsh] {
            prop_assert_eq!(joined(&lines(dialect, &text)), visible::text(&text));
        }
    }
}

/// The text with every piece that is not plain between marks: `«C:# a comment»`.
pub(super) fn marked(dialect: Dialect, text: &str) -> String {
    let piece = |p: &Piece| match p.kind {
        Kind::Plain => p.text.clone(),
        kind => format!("«{}:{}»", &format!("{kind:?}")[..1], p.text),
    };
    let line = |l: &Vec<Piece>| l.iter().map(piece).collect::<String>();
    let lines = lines(dialect, text);
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}
