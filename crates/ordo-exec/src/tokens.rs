//! The bytes of a pseudo-terminal, cut into what a terminal does with them (spec section 9.3): text,
//! line ends, movements, clears, sequences that change nothing a reader sees, and the rest, which
//! is unresolved. A chunk may end anywhere.

/// One thing that the terminal does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// A character is drawn. `lossy`: it stands for bytes that are no UTF-8.
    Char {
        /// The character.
        c: char,
        /// Whether it replaces invalid bytes.
        lossy: bool,
    },
    /// One row down in the same column (LF, VT, FF).
    Down,
    /// To column 1 (CR).
    Return,
    /// Columns to the right, or to the left when negative (CUF, CUB, BS).
    Columns(i64),
    /// Rows down, or up when negative, in the same column (CUU, CUD, VPR).
    Rows(i64),
    /// Rows down, or up when negative, to column 1 (CNL, CPL).
    Lines(i64),
    /// To a column of the row, from 0 (CHA, HPA).
    Column(usize),
    /// To a row of the window, from 0, in the same column (VPA).
    Row(usize),
    /// To a row and a column of the window, from 0 (CUP, HVP).
    To(usize, usize),
    /// Clears cells of the row from the cursor on (ECH).
    Erase(usize),
    /// Clears a part of the row (EL).
    ClearRow(Part),
    /// Clears a part of the window (ED).
    ClearWindow(Part),
    /// Clears what scrolled out of the window (ED 3).
    ClearHistory,
    /// Moves and changes nothing.
    Quiet,
    /// Text in a control string, such as a window title. A terminal does not draw it.
    Body,
    /// Not followed: what the rows show after it is not known.
    Unknown(&'static str),
}

/// Which part a clear is about, seen from the cursor. The cursor's cell belongs to each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// To the end.
    After,
    /// From the start.
    Before,
    /// Everything.
    All,
}

/// The longest control sequence that is read as one.
const SEQUENCE_LIMIT: usize = 256;

const UNKNOWN: &str = "a sequence that ordo does not follow";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    /// After ESC, and its intermediate characters.
    Escape,
    /// After `ESC [`.
    Csi,
    /// In a control string; `end` after an ESC in it, which may begin its end.
    String { end: bool },
}

/// Cuts the stream into [`Op`]s.
#[derive(Debug, Default)]
pub(crate) struct Tokens {
    /// Bytes that are not decoded yet: the start of a character.
    bytes: Vec<u8>,
    state: State,
    /// The characters of the sequence so far, without its introducer.
    sequence: String,
    /// Its length in bytes, introducer included.
    length: usize,
}

