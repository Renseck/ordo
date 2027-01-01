//! The kinds of the pieces of a script, for the human's eye only (D207 to D209). A lexer reads
//! the raw text and says of every character what it is; the pieces are the text as
//! [`crate::visible`] shows it, so a colour changes no character. Where a lexer cannot know how
//! the shell reads the text, everything from there on is plain: plain means "read this".

use ordo_model::Dialect;

use crate::visible;

/// What a piece of a script is. The set is closed (D208).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Everything else, and everything after the place where the lexer gave up.
    Plain,
    /// A comment.
    Comment,
    /// A quoted string with its quotes.
    String,
    /// A variable, and the marks of a substitution.
    Variable,
    /// A reserved word where the shell reads it as one.
    Keyword,
    /// A pipe, a list, a redirection; a heredoc's operator with its delimiter.
    Operator,
}

/// A piece of one line, as it is shown (D110).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// What it is.
    pub kind: Kind,
    /// Its text, with every control character as a visible escape.
    pub text: String,
}

/// The lines of `text` as pieces. Joined with a line end between the lines, the pieces are
/// [`visible::text`] of `text`, whatever the lexer made of it.
pub fn lines(dialect: Dialect, text: &str) -> Vec<Vec<Piece>> {
    // No dialect has its lexer yet: everything is plain.
    let spans = match dialect {
        Dialect::Bash | Dialect::Sh | Dialect::Pwsh => Vec::new(),
    };
    pieces(text, &spans)
}

/// `text` as lines of pieces. `spans` are the ends of the stretches of one kind, in order; a
/// character that no span covers is plain.
fn pieces(text: &str, spans: &[(usize, Kind)]) -> Vec<Vec<Piece>> {
    let mut out = vec![Vec::new()];
    let mut spans = spans.iter().peekable();
    let mut col = 0;
    for (at, c) in text.char_indices() {
        while spans.next_if(|(end, _)| *end <= at).is_some() {}
        if c == '\n' {
            out.push(Vec::new());
            col = 0;
            continue;
        }
        let kind = spans.peek().map_or(Kind::Plain, |(_, kind)| *kind);
        let Some(line) = out.last_mut() else { continue };
        if line.last().is_none_or(|p: &Piece| p.kind != kind) {
            let text = String::new();
            line.push(Piece { kind, text });
        }
        if let Some(piece) = line.last_mut() {
            col = visible::put(&mut piece.text, c, col);
        }
    }
    out
}

#[cfg(test)]
mod tests;
