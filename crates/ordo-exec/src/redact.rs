//! Redaction before disk (spec section 9.4).
//!
//! Each stream is buffered per line, up to LF or 64 KiB. Every rule is applied to the raw line
//! and to its normalised form; a raw match replaces the matched bytes with `[REDACTED:<rule>]`,
//! and a match that exists only after normalisation replaces the whole raw line. Documented
//! escapes: a secret straddling the 64 KiB limit, and one assembled across lines by cursor
//! movement.

use std::collections::BTreeMap;

use crate::normalise::normalise_line;

/// The line buffer limit.
pub const LINE_LIMIT: usize = 64 * 1024;

/// One compiled rule.
#[derive(Debug, Clone)]
pub struct Rule {
    name: String,
    raw: regex::bytes::Regex,
    text: regex::Regex,
}

impl Rule {
    /// Compiles a rule; `Err` carries the regex error.
    pub fn new(name: &str, pattern: &str) -> Result<Rule, regex::Error> {
        Ok(Rule {
            name: name.to_owned(),
            raw: regex::bytes::Regex::new(pattern)?,
            text: regex::Regex::new(pattern)?,
        })
    }

    fn marker(&self) -> Vec<u8> {
        format!("[REDACTED:{}]", self.name).into_bytes()
    }
}

/// The rule set with its counts.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    rules: Vec<Rule>,
    counts: BTreeMap<String, u64>,
}

impl Rules {
    /// The rules, every count at 0.
    pub fn new(rules: Vec<Rule>) -> Rules {
        let counts = rules.iter().map(|r| (r.name.clone(), 0)).collect();
        Rules { rules, counts }
    }

    /// Matches per rule so far.
    pub fn counts(&self) -> &BTreeMap<String, u64> {
        &self.counts
    }

    /// Redacts one raw line (its LF, if any, included).
    pub fn line(&mut self, raw: &[u8]) -> Vec<u8> {
        let (body, end) = match raw.strip_suffix(b"\n") {
            Some(b) => (b, &b"\n"[..]),
            None => (raw, &b""[..]),
        };
        let mut out = body.to_vec();
        for rule in &self.rules {
            let n = rule.raw.find_iter(&out).count() as u64;
            if n == 0 {
                continue;
            }
            out = rule
                .raw
                .replace_all(&out, rule.marker().as_slice())
                .into_owned();
            *self.counts.entry(rule.name.clone()).or_default() += n;
        }
        let normalised = normalise_line(&out);
        if let Some(rule) = self.rules.iter().find(|r| r.text.is_match(&normalised)) {
            let n = rule.text.find_iter(&normalised).count() as u64;
            *self.counts.entry(rule.name.clone()).or_default() += n;
            out = rule.marker();
        }
        out.extend_from_slice(end);
        out
    }

    /// Redacts a value (a gate's actual value, an info): the same rules on the text.
    pub fn value(&mut self, value: &str) -> String {
        let mut out = value.to_owned();
        for rule in &self.rules {
            let n = rule.text.find_iter(&out).count() as u64;
            if n == 0 {
                continue;
            }
            out = rule
                .text
                .replace_all(&out, format!("[REDACTED:{}]", rule.name).as_str())
                .into_owned();
            *self.counts.entry(rule.name.clone()).or_default() += n;
        }
        out
    }
}

/// A per-stream line buffer in front of [`Rules::line`].
#[derive(Debug, Default)]
pub struct LineBuffer {
    pending: Vec<u8>,
}

impl LineBuffer {
    /// Feeds a chunk; returns the complete lines (or 64 KiB pieces) ready for redaction.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(chunk);
        let mut ready = Vec::new();
        loop {
            let cut = match self.pending.iter().position(|b| *b == b'\n') {
                Some(i) if i < LINE_LIMIT => i + 1,
                _ if self.pending.len() >= LINE_LIMIT => LINE_LIMIT,
                _ => break,
            };
            ready.push(self.pending.drain(..cut).collect());
        }
        ready
    }

    /// The rest at end of stream.
    pub fn finish(&mut self) -> Option<Vec<u8>> {
        (!self.pending.is_empty()).then(|| std::mem::take(&mut self.pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        let rule = Rule::new("key", "SECRET-[0-9]+").unwrap_or_else(|e| panic!("{e}"));
        Rules::new(vec![rule])
    }

    #[test]
    fn a_raw_match_replaces_only_the_matched_bytes_and_counts() {
        let mut r = rules();
        let out = r.line(b"token SECRET-123 and SECRET-4\n");
        assert_eq!(out, b"token [REDACTED:key] and [REDACTED:key]\n");
        assert_eq!(r.counts().get("key"), Some(&2));
    }

    #[test]
    fn a_match_only_after_normalisation_replaces_the_whole_line() {
        let mut r = rules();
        let out = r.line(b"SEC\x1b[0mRET-9 tail\n");
        assert_eq!(out, b"[REDACTED:key]\n");
        assert_eq!(r.counts().get("key"), Some(&1));
    }

    #[test]
    fn values_are_redacted_with_the_same_rules() {
        let mut r = rules();
        assert_eq!(r.value("x SECRET-1"), "x [REDACTED:key]");
        assert_eq!(r.value("clean"), "clean");
    }

    #[test]
    fn lines_are_cut_at_lf_or_64_kib() {
        let mut b = LineBuffer::default();
        assert_eq!(b.push(b"one\ntw"), [b"one\n".to_vec()]);
        assert_eq!(b.push(b"o\n"), [b"two\n".to_vec()]);
        let big = vec![b'x'; LINE_LIMIT + 10];
        let pieces = b.push(&big);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].len(), LINE_LIMIT);
        assert_eq!(b.finish().map(|r| r.len()), Some(10));
        assert_eq!(b.finish(), None);
    }

    /// The documented escape: a secret split by the 64 KiB cut is not matched.
    #[test]
    fn a_secret_straddling_the_buffer_limit_escapes() {
        let mut r = rules();
        let mut b = LineBuffer::default();
        let mut data = vec![b'x'; LINE_LIMIT - 4];
        data.extend_from_slice(b"SECRET-77\n");
        let out: Vec<u8> = b.push(&data).iter().flat_map(|l| r.line(l)).collect();
        assert!(String::from_utf8_lossy(&out).contains("SECRET-77") || out.ends_with(b"RET-77\n"));
        assert_eq!(r.counts().get("key"), Some(&0));
    }

    /// The documented escape: a secret assembled across lines by cursor movement.
    #[test]
    fn a_secret_assembled_by_cursor_movement_escapes() {
        let mut r = rules();
        let a = r.line(b"SECR\n");
        let b2 = r.line(b"\x1b[1A\x1b[5CET-5\n");
        assert_eq!(
            (a, b2),
            (b"SECR\n".to_vec(), b"\x1b[1A\x1b[5CET-5\n".to_vec())
        );
    }
}
