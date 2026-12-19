//! The normaliser, version 1 (spec section 9.3): stored bytes in, lines of text out.
//!
//! 1. UTF-8, lossy; replacement characters counted.
//! 2. ECMA-48 sequences stripped: CSI, OSC, other two-byte `ESC x`, and C1 equivalents.
//! 3. CRLF becomes LF.
//! 4. Within a line, bare CR returns to column 0 and later characters overwrite; BS moves one
//!    column left.
//!
//! Cursor addressing across lines is not resolved.

/// The normaliser version recorded with every gate evaluation.
pub const VERSION: u32 = 1;

/// Normalised text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Normalised {
    /// The lines, without their LF.
    pub lines: Vec<String>,
    /// Replacement characters inserted by lossy decoding.
    pub lossy: u64,
}

/// Normalises `bytes`.
pub fn normalise(bytes: &[u8]) -> Normalised {
    let (text, lossy) = decode(bytes);
    let stripped = strip_escapes(&text);
    let unified = stripped.replace("\r\n", "\n");
    let mut lines: Vec<String> = unified.split('\n').map(overwrite).collect();
    if unified.ends_with('\n') || unified.is_empty() {
        lines.pop();
    }
    Normalised { lines, lossy }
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
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let kind = match c {
            '\u{1b}' => match chars.next() {
                Some('[') => Seq::Csi,
                Some(']') => Seq::Osc,
                Some(_) | None => continue,
            },
            '\u{9b}' => Seq::Csi,
            '\u{9d}' => Seq::Osc,
            '\u{80}'..='\u{9f}' => continue,
            _ => {
                out.push(c);
                continue;
            }
        };
        match kind {
            Seq::Csi => {
                for d in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&d) {
                        break;
                    }
                }
            }
            Seq::Osc => {
                while let Some(d) = chars.next() {
                    if d == '\u{7}' || d == '\u{9c}' {
                        break;
                    }
                    if d == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
        }
    }
    out
}

enum Seq {
    Csi,
    Osc,
}

/// Terminal overwrite semantics within one line: CR returns to column 0, BS moves one column
/// left, other characters write at the column and advance.
fn overwrite(line: &str) -> String {
    let mut cells: Vec<char> = Vec::with_capacity(line.len());
    let mut col = 0usize;
    for c in line.chars() {
        match c {
            '\r' => col = 0,
            '\u{8}' => col = col.saturating_sub(1),
            _ => {
                if col < cells.len() {
                    cells[col] = c;
                } else {
                    cells.push(c);
                }
                col += 1;
            }
        }
    }
    cells.into_iter().collect()
}

#[cfg(test)]
mod tests {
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
    fn cursor_movement_across_lines_is_not_resolved() {
        let raw = b"::gate n x=1\n\x1b[1A::gate n x=2\n";
        assert_eq!(lines(raw), ["::gate n x=1", "::gate n x=2"]);
    }
}
