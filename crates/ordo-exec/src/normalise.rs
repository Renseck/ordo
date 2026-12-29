//! The normaliser (spec section 9.3): stored bytes in, lines of text out. Version 2 reads the stream
//! of a pseudo-terminal as the rows of a terminal ([`crate::terminal`]) and a pipe as version 1 did.
//! Version 1, which stays for the records that have it, read both like this:
//!
//! 1. UTF-8, lossy; replacement characters counted.
//! 2. ECMA-48 sequences stripped: CSI, OSC, other two-byte `ESC x`, and C1 equivalents.
//! 3. CRLF becomes LF.
//! 4. Within a line, bare CR returns to column 0 and later characters overwrite; BS moves one
//!    column left.
//!
//! There cursor addressing across lines is not resolved.

use ordo_model::record::Io;

use crate::terminal;
pub use crate::terminal::Unresolved;

/// The normaliser version recorded with every gate evaluation.
pub const VERSION: u32 = 2;

/// How a stream becomes lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// Line by line, without the escape sequences: a pipe, and everything in version 1.
    Text,
    /// As the rows of a terminal: a pseudo-terminal since version 2.
    Terminal,
}

impl Reading {
    /// The reading of a step that runs now.
    pub fn of(io: Io) -> Reading {
        match io {
            Io::Pipe => Reading::Text,
            Io::Conpty | Io::UnixPty => Reading::Terminal,
        }
    }

    /// The reading of a stored stream: what its record says, and for one without a record whether
    /// its index has the tag of a pseudo-terminal. A version that this ordo does not know is read
    /// with the newest one.
    pub fn stored(version: Option<u32>, io: Option<Io>, tagged_pty: bool) -> Reading {
        match (version, io) {
            (Some(1), _) => Reading::Text,
            (Some(_), Some(io)) => Reading::of(io),
            _ if tagged_pty => Reading::Terminal,
            _ => Reading::Text,
        }
    }
}

/// Reads `bytes` as `reading` says.
pub fn read(bytes: &[u8], reading: Reading) -> Normalised {
    if reading == Reading::Text {
        return normalise(bytes);
    }
    let read = terminal::read(bytes, terminal::SIZE);
    Normalised {
        lines: read.lines,
        lossy: read.lossy,
        unresolved: read.unresolved,
    }
}

/// Normalised text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Normalised {
    /// The lines, without their LF.
    pub lines: Vec<String>,
    /// Replacement characters inserted by lossy decoding.
    pub lossy: u64,
    /// What a pseudo-terminal's stream did that is not followed: the lines may differ from what it
    /// showed.
    pub unresolved: Option<Unresolved>,
}

/// Normalises `bytes` line by line, as version 1 did for every stream and as a pipe is still read.
pub fn normalise(bytes: &[u8]) -> Normalised {
    let (text, lossy) = decode(bytes);
    let stripped = strip_escapes(&text);
    let unified = stripped.replace("\r\n", "\n");
    let mut lines: Vec<String> = unified.split('\n').map(overwrite).collect();
    if unified.ends_with('\n') || unified.is_empty() {
        lines.pop();
    }
    Normalised {
        lines,
        lossy,
        unresolved: None,
    }
}

/// What [`normalise_line`] gives, each character with the place of the byte that it begins at.
pub(crate) fn normalise_traced(bytes: &[u8]) -> Vec<(char, usize)> {
    let mut chars = Vec::with_capacity(bytes.len());
    let mut at = 0;
    for chunk in bytes.utf8_chunks() {
        chars.extend(chunk.valid().char_indices().map(|(i, c)| (c, at + i)));
        at += chunk.valid().len();
        if !chunk.invalid().is_empty() {
            chars.push(('\u{FFFD}', at));
            at += chunk.invalid().len();
        }
    }
    let mut kept: Vec<(char, usize)> = Vec::with_capacity(chars.len());
    strip(chars.into_iter(), |c, at| {
        if c == '\n' && kept.last().is_some_and(|(c, _)| *c == '\r') {
            kept.pop();
        }
        kept.push((c, at));
    });
    let mut out = Vec::with_capacity(kept.len());
    for line in kept.split_inclusive(|(c, _)| *c == '\n') {
        let (end, line) = match line.split_last() {
            Some((end, line)) if end.0 == '\n' => (Some(*end), line),
            _ => (None, line),
        };
        out.extend(overwrite_cells(line.iter().copied()));
        out.extend(end);
    }
    out
}

