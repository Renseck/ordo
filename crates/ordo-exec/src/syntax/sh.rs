//! The lexer for `sh` and `bash` (D208). It follows the shell where a reviewer's eye depends on
//! it: what is a comment, where a string and a heredoc end. Where only a parser knows, it stops
//! (D209).

use super::{Kind, Lexer, Step, Stop};

/// The words that `sh` reads as reserved at the place of a command.
const RESERVED: &[&[u8]] = &[
    b"if", b"then", b"else", b"elif", b"fi", b"for", b"while", b"until", b"do", b"done", b"case",
    b"esac", b"time", b"{", b"}", b"!",
];

/// Those that only bash has.
const RESERVED_BASH: &[&[u8]] = &[b"function", b"select", b"[["];

/// The words after which a command comes.
const BEFORE_A_COMMAND: &[&[u8]] = &[
    b"if", b"then", b"else", b"elif", b"while", b"until", b"do", b"time", b"{", b"!",
];

/// The operators of more than one character, the longer ones first.
const OPERATORS: &[&[u8]] = &[
    b";;&", b"&>>", b";;", b";&", b"&>", b"&&", b"||", b"|&", b">>", b">&", b"<&", b"<>", b">|",
];

/// The stretches of `text`, each with its kind.
pub(super) fn spans(text: &str, bash: bool) -> Vec<(usize, Kind)> {
    let mut sh = Sh {
        l: Lexer::new(text),
        bash,
        heredocs: Vec::new(),
        substitutions: 0,
    };
    let mut ended = sh.code(Until::End);
    if let (Ok(()), Some(open)) = (ended, sh.heredocs.first()) {
        ended = Err(Stop::Open(open.at));
    }
    sh.l.finish(ended)
}

/// Where a stretch of code ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    /// At the end of the text.
    End,
    /// At the `)` that closes it.
    Paren,
    /// At the next backquote.
    Backquote,
}

/// A heredoc whose body has not begun.
struct Heredoc {
    delimiter: Vec<u8>,
    /// `<<-`: the tabs at the start of a line do not count.
    tabs: bool,
    /// Where its operator is.
    at: usize,
}

/// Where the lexer is in a stretch of code.
struct Code {
    until: Until,
    /// A command can begin here, so a reserved word is one.
    command: bool,
    /// A word begins here, so a `#` begins a comment.
    word: bool,
    /// The `(` that are open.
    parens: usize,
    /// After `for`, `select` and `case`: 2 before the word, 1 where `in` can be.
    before_in: u8,
    /// After `function`: the name comes, and a command after it.
    name: bool,
    /// Between `[[` and `]]`.
    condition: bool,
}

struct Sh<'a> {
    l: Lexer<'a>,
    bash: bool,
    heredocs: Vec<Heredoc>,
    /// The `$(` that are open.
    substitutions: usize,
}

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