impl Tokens {
    /// Takes `chunk` and gives each operation with the number of bytes it took, in order.
    pub(crate) fn push(&mut self, chunk: &[u8], out: &mut dyn FnMut(Op, usize)) {
        self.bytes.extend_from_slice(chunk);
        let bytes = std::mem::take(&mut self.bytes);
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let (valid, bad) = match std::str::from_utf8(rest) {
                Ok(text) => (text, Some(0)),
                Err(e) => {
                    let (valid, _) = rest.split_at(e.valid_up_to());
                    (
                        std::str::from_utf8(valid).unwrap_or_default(),
                        e.error_len(),
                    )
                }
            };
            for c in valid.chars() {
                self.char(c, c.len_utf8(), false, out);
            }
            rest = &rest[valid.len()..];
            let Some(bad) = bad else {
                break;
            };
            if bad > 0 {
                self.char(char::REPLACEMENT_CHARACTER, bad, true, out);
                rest = &rest[bad..];
            }
        }
        self.bytes = rest.to_vec();
    }

    /// The end of the stream: the start of a character is an invalid one, and a sequence that is not
    /// complete does nothing. A control string without its end hid what came after its start.
    pub(crate) fn finish(&mut self, out: &mut dyn FnMut(Op, usize)) {
        let rest = std::mem::take(&mut self.bytes);
        if !rest.is_empty() {
            self.char(char::REPLACEMENT_CHARACTER, rest.len(), true, out);
        }
        let hidden = matches!(self.state, State::String { .. });
        if hidden || self.length > 0 {
            self.end(
                match hidden {
                    true => Op::Unknown("a control string without its end"),
                    false => Op::Quiet,
                },
                out,
            );
        }
    }

    fn end(&mut self, op: Op, out: &mut dyn FnMut(Op, usize)) {
        self.sequence.clear();
        self.state = State::Ground;
        out(op, std::mem::take(&mut self.length));
    }

    fn char(&mut self, c: char, len: usize, lossy: bool, out: &mut dyn FnMut(Op, usize)) {
        match self.state {
            State::Ground => self.ground(c, len, lossy, out),
            State::Escape => self.escape(c, len, lossy, out),
            State::Csi => self.csi(c, len, lossy, out),
            State::String { end } => self.string(c, len, end, out),
        }
    }

    fn begin(&mut self, state: State, len: usize) {
        self.state = state;
        self.length += len;
    }

    fn ground(&mut self, c: char, len: usize, lossy: bool, out: &mut dyn FnMut(Op, usize)) {
        let op = match c {
            '\u{1b}' => return self.begin(State::Escape, len),
            '\u{9b}' => return self.begin(State::Csi, len),
            '\u{9d}' => {
                self.state = State::String { end: false };
                Op::Quiet
            }
            '\u{9c}' => Op::Quiet,
            '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => {
                self.state = State::String { end: false };
                Op::Unknown(UNKNOWN)
            }
            '\u{80}'..='\u{9f}' => Op::Unknown(UNKNOWN),
            '\n' | '\u{b}' | '\u{c}' => Op::Down,
            '\r' => Op::Return,
            '\u{8}' => Op::Columns(-1),
            _ => Op::Char { c, lossy },
        };
        out(op, len);
    }

    /// Ends the sequence as an unknown one and reads `c` as if it stood alone.
    fn broken(&mut self, c: char, len: usize, lossy: bool, out: &mut dyn FnMut(Op, usize)) {
        self.end(Op::Unknown(UNKNOWN), out);
        self.ground(c, len, lossy, out);
    }

    fn escape(&mut self, c: char, len: usize, lossy: bool, out: &mut dyn FnMut(Op, usize)) {
        if !(' '..='~').contains(&c) || self.length > SEQUENCE_LIMIT {
            return self.broken(c, len, lossy, out);
        }
        self.length += len;
        if (' '..='/').contains(&c) {
            self.sequence.push(c);
            return;
        }
        if self.sequence.is_empty() && c == '[' {
            self.state = State::Csi;
            return;
        }
        let op = match (self.sequence.as_str(), c) {
            // The charset selections, three bytes.
            ("(" | ")" | "*" | "+" | "-" | "." | "/" | "%", _) => Op::Quiet,
            ("", '=' | '>' | '\\') => Op::Quiet,
            ("", ']') => {
                self.end(Op::Quiet, out);
                self.state = State::String { end: false };
                return;
            }
            ("", 'P' | 'X' | '^' | '_') => {
                self.end(Op::Unknown(UNKNOWN), out);
                self.state = State::String { end: false };
                return;
            }
            ("", '7' | '8') => Op::Unknown("a saved cursor"),
            ("", 'M') => Op::Unknown("a reverse line feed"),
            ("", 'c') => Op::Unknown("a reset"),
            _ => Op::Unknown(UNKNOWN),
        };
        self.end(op, out);
    }

    fn csi(&mut self, c: char, len: usize, lossy: bool, out: &mut dyn FnMut(Op, usize)) {
        if !(' '..='~').contains(&c) || self.length > SEQUENCE_LIMIT {
            return self.broken(c, len, lossy, out);
        }
        self.length += len;
        if (' '..='?').contains(&c) {
            self.sequence.push(c);
            return;
        }
        let op = sequence(&self.sequence, c);
        self.end(op, out);
    }

    fn string(&mut self, c: char, len: usize, end: bool, out: &mut dyn FnMut(Op, usize)) {
        if end && c != '\\' {
            // The ESC did not end it. It is a part of the string.
            out(Op::Body, std::mem::take(&mut self.length));
        }
        match c {
            '\u{1b}' => self.begin(State::String { end: true }, len),
            '\\' if end => {
                self.length += len;
                self.end(Op::Quiet, out);
            }
            '\u{7}' | '\u{9c}' => {
                self.length += len;
                self.end(Op::Quiet, out);
            }
            // CAN and SUB break it off, and a terminal draws what follows.
            '\u{18}' | '\u{1a}' => {
                self.length += len;
                self.end(Op::Unknown(UNKNOWN), out);
            }
            _ => {
                self.state = State::String { end: false };
                out(Op::Body, len);
            }
        }
    }
}