/// One line normalised the same way (used by redaction on a raw line).
pub fn normalise_line(bytes: &[u8]) -> String {
    let (text, _) = decode(bytes);
    let stripped = strip_escapes(&text);
    let unified = stripped.replace("\r\n", "\n");
    unified
        .split('\n')
        .map(overwrite)
        .collect::<Vec<_>>()
        .join("\n")
}

fn decode(bytes: &[u8]) -> (String, u64) {
    let mut text = String::with_capacity(bytes.len());
    let mut lossy = 0u64;
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            text.push('\u{FFFD}');
            lossy += 1;
        }
    }
    (text, lossy)
}

/// Removes CSI (`ESC [` or U+009B, up to a final byte 0x40-0x7E), OSC (`ESC ]` or U+009D, up to
/// BEL, `ESC \` or U+009C), other two-character `ESC x`, and the remaining C1 controls.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    strip(text.chars().map(|c| (c, ())), |c, ()| out.push(c));
    out
}

/// Gives `keep` the characters that are in no sequence, each with what came with it.
fn strip<T>(chars: impl Iterator<Item = (char, T)>, mut keep: impl FnMut(char, T)) {
    let mut chars = chars.peekable();
    while let Some((c, with)) = chars.next() {
        let kind = match c {
            '\u{1b}' => match chars.next().map(|(c, _)| c) {
                Some('[') => Seq::Csi,
                Some(']') => Seq::Osc,
                Some(_) | None => continue,
            },
            '\u{9b}' => Seq::Csi,
            '\u{9d}' => Seq::Osc,
            '\u{80}'..='\u{9f}' => continue,
            _ => {
                keep(c, with);
                continue;
            }
        };
        match kind {
            Seq::Csi => {
                for (d, _) in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&d) {
                        break;
                    }
                }
            }
            Seq::Osc => {
                while let Some((d, _)) = chars.next() {
                    if d == '\u{7}' || d == '\u{9c}' {
                        break;
                    }
                    if d == '\u{1b}' && chars.peek().is_some_and(|(c, _)| *c == '\\') {
                        chars.next();
                        break;
                    }
                }
            }
        }
    }
}

enum Seq {
    Csi,
    Osc,
}

/// Terminal overwrite semantics within one line: CR returns to column 0, BS moves one column
/// left, other characters write at the column and advance.
fn overwrite(line: &str) -> String {
    let cells = overwrite_cells(line.chars().map(|c| (c, ())));
    cells.into_iter().map(|(c, ())| c).collect()
}

