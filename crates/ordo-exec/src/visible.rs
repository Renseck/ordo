//! Untrusted text on a terminal (D110, spec 9.2): every control and invisible character is
//! shown as a visible escape, never written, so agent-written or step-produced text cannot move
//! the cursor, set the clipboard, hide or reorder what the human reads. Nothing is dropped.
//! Hashes are computed over the text itself, never over what these functions return.

use std::fmt::Write;

/// Columns between tab stops.
const TAB: usize = 8;

/// The longest SGR sequence the live echo waits for; a longer one is shown, not passed.
const MAX_SGR: usize = 64;

/// The style reset the operator client writes after text that may have set a style.
pub const RESET: &str = "\x1b[0m";

/// Whether `c` is shown as an escape: a control, or a character that is invisible or changes
/// the order of the characters around it.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}')
}

fn escape(out: &mut String, c: char) {
    let _ = match c {
        '\n' => write!(out, "\\n"),
        '\r' => write!(out, "\\r"),
        c if c.is_ascii() => write!(out, "\\x{:02x}", u32::from(c)),
        c => write!(out, "\\u{{{:x}}}", u32::from(c)),
    };
}

/// Appends `c`, visible, at column `col`; returns the column after it.
pub(crate) fn put(out: &mut String, c: char, col: usize) -> usize {
    if c == '\t' {
        let n = TAB - col % TAB;
        out.extend(std::iter::repeat_n(' ', n));
        return col + n;
    }
    if !hidden(c) {
        out.push(c);
        return col + 1;
    }
    let before = out.len();
    escape(out, c);
    col + out.len() - before
}

/// A text of one or more lines: `\n` is line structure and stays.
pub fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0;
    for c in s.chars() {
        if c == '\n' {
            out.push(c);
            col = 0;
            continue;
        }
        col = put(&mut out, c, col);
    }
    out
}

/// Bytes of one or more lines as [`text`] shows them; a byte that is no UTF-8 is shown as
/// `\xNN`, so what is not text can be read too.
pub fn bytes(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    for (n, line) in b.split(|b| *b == b'\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        let mut col = 0;
        for chunk in line.utf8_chunks() {
            for c in chunk.valid().chars() {
                col = put(&mut out, c, col);
            }
            for b in chunk.invalid() {
                let _ = write!(out, "\\x{b:02x}");
                col += 4;
            }
        }
    }
    out
}

/// A one-line field (a title, a note, a name): `\n` is shown as `\n`, so the field cannot draw
/// a line of its own.
pub fn field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0;
    for c in s.chars() {
        col = put(&mut out, c, col);
    }
    out
}

/// JSON that a terminal can show: every character that [`text`] would escape is written as a `\uXXXX`
/// of JSON, so a reader gets the same value. A `\n` between two values stays.
pub fn json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '\n' || !hidden(c) {
            out.push(c);
            continue;
        }
        for unit in c.encode_utf16(&mut [0; 2]) {
            let _ = write!(out, "\\u{unit:04x}");
        }
    }
    out
}

/// The live echo of one stream of a pipe step in line mode: SGR sequences (`ESC [` digits, `;`
/// and `:`, then `m`) pass, `\n` and `\r\n` are line ends, everything else is as in [`text`]. A
/// sequence, a `\r` or a UTF-8 character at the end of a chunk is held until the next chunk
/// decides it.
#[derive(Debug, Default)]
pub struct LiveEcho {
    held: Vec<u8>,
    col: usize,
    styled: bool,
}

/// What the bytes at the front of the held text are.
enum Front {
    /// Not decided yet: more bytes are needed.
    More,
    /// An SGR sequence of this length.
    Sgr(usize),
    /// `\r\n`.
    LineEnd,
    /// This character, of this many bytes.
    Char(char, usize),
}

fn front(b: &[u8], last: bool) -> Front {
    match b[0] {
        0x1b => sgr(b, last),
        b'\r' if b.len() == 1 && !last => Front::More,
        b'\r' if b.get(1) == Some(&b'\n') => Front::LineEnd,
        first if first < 0x80 => Front::Char(char::from(first), 1),
        _ => utf8(b, last),
    }
}

/// An SGR sequence, or the ESC alone as a character to show.
fn sgr(b: &[u8], last: bool) -> Front {
    let esc = Front::Char('\u{1b}', 1);
    let more = || {
        if last {
            Front::Char('\u{1b}', 1)
        } else {
            Front::More
        }
    };
    match b.get(1) {
        None => return more(),
        Some(b'[') => {}
        Some(_) => return esc,
    }
    let params = b[2..]
        .iter()
        .take_while(|c| matches!(c, b'0'..=b'9' | b';' | b':'))
        .count();
    let len = params + 3;
    if len > MAX_SGR {
        return esc;
    }
    match b.get(2 + params) {
        None => more(),
        Some(b'm') => Front::Sgr(len),
        Some(_) => esc,
    }
}

fn utf8(b: &[u8], last: bool) -> Front {
    let head = &b[..b.len().min(4)];
    let (valid, bad) = match std::str::from_utf8(head) {
        Ok(s) => (s, None),
        Err(e) => (
            std::str::from_utf8(&head[..e.valid_up_to()]).unwrap_or_default(),
            Some(e.error_len()),
        ),
    };
    if let Some(c) = valid.chars().next() {
        return Front::Char(c, c.len_utf8());
    }
    match bad.flatten() {
        None if !last => Front::More,
        n => Front::Char(char::REPLACEMENT_CHARACTER, n.unwrap_or(head.len())),
    }
}