/// A character that ends a word and is or begins an operator.
fn meta(b: u8) -> bool {
    matches!(b, b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')')
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

impl Sh<'_> {
    /// Code up to its end. At a `)` or a backquote that ends it, the place is before that.
    fn code(&mut self, until: Until) -> Step {
        let mut c = Code {
            until,
            command: true,
            word: true,
            parens: 0,
            before_in: 0,
            name: false,
            condition: false,
        };
        loop {
            let Some(b) = self.l.peek() else {
                return match until {
                    Until::End => Ok(()),
                    _ => Err(Stop::Open(self.l.pos)),
                };
            };
            match b {
                b'\n' => self.line_end(&mut c)?,
                b if blank(b) => {
                    self.l.skip(1);
                    c.word = true;
                }
                b'#' if c.word => self.comment(until),
                b'`' if until == Until::Backquote => return Ok(()),
                b')' if until == Until::Paren && c.parens == 0 => return Ok(()),
                b if meta(b) => self.operator(&mut c)?,
                _ => self.word(&mut c)?,
            }
        }
    }

    fn line_end(&mut self, c: &mut Code) -> Step {
        self.l.skip(1);
        self.l.mark(Kind::Plain);
        c.command = true;
        c.word = true;
        c.before_in = 0;
        self.bodies()
    }

    /// The bodies of the heredocs of the line that ended, each up to its delimiter.
    fn bodies(&mut self) -> Step {
        for h in std::mem::take(&mut self.heredocs) {
            while !self.delimiter_line(&h) {
                if self.l.peek().is_none() {
                    return Err(Stop::Open(h.at));
                }
                self.l.skip_to(|b| b == b'\n');
                self.l.skip(1);
            }
        }
        Ok(())
    }

    /// Whether the line at the place is the delimiter of `h`; then the place is behind it, the
    /// body before it is plain and the delimiter is an operator.
    fn delimiter_line(&mut self, h: &Heredoc) -> bool {
        let rest = self.l.src.get(self.l.pos..).unwrap_or_default();
        let line = rest.split(|b| *b == b'\n').next().unwrap_or_default();
        let tabs = line.iter().take_while(|b| h.tabs && **b == b'\t').count();
        if rest.is_empty() || line.get(tabs..) != Some(&h.delimiter[..]) {
            return false;
        }
        self.l.mark(Kind::Plain);
        self.l.skip(line.len());
        self.l.mark(Kind::Operator);
        self.l.skip(1);
        true
    }

    /// A comment: to the end of the line, and inside backquotes not past the one that closes.
    fn comment(&mut self, until: Until) {
        self.l.mark(Kind::Plain);
        let backquote = until == Until::Backquote;
        self.l.skip_to(|b| b == b'\n' || (backquote && b == b'`'));
        self.l.mark(Kind::Comment);
    }

    fn operator(&mut self, c: &mut Code) -> Step {
        self.l.mark(Kind::Plain);
        c.word = true;
        if self.l.starts(b"<<<") {
            self.l.skip(3);
            self.l.mark(Kind::Operator);
            return Ok(());
        }
        if self.l.starts(b"<<") {
            return self.heredoc();
        }
        if self.l.starts(b"<(") || self.l.starts(b">(") {
            let from = self.l.pos;
            self.l.skip(2);
            self.l.mark(Kind::Operator);
            return self.substitution(from, Kind::Operator);
        }
        let arithmetic = c.command || c.before_in == 2;
        if arithmetic && self.l.starts(b"((") && self.arithmetic(2, Kind::Operator)? {
            c.command = false;
            return Ok(());
        }
        let long = OPERATORS.iter().find(|op| self.l.starts(op));
        let from = self.l.pos;
        self.l.skip(long.map_or(1, |op| op.len()));
        self.l.mark(Kind::Operator);
        match self.l.since(from) {
            b"(" => c.parens += 1,
            b")" => c.parens = c.parens.saturating_sub(1),
            // A redirection is inside a command; every other operator has a command behind it.
            op if op.contains(&b'<') || op.contains(&b'>') => return Ok(()),
            _ => {}
        }
        c.command = true;
        Ok(())
    }

    /// `<<` or `<<-` with its delimiter word; the body begins behind the line's end.
    fn heredoc(&mut self) -> Step {
        let at = self.l.pos;
        let tabs = self.l.starts(b"<<-");
        self.l.skip(if tabs { 3 } else { 2 });
        self.l.skip_to(|b| !blank(b));
        let word = self.l.pos;
        let mut delimiter = Vec::new();
        while let Some(b) = self
            .l
            .peek()
            .filter(|b| !blank(*b) && !meta(*b) && *b != b'\n')
        {
            self.l.skip(1);
            match b {
                b'\'' | b'"' => self.quoted_delimiter(b, &mut delimiter),
                b'\\' => {
                    delimiter.extend(self.l.peek().filter(|b| *b != b'\n'));
                    self.l.skip(1);
                }
                _ => delimiter.push(b),
            }
        }
        if self.l.pos == word {
            return Err(Stop::Here(at));
        }
        self.l.mark(Kind::Operator);
        self.heredocs.push(Heredoc {
            delimiter,
            tabs,
            at,
        });
        Ok(())
    }

    /// The part of a delimiter word between two `quote`.
    fn quoted_delimiter(&mut self, quote: u8, delimiter: &mut Vec<u8>) {
        while let Some(b) = self.l.peek() {
            self.l.skip(1);
            if b == quote {
                return;
            }
            delimiter.push(b);
        }
    }

    /// A word: everything up to a blank, a line end or an operator.
    fn word(&mut self, c: &mut Code) -> Step {
        let start = self.l.pos;
        let mut bare = true;
        while let Some(b) = self.l.peek() {
            if blank(b) || b == b'\n' || meta(b) || (b == b'`' && c.until == Until::Backquote) {
                break;
            }
            bare &= !matches!(b, b'\\' | b'\'' | b'"' | b'$' | b'`');
            self.part(b, Kind::Plain, false)?;
        }
        let word = if bare { self.l.since(start) } else { b"" };
        c.word = false;
        self.l.mark_to(start, Kind::Plain);
        if !self.reserved(word, c) {
            self.l.mark(Kind::Plain);
            self.after_a_word(c);
            return Ok(());
        }
        if word == b"case" && self.substitutions > 0 {
            // Its patterns end in `)`: only a parser knows which `)` closes the substitution.
            return Err(Stop::Here(start));
        }
        self.l.mark(Kind::Keyword);
        self.after_a_reserved_word(word, c);
        Ok(())
    }

    /// One part of a word at the place, which begins with `b`. What is before it is `around`.
    /// `quoted`: inside double quotes, where a single quote is no quote.
    fn part(&mut self, b: u8, around: Kind, quoted: bool) -> Step {
        match b {
            b'\\' => self.l.skip(2),
            b'\'' if !quoted => return self.single(around),
            b'"' => return self.double(around),
            b'$' => return self.dollar(around, quoted),
            b'`' => return self.backquotes(around),
            _ => self.l.skip(1),
        }
        Ok(())
    }

    /// Whether `word`, a word without quotes, is reserved where it stands.
    fn reserved(&self, word: &[u8], c: &Code) -> bool {
        if c.before_in == 1 && word == b"in" {
            return true;
        }
        if c.condition {
            return word == b"]]";
        }
        c.command && (RESERVED.contains(&word) || (self.bash && RESERVED_BASH.contains(&word)))
    }

    fn after_a_word(&mut self, c: &mut Code) {
        c.command = c.name;
        c.name = false;
        c.before_in = c.before_in.saturating_sub(1);
    }

    fn after_a_reserved_word(&mut self, word: &[u8], c: &mut Code) {
        c.command = BEFORE_A_COMMAND.contains(&word);
        c.before_in = match word {
            b"for" | b"select" | b"case" => 2,
            _ => 0,
        };
        c.name = word == b"function";
        c.condition = word == b"[[";
    }

    /// `'...'`: nothing inside it is special.
    fn single(&mut self, around: Kind) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        self.l.skip(1);
        self.l.skip_to(|b| b == b'\'');
        if self.l.peek().is_none() {
            return Err(Stop::Open(from));
        }
        self.l.skip(1);
        self.l.mark(Kind::String);
        Ok(())
    }

    /// `$'...'` of bash: a backslash takes the next character.
    fn ansi(&mut self, from: usize) -> Step {
        self.l.skip(2);
        loop {
            match self.l.peek() {
                None => return Err(Stop::Open(from)),
                Some(b'\\') => self.l.skip(2),
                Some(b'\'') => break,
                Some(_) => self.l.skip(1),
            }
        }
        self.l.skip(1);
        self.l.mark(Kind::String);
        Ok(())
    }

    /// `"..."`: variables and substitutions inside it keep their kind.
    fn double(&mut self, around: Kind) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        self.l.deeper(from)?;
        self.l.skip(1);
        loop {
            match self.l.peek() {
                None => return Err(Stop::Open(from)),
                Some(b'"') => break,
                Some(b) => self
                    .part(b, Kind::String, true)
                    .map_err(|s| s.since(from))?,
            }
        }
        self.l.skip(1);
        self.l.mark(Kind::String);
        self.l.depth -= 1;
        Ok(())
    }

    /// `` `...` ``: code, up to the next backquote without a backslash.
    fn backquotes(&mut self, around: Kind) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        self.l.deeper(from)?;
        self.l.skip(1);
        self.l.mark(Kind::Variable);
        self.code(Until::Backquote).map_err(|s| s.since(from))?;
        self.l.mark(Kind::Plain);
        self.l.skip(1);
        self.l.mark(Kind::Variable);
        self.l.depth -= 1;
        Ok(())
    }

    /// What a `$` begins.
    fn dollar(&mut self, around: Kind, quoted: bool) -> Step {
        self.l.mark(around);
        let from = self.l.pos;
        match self.l.at(1) {
            Some(b'(') if self.l.at(2) == Some(b'(') => {
                if self.arithmetic(3, Kind::Variable)? {
                    return Ok(());
                }
                self.l.skip(2);
                self.l.mark(Kind::Variable);
                self.substitution(from, Kind::Variable)
            }
            Some(b'(') => {
                self.l.skip(2);
                self.l.mark(Kind::Variable);
                self.substitution(from, Kind::Variable)
            }
            Some(b'{') => self.braces(from, quoted),
            Some(b'\'') if self.bash && !quoted => self.ansi(from),
            Some(b) if name_start(b) => {
                self.l.skip(1);
                self.l.skip_to(|b| !(name_start(b) || b.is_ascii_digit()));
                self.l.mark(Kind::Variable);
                Ok(())
            }
            Some(b) if b.is_ascii_digit() || b"@*#?-$!".contains(&b) => {
                self.l.skip(2);
                self.l.mark(Kind::Variable);
                Ok(())
            }
            // A `$` of its own is a character like any other.
            _ => {
                self.l.skip(1);
                Ok(())
            }
        }
    }

    /// Code up to the `)` that closes what began at `from`; the `)` gets `kind`.
    fn substitution(&mut self, from: usize, kind: Kind) -> Step {
        self.l.deeper(from)?;
        self.substitutions += 1;
        let ended = self.code(Until::Paren);
        self.substitutions -= 1;
        ended.map_err(|s| s.since(from))?;
        self.l.mark(Kind::Plain);
        self.l.skip(1);
        self.l.mark(kind);
        self.l.depth -= 1;
        Ok(())
    }

    /// `${...}`, up to its `}`. Inside double quotes a single quote is a quote again for bash,
    /// and a character like any other for `sh`.
    fn braces(&mut self, from: usize, quoted: bool) -> Step {
        let quoted = quoted && !self.bash;
        self.l.deeper(from)?;
        self.l.skip(2);
        loop {
            match self.l.peek() {
                None => return Err(Stop::Open(from)),
                Some(b'}') => break,
                Some(b) => self
                    .part(b, Kind::Variable, quoted)
                    .map_err(|s| s.since(from))?,
            }
        }
        self.l.skip(1);
        self.l.mark(Kind::Variable);
        self.l.depth -= 1;
        Ok(())
    }

    /// An arithmetic expression whose opener of `open` bytes is at the place: `$((` or `((`.
    /// False, with nothing read, when its last `)` is not followed by another one: then the
    /// opener is that of a substitution or of two subshells.
    fn arithmetic(&mut self, open: usize, kind: Kind) -> Result<bool, Stop> {
        let saved = self.l.save();
        let from = self.l.pos;
        self.l.deeper(from)?;
        self.l.skip(open);
        self.l.mark(kind);
        let mut parens = 0usize;
        loop {
            let Some(b) = self.l.peek() else {
                return Err(Stop::Open(from));
            };
            match b {
                b'(' => parens += 1,
                b')' if parens == 0 => break,
                b')' => parens -= 1,
                _ => {}
            }
            self.part(b, Kind::Plain, false)
                .map_err(|s| s.since(from))?;
        }
        self.l.depth -= 1;
        if self.l.at(1) != Some(b')') {
            self.l.restore(&saved);
            return Ok(false);
        }
        self.l.mark(Kind::Plain);
        self.l.skip(2);
        self.l.mark(kind);
        Ok(true)
    }
}