/// The same for characters that each come with something.
fn overwrite_cells<T>(line: impl Iterator<Item = (char, T)>) -> Vec<(char, T)> {
    let mut cells: Vec<(char, T)> = Vec::with_capacity(line.size_hint().0);
    let mut col = 0usize;
    for (c, with) in line {
        match c {
            '\r' => col = 0,
            '\u{8}' => col = col.saturating_sub(1),
            _ => {
                if col < cells.len() {
                    cells[col] = (c, with);
                } else {
                    cells.push((c, with));
                }
                col += 1;
            }
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn lines(bytes: &[u8]) -> Vec<String> {
        normalise(bytes).lines
    }

    #[test]
    fn the_four_steps_apply_in_order() {
        let cases: &[(&[u8], &[&str])] = &[
            (b"plain\nlines\n", &["plain", "lines"]),
            (b"no final newline", &["no final newline"]),
            (b"crlf\r\nend\r\n", &["crlf", "end"]),
            (b"\x1b[1;31mred\x1b[0m text\n", &["red text"]),
            (b"\x1b]0;title\x07after\n", &["after"]),
            (b"\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\n", &["link"]),
            (b"\x1b=keep\n", &["keep"]),
            ("\u{9b}2Kc1\u{85}x\n".as_bytes(), &["c1x"]),
            (b"10%\r50%\r100%\n", &["100%"]),
            (b"abc\rX\n", &["Xbc"]),
            (b"ab\x08\x08XY\n", &["XY"]),
            (b"\x08\x08a\n", &["a"]),
            (b"", &[]),
            (b"\n\n", &["", ""]),
        ];
        for (input, want) in cases {
            assert_eq!(lines(input), *want, "{input:?}");
        }
    }

    #[test]
    fn invalid_utf8_is_replaced_and_counted() {
        let n = normalise(b"a\xffb\xc3\n");
        assert_eq!(n.lines, ["a\u{FFFD}b\u{FFFD}"]);
        assert_eq!(n.lossy, 2);
    }

    #[test]
    fn a_gate_line_hidden_behind_colour_and_a_progress_bar_is_recovered() {
        let raw = b"\x1b[32m::gate n x=1\x1b[0m\r\n50%\r::info n y=2\n";
        assert_eq!(lines(raw), ["::gate n x=1", "::info n y=2"]);
    }

    #[test]
    fn a_stored_stream_is_read_as_its_record_says() {
        use Reading::{Terminal, Text};
        for (version, io, tagged, want) in [
            (Some(1), Some(Io::Conpty), true, Text),
            (Some(1), Some(Io::Pipe), false, Text),
            (Some(2), Some(Io::Conpty), true, Terminal),
            (Some(2), Some(Io::UnixPty), true, Terminal),
            (Some(2), Some(Io::Pipe), false, Text),
            (Some(3), Some(Io::Conpty), true, Terminal),
            (None, None, true, Terminal),
            (None, None, false, Text),
        ] {
            assert_eq!(
                Reading::stored(version, io, tagged),
                want,
                "{version:?} {io:?}"
            );
        }
        let raw = b"a\x1b[3;1Hb\r\n";
        assert_eq!(read(raw, Text).lines, ["ab"]);
        assert_eq!(read(raw, Terminal).lines, ["a", "", "b"]);
    }

    #[test]
    fn version_1_does_not_resolve_cursor_movement_across_lines() {
        let raw = b"::gate n x=1\n\x1b[1A::gate n x=2\n";
        assert_eq!(lines(raw), ["::gate n x=1", "::gate n x=2"]);
    }

    const PIECES: &[&[u8]] = &[
        b"ab",
        b" ",
        b"\r",
        b"\n",
        b"\r\n",
        b"\x08",
        b"\x1b[31m",
        b"\x1b]0;t\x07",
        b"\x1b]t\x1b\\",
        b"\x1b",
        b"\x1b[",
        b"\xff",
        b"\xc3",
        "\u{e9}".as_bytes(),
        "\u{9b}".as_bytes(),
        "\u{85}".as_bytes(),
        "\u{20ac}".as_bytes(),
    ];

    proptest! {
        /// The traced form is the same text, and each character is the one at its place.
        #[test]
        fn the_traced_line_is_the_normalised_line(
            pieces in proptest::collection::vec(
                proptest::sample::select(PIECES),
                0..30,
            ),
        ) {
            let raw = pieces.concat();
            let traced = normalise_traced(&raw);
            let text: String = traced.iter().map(|(c, _)| *c).collect();
            prop_assert_eq!(text, normalise_line(&raw));
            for (c, at) in traced {
                let is = String::from_utf8_lossy(&raw[at..]).chars().next();
                prop_assert_eq!(is, Some(c));
            }
        }
    }
}
