//! The kinds of the pieces of a script, for the human's eye only (D207 to D209). A lexer reads
//! the raw text and says of every character what it is; the pieces are the text as
//! [`crate::visible`] shows it, so a colour changes no character. Where a lexer cannot know how
//! the shell reads the text, everything from there on is plain: plain means "read this".

use ordo_model::Dialect;

use crate::visible;

mod sh;

/// How deep quotes and substitutions may nest before a lexer gives up.
const DEPTH: usize = 32;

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
    let spans = match dialect {
        Dialect::Bash => sh::spans(text, true),
        Dialect::Sh => sh::spans(text, false),
        // Its lexer is not there yet: everything is plain.
        Dialect::Pwsh => Vec::new(),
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

/// Why a lexer stopped before the end of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// Something that began here has no end in the text.
    Open(usize),
    /// From here on the lexer does not know.
    Here(usize),
}

impl Stop {
    /// The same, for what began at `from` and holds the place: that has no end either.
    fn since(self, from: usize) -> Stop {
        match self {
            Stop::Open(at) => Stop::Open(at.min(from)),
            here @ Stop::Here(_) => here,
        }
    }

    fn at(self) -> usize {
        match self {
            Stop::Open(at) | Stop::Here(at) => at,
        }
    }
}

/// A step of a lexer.
type Step = Result<(), Stop>;

/// The text, the place in it, and the stretches that have a kind already.
struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    /// Up to here every byte has its kind.
    done: usize,
    spans: Vec<(usize, Kind)>,
    depth: usize,
}

/// A place to go back to.
struct Saved {
    pos: usize,
    done: usize,
    spans: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Lexer<'a> {
        Lexer {
            src: text.as_bytes(),
            pos: 0,
            done: 0,
            spans: Vec::new(),
            depth: 0,
        }
    }

    /// The byte at the place.
    fn peek(&self) -> Option<u8> {
        self.at(0)
    }

    /// The byte `n` after the place.
    fn at(&self, n: usize) -> Option<u8> {
        self.src.get(self.pos + n).copied()
    }

    /// Whether the text goes on with `s` here.
    fn starts(&self, s: &[u8]) -> bool {
        self.src.get(self.pos..).is_some_and(|r| r.starts_with(s))
    }

    /// The text from `from` to the place.
    fn since(&self, from: usize) -> &'a [u8] {
        self.src.get(from..self.pos).unwrap_or_default()
    }

    /// Goes `n` bytes on, never past the end.
    fn skip(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.src.len());
    }

    /// Goes on to the first byte for which `end` holds, or to the end of the text.
    fn skip_to(&mut self, end: impl Fn(u8) -> bool) {
        while self.peek().is_some_and(|b| !end(b)) {
            self.pos += 1;
        }
    }

    /// Everything before the place that has no kind yet is `kind`.
    fn mark(&mut self, kind: Kind) {
        self.mark_to(self.pos, kind);
    }

    /// Everything before `upto` that has no kind yet is `kind`.
    fn mark_to(&mut self, upto: usize, kind: Kind) {
        let upto = upto.min(self.src.len());
        if upto <= self.done {
            return;
        }
        self.done = upto;
        match self.spans.last_mut() {
            Some(last) if last.1 == kind => last.0 = upto,
            _ => self.spans.push((upto, kind)),
        }
    }

    /// One level deeper for what begins at `from`, or a stop there when that is too deep.
    fn deeper(&mut self, from: usize) -> Step {
        if self.depth >= DEPTH {
            return Err(Stop::Here(from));
        }
        self.depth += 1;
        Ok(())
    }

    fn save(&self) -> Saved {
        Saved {
            pos: self.pos,
            done: self.done,
            spans: self.spans.len(),
        }
    }

    /// Back to `saved`, as if nothing was read since.
    fn restore(&mut self, saved: &Saved) {
        self.pos = saved.pos;
        self.done = saved.done;
        self.spans.truncate(saved.spans);
        if let Some(last) = self.spans.last_mut() {
            last.0 = last.0.min(saved.done);
        }
    }

    /// The stretches. After a stop, everything from its place on is plain.
    fn finish(mut self, stopped: Result<(), Stop>) -> Vec<(usize, Kind)> {
        self.pos = self.src.len();
        let Err(stop) = stopped else {
            self.mark(Kind::Plain);
            return self.spans;
        };
        let from = stop.at();
        let mut kept = Vec::new();
        let mut start = 0;
        for (end, kind) in self.spans {
            if start >= from {
                break;
            }
            kept.push((end.min(from), kind));
            start = end;
        }
        kept.push((self.src.len(), Kind::Plain));
        kept
    }
}

#[cfg(test)]
mod tests;