impl LiveEcho {
    /// Takes a chunk and returns what goes to the terminal now.
    pub fn push(&mut self, chunk: &[u8]) -> String {
        self.held.extend_from_slice(chunk);
        self.drain(false)
    }

    /// The end of the stream: what was held, shown.
    pub fn finish(&mut self) -> String {
        self.drain(true)
    }

    /// Whether a style may be set since the last reset; clears it. The caller writes
    /// [`RESET`].
    pub fn take_styled(&mut self) -> bool {
        std::mem::take(&mut self.styled)
    }

    fn drain(&mut self, last: bool) -> String {
        let held = std::mem::take(&mut self.held);
        let mut out = String::with_capacity(held.len());
        let mut at = 0;
        while at < held.len() {
            at += match front(&held[at..], last) {
                Front::More => break,
                Front::Sgr(n) => {
                    let seq = String::from_utf8_lossy(&held[at..at + n]);
                    self.styled = !matches!(&*seq, "\x1b[m" | RESET);
                    out.push_str(&seq);
                    n
                }
                Front::LineEnd => {
                    out.push_str("\r\n");
                    self.col = 0;
                    2
                }
                Front::Char('\n', n) => {
                    out.push('\n');
                    self.col = 0;
                    n
                }
                Front::Char(c, n) => {
                    self.col = put(&mut out, c, self.col);
                    n
                }
            };
        }
        self.held = held[at..].to_vec();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_that_are_no_utf8_are_shown_as_such() {
        assert_eq!(bytes(b"a\xff\tb\n\x1b\xc3"), "a\\xff   b\n\\x1b\\xc3");
        let same = "h\u{e9}\t\u{202e}x\r\n\n";
        assert_eq!(bytes(same.as_bytes()), text(same));
    }

    #[test]
    fn controls_and_invisible_characters_are_shown_and_nothing_is_dropped_d110() {
        let cases = [
            ("plain é ▷ text", "plain é ▷ text"),
            ("\x1b[2J", "\\x1b[2J"),
            ("\x1b]52;c;eA==\x07", "\\x1b]52;c;eA==\\x07"),
            ("\x00\x08\x7f", "\\x00\\x08\\x7f"),
            ("\u{9b}2J\u{9d}", "\\u{9b}2J\\u{9d}"),
            (
                "a\u{202e}b\u{2066}c\u{61c}",
                "a\\u{202e}b\\u{2066}c\\u{61c}",
            ),
            (
                "\u{200b}\u{200d}\u{200e}\u{200f}",
                "\\u{200b}\\u{200d}\\u{200e}\\u{200f}",
            ),
            ("\u{ad}\u{2060}\u{feff}", "\\u{ad}\\u{2060}\\u{feff}"),
            ("\u{2028}\u{2029}", "\\u{2028}\\u{2029}"),
            ("\u{e0001}\u{e007f}", "\\u{e0001}\\u{e007f}"),
            ("a\tb\n\tc", "a       b\n        c"),
            ("a\r\nb\rc", "a\\r\nb\\rc"),
        ];
        for (input, want) in cases {
            assert_eq!(text(input), want, "{input:?}");
        }
        assert_eq!(field("a\nb\r\n"), "a\\nb\\r\\n");
    }

    /// The echo of `bytes`, whole and split at every position: always the same.
    fn echo(bytes: &[u8]) -> String {
        let run = |parts: &[&[u8]]| {
            let mut e = LiveEcho::default();
            let mut out: String = parts.iter().map(|p| e.push(p)).collect();
            out.push_str(&e.finish());
            out
        };
        let whole = run(&[bytes]);
        for i in 0..=bytes.len() {
            assert_eq!(run(&[&bytes[..i], &bytes[i..]]), whole, "split at {i}");
        }
        let single: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(run(&single), whole, "byte by byte");
        whole
    }

    #[test]
    fn the_live_echo_passes_sgr_only_and_keeps_its_state_across_chunks_d110() {
        let cases: &[(&[u8], &str)] = &[
            (b"\x1b[1;31mred\x1b[0m\n", "\x1b[1;31mred\x1b[0m\n"),
            (b"\x1b[38:2::1:2:3mx", "\x1b[38:2::1:2:3mx"),
            (b"\x1b[2K\x1b[1A", "\\x1b[2K\\x1b[1A"),
            (b"\x1b[>4;1m\x1b[?1m", "\\x1b[>4;1m\\x1b[?1m"),
            (b"\x1b]0;t\x07", "\\x1b]0;t\\x07"),
            (b"\x1b\x1b[m", "\\x1b\x1b[m"),
            (b"a\r\nb\rc\r", "a\r\nb\\rc\\r"),
            ("é\u{202e}▷\t|".as_bytes(), "é\\u{202e}▷      |"),
            (b"a\xffb\xe2\x96", "a\u{fffd}b\u{fffd}"),
            (b"\x1b[3", "\\x1b[3"),
        ];
        for (input, want) in cases {
            assert_eq!(echo(input), *want, "{input:?}");
        }
    }

    #[test]
    fn a_sequence_that_never_ends_is_shown_not_held_forever_d110() {
        let mut e = LiveEcho::default();
        let long = [b"\x1b[".as_slice(), &[b'1'; 200]].concat();
        let shown = e.push(&long);
        assert!(shown.starts_with("\\x1b[111"), "{shown}");
        assert_eq!(e.finish(), "");
    }

    #[test]
    fn a_style_is_known_until_it_is_reset_d110() {
        let mut e = LiveEcho::default();
        e.push(b"\x1b[31mred");
        assert!(e.take_styled());
        assert!(!e.take_styled());
        e.push(b"\x1b[31mred\x1b[0m");
        assert!(!e.take_styled());
    }
}
