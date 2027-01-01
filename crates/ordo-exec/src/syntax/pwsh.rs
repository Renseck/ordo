//! The lexer for PowerShell 7 (D208). It follows PowerShell's own tokenizer for what is a
//! comment and where a string ends; the corpus test compares the two.

use super::{Kind, Lexer, Step, Stop};

/// The keywords at the start of a statement, in lower case.
const KEYWORDS: &[&str] = &[
    "begin",
    "break",
    "catch",
    "class",
    "continue",
    "data",
    "do",
    "dynamicparam",
    "else",
    "elseif",
    "end",
    "enum",
    "exit",
    "filter",
    "finally",
    "for",
    "foreach",
    "function",
    "if",
    "param",
    "process",
    "return",
    "switch",
    "throw",
    "trap",
    "try",
    "until",
    "using",
    "while",
];

/// The stretches of `text`, each with its kind.
pub(super) fn spans(text: &str) -> Vec<(usize, Kind)> {
    let mut pwsh = Pwsh {
        l: Lexer::new(text),
    };
    let ended = pwsh.code(false);
    pwsh.l.finish(ended)
}

/// Where the lexer is in a stretch of code.
struct Code {
    /// A statement can begin here, so a keyword is one.
    statement: bool,
    /// A token begins here, so a `#` begins a comment.
    token: bool,
    /// The `(` that are open.
    parens: usize,
    /// After `foreach`, until its `in`.
    before_in: bool,
    /// After a `|`: the line's end does not end the statement.
    piped: bool,
}

struct Pwsh<'a> {
    l: Lexer<'a>,
}

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

fn line_end(b: u8) -> bool {
    matches!(b, b'\n' | b'\r')
}

/// A character of a variable's name. PowerShell takes letters of every script.
fn name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'?') || b >= 0x80
}

/// A character that ends a bare word.
fn ends_a_word(b: u8) -> bool {
    blank(b) || line_end(b) || b"(){};|&,=>$`@".contains(&b)
}