/// What `ESC [ <parameters> <last>` does.
fn sequence(parameters: &str, last: char) -> Op {
    if parameters.starts_with(['<', '=', '>', '?'])
        || parameters.contains([
            ' ', '!', '"', '$', '\'', '*', '+', ',', '-', '.', '/', '#', '%', '&', '(', ')',
        ])
    {
        return private(parameters, last);
    }
    if last == 'm' {
        return Op::Quiet;
    }
    let mut numbers = Vec::new();
    for p in parameters.split(';') {
        match p {
            "" => numbers.push(0),
            _ => match p.parse::<u32>() {
                Ok(n) => numbers.push(n as usize),
                Err(_) => return Op::Unknown(UNKNOWN),
            },
        }
    }
    let first = numbers.first().copied().unwrap_or(0);
    let count = first.max(1);
    let by = i64::try_from(count).unwrap_or(i64::MAX);
    let part = match first {
        0 => Part::After,
        1 => Part::Before,
        _ => Part::All,
    };
    match last {
        'A' => Op::Rows(-by),
        'B' | 'e' => Op::Rows(by),
        'C' | 'a' => Op::Columns(by),
        'D' => Op::Columns(-by),
        'E' => Op::Lines(by),
        'F' => Op::Lines(-by),
        'G' | '`' => Op::Column(count - 1),
        'd' => Op::Row(count - 1),
        'H' | 'f' => Op::To(count - 1, numbers.get(1).map_or(0, |c| c.max(&1) - 1)),
        'X' => Op::Erase(count),
        'K' if first <= 2 => Op::ClearRow(part),
        'J' if first <= 2 => Op::ClearWindow(part),
        'J' if first == 3 => Op::ClearHistory,
        // Queries: the cursor, the status, the attributes, the size.
        'n' | 'c' => Op::Quiet,
        't' if matches!(first, 11 | 13..=16 | 18..=23) => Op::Quiet,
        // The defaults: replace, not insert; LF is no CR LF.
        'l' if numbers.iter().all(|n| matches!(n, 4 | 20)) => Op::Quiet,
        '@' | 'P' | 'L' | 'M' => Op::Unknown("an insert or a delete"),
        'r' => Op::Unknown("a scroll region"),
        'S' | 'T' => Op::Unknown("a scroll"),
        's' | 'u' => Op::Unknown("a saved cursor"),
        _ => Op::Unknown(UNKNOWN),
    }
}

/// The modes that move no cursor and change no cell, whether set or reset: cursor keys, reverse
/// video, repeat, the cursor's blink and its visibility, keypad, mouse, focus, scrolling with the
/// wheel, Meta, bracketed paste, synchronised drawing and ConPTY's own input mode.
fn harmless(mode: &str) -> bool {
    matches!(
        mode,
        "1" | "5" | "8" | "9" | "12" | "25" | "66" | "2004" | "2026" | "9001"
    ) || matches!(mode.parse(), Ok(1000..=1007u32 | 1015 | 1016 | 1034))
}

/// A sequence with a private marker or an intermediate character.
fn private(parameters: &str, last: char) -> Op {
    let quiet = match (parameters.chars().next(), last) {
        (Some('?'), 'h' | 'l') => {
            let modes = &parameters[1..];
            if modes
                .split(';')
                .any(|m| matches!(m, "47" | "1047" | "1049"))
            {
                return Op::Unknown("the alternate screen");
            }
            let set = last == 'h';
            modes.split(';').all(|m| harmless(m) || (m == "7" && set))
        }
        // Queries, the keyboard's protocol, the cursor's form.
        (Some('?' | '>' | '='), 'n' | 'c' | 'm' | 'u' | 'q') | (Some('<'), 'u') => {
            !parameters.contains(' ')
        }
        _ => {
            let numbers = parameters
                .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '?' | ';'));
            matches!((numbers, last), (" ", 'q') | ("$", 'p'))
        }
    };
    match quiet {
        true => Op::Quiet,
        false => Op::Unknown(UNKNOWN),
    }
}