impl Pwsh<'_> {
    /// The quote at the place: whether it is a double one, and its bytes. PowerShell reads the
    /// curly quotes as quotes too.
    fn quote(&self) -> Option<(bool, usize)> {
        match self.l.peek()? {
            b'\'' => Some((false, 1)),
            b'"' => Some((true, 1)),
            0xe2 if self.l.at(1) == Some(0x80) => match self.l.at(2)? {
                0x98..=0x9b => Some((false, 3)),
                0x9c..=0x9e => Some((true, 3)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Code up to the end of the text, or (`inner`) up to the `)` that closes it; the place is
    /// then before that.
    fn code(&mut self, inner: bool) -> Step {
        let mut c = Code {
            statement: true,
            token: true,
            parens: 0,
            before_in: false,
            piped: false,
        };
        loop {
            let Some(b) = self.l.peek() else {
                return if inner {
                    Err(Stop::Open(self.l.pos))
                } else {
                    Ok(())
                };
            };
            if b == b')' && inner && c.parens == 0 {
                return Ok(());
            }
            self.token(b, &mut c)?;
        }
    }

    /// One token, or one character between tokens.
    fn token(&mut self, b: u8, c: &mut Code) -> Step {
        if let Some((double, len)) = self.quote() {
            c.word();
            return self.string(double, len, Kind::Plain);
        }
        match b {
            b if line_end(b) => {
                self.l.skip(1);
                c.statement = !c.piped;
                c.token = true;
            }
            b if blank(b) => {
                self.l.skip(1);
                c.token = true;
            }
            b'#' if c.token => self.comment(),
            b'<' if c.token && self.l.at(1) == Some(b'#') => return self.block_comment(),
            b'(' | b')' | b'{' | b'}' => self.bracket(b, c),
            b';' | b'|' | b'&' | b'>' => self.operator(c),
            b',' | b'=' => {
                self.l.skip(1);
                // PowerShell 7 takes a statement as a value: `$x = if (...) {...}`.
                c.statement = b == b'=';
                c.token = true;
            }
            b'`' => {
                // The backtick takes the next character; before a line end, the line goes on.
                let crlf = self.l.at(1) == Some(b'\r') && self.l.at(2) == Some(b'\n');
                self.l.skip(if crlf { 3 } else { 2 });
                c.token = false;
            }
            b'$' => {
                c.word();
                return self.dollar(Kind::Plain);
            }
            b'@' => return self.at_sign(c),
            _ => self.word(c),
        }
        Ok(())
    }

    fn bracket(&mut self, b: u8, c: &mut Code) {
        self.l.skip(1);
        c.token = true;
        c.piped = false;
        c.statement = b != b')';
        match b {
            b'(' => c.parens += 1,
            b')' => {
                c.parens = c.parens.saturating_sub(1);
                c.before_in = false;
            }
            _ => {}
        }
    }

    fn operator(&mut self, c: &mut Code) {
        self.l.mark(Kind::Plain);
        let from = self.l.pos;
        let double = [&b"||"[..], b"&&", b">>"]
            .iter()
            .any(|op| self.l.starts(op));
        self.l.skip(if double { 2 } else { 1 });
        let redirection = self.l.since(from).contains(&b'>');
        if redirection
            && self.l.peek() == Some(b'&')
            && self.l.at(1).is_some_and(|b| b.is_ascii_digit())
        {
            self.l.skip(2);
        }
        c.piped = self.l.since(from) == b"|";
        self.l.mark(Kind::Operator);
        c.token = true;
        if !redirection {
            c.statement = matches!(self.l.since(from), b";" | b"&&" | b"||");
        }
    }

    /// `#` to the end of the line.
    fn comment(&mut self) {
        self.l.mark(Kind::Plain);
        self.l.skip_to(line_end);
        self.l.mark(Kind::Comment);
    }

    /// `<# ... #>`, over lines.
    fn block_comment(&mut self) -> Step {
        self.l.mark(Kind::Plain);
        let from = self.l.pos;
        self.l.skip(2);
        while !self.l.starts(b"#>") {
            if self.l.peek().is_none() {
                return Err(Stop::Open(from));
            }
            self.l.skip(1);
        }
        self.l.skip(2);
        self.l.mark(Kind::Comment);
        Ok(())
    }

    /// A bare word, and whether it is a keyword where it stands.
    fn word(&mut self, c: &mut Code) {
        let start = self.l.pos;
        self.l.skip(1);
        while self.l.peek().is_some_and(|b| !ends_a_word(b)) && self.quote().is_none() {
            self.l.skip(1);
        }
        let word = String::from_utf8_lossy(self.l.since(start)).to_ascii_lowercase();
        let keyword = if c.before_in {
            word == "in"
        } else {
            c.statement && KEYWORDS.contains(&word.as_str()) && !self.is_assigned()
        };
        self.l.mark_to(start, Kind::Plain);
        c.word();
        if word == "--%" {
            // The rest of the line goes to the program as it is.
            self.l.skip_to(line_end);
        }
        if !keyword {
            return;
        }
        self.l.mark(Kind::Keyword);
        c.before_in = word == "foreach";
    }

    /// Whether a `=` follows: then the word is the key of a hashtable.
    fn is_assigned(&self) -> bool {
        let rest = self.l.src.get(self.l.pos..).unwrap_or_default();
        rest.iter().find(|b| !blank(**b)) == Some(&b'=')
    }

    /// What a `@` begins: a here-string, an array, or nothing.
    fn at_sign(&mut self, c: &mut Code) -> Step {
        let from = self.l.pos;
        c.word();
        if self.l.at(1) == Some(b'(') {
            self.l.mark(Kind::Plain);
            self.l.skip(2);
            self.l.mark(Kind::Variable);
            return self.substitution(from);
        }
        self.l.skip(1);
        let Some((double, len)) = self.quote() else {
            return Ok(());
        };
        // A here-string begins only when nothing but blanks follows its quote on the line.
        let rest = self.l.src.get(self.l.pos + len..).unwrap_or_default();
        let blanks = rest.iter().take_while(|b| blank(**b)).count();
        if !rest.get(blanks).copied().is_some_and(line_end) {
            return Ok(());
        }
        self.l.mark_to(from, Kind::Plain);
        self.l.skip(len + blanks);
        self.here_string(from, double)
    }

    /// The lines of a here-string, up to the line that begins with its quote and `@`.
    fn here_string(&mut self, from: usize, double: bool) -> Step {
        loop {
            self.l.skip_to(|b| b == b'\n');
            if self.l.peek().is_none() {
                return Err(Stop::Open(from));
            }
            self.l.skip(1);
            let closes = self.quote().filter(|(d, _)| *d == double);
            if let Some((_, len)) = closes.filter(|(_, len)| self.l.at(*len) == Some(b'@')) {
                self.l.skip(len + 1);
                self.l.mark(Kind::String);
                return Ok(());
            }
            if double {
                self.here_line(from)?;
            }
        }
    }

    /// The variables and substitutions of one line of a double-quoted here-string.
    fn here_line(&mut self, from: usize) -> Step {
        while let Some(b) = self.l.peek().filter(|b| *b != b'\n') {
            match b {
                b'$' => self.dollar(Kind::String).map_err(|s| s.since(from))?,
                b'`' if self.l.at(1) != Some(b'\n') => self.l.skip(2),
                _ => self.l.skip(1),
            }
        }
        Ok(())
    }

    /// A quoted string whose first quote, of `len` bytes, is at the place.
    fn string(&mut self, double: bool, len: usize, around: Kind) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        self.l.deeper(from)?;
        self.l.skip(len);
        loop {
            if self.l.peek().is_none() {
                return Err(Stop::Open(from));
            }
            match self.quote().filter(|(d, _)| *d == double) {
                Some((_, len)) if self.closes(len, double) => {
                    self.l.skip(len);
                    break;
                }
                // Two quotes are one quote inside the string.
                Some((_, len)) => self.l.skip(2 * len),
                None => self.inside(double).map_err(|s| s.since(from))?,
            }
        }
        self.l.mark(Kind::String);
        self.l.depth -= 1;
        Ok(())
    }

    /// Whether the quote of `len` bytes at the place ends its string: no quote of its kind follows.
    fn closes(&self, len: usize, double: bool) -> bool {
        let next = Pwsh {
            l: Lexer {
                src: self.l.src,
                pos: self.l.pos + len,
                done: 0,
                spans: Vec::new(),
                depth: 0,
            },
        };
        !next.quote().is_some_and(|(d, _)| d == double)
    }

    /// One character inside a string, or a variable or substitution of a double-quoted one.
    fn inside(&mut self, double: bool) -> Step {
        match self.l.peek() {
            Some(b'$') if double => return self.dollar(Kind::String),
            Some(b'`') if double => self.l.skip(2),
            _ => self.l.skip(1),
        }
        Ok(())
    }

    /// What a `$` begins. What is before it is `around`.
    fn dollar(&mut self, around: Kind) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        match self.l.at(1) {
            Some(b'(') => {
                self.l.skip(2);
                self.l.mark(Kind::Variable);
                return self.substitution(from);
            }
            Some(b'{') => {
                self.l.skip(2);
                while self.l.peek().is_some_and(|b| b != b'}') {
                    self.l.skip(if self.l.peek() == Some(b'`') { 2 } else { 1 });
                }
                if self.l.peek().is_none() {
                    return Err(Stop::Open(from));
                }
                self.l.skip(1);
            }
            Some(b'$' | b'^') => self.l.skip(2),
            Some(b) if name(b) => {
                self.l.skip(1);
                self.name();
            }
            // A `$` of its own is a character like any other.
            _ => {
                self.l.skip(1);
                return Ok(());
            }
        }
        self.l.mark(Kind::Variable);
        Ok(())
    }

    /// The rest of a variable's name; a `:` belongs to it when a name follows (`$env:PATH`).
    fn name(&mut self) {
        loop {
            let scope = self.l.peek() == Some(b':') && self.l.at(1).is_some_and(name);
            let more = self.l.peek().is_some_and(name) && self.quote().is_none();
            if !(more || scope) {
                return;
            }
            self.l.skip(1);
        }
    }

    /// Code up to the `)` that closes what began at `from`.
    fn substitution(&mut self, from: usize) -> Step {
        self.l.deeper(from)?;
        self.code(true).map_err(|s| s.since(from))?;
        self.l.mark(Kind::Plain);
        self.l.skip(1);
        self.l.mark(Kind::Variable);
        self.l.depth -= 1;
        Ok(())
    }
}

impl Code {
    /// A word, a string or a variable was read: what follows begins no statement and no token.
    fn word(&mut self) {
        self.statement = false;
        self.token = false;
        self.piped = false;
    }
}
