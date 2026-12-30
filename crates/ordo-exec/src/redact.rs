//! Redaction before disk (spec section 9.4).
//!
//! A pseudo-terminal's stream is redacted on the rows of the reader ([`crate::hold`]). A pipe is
//! buffered per line, up to LF or 64 KiB. Every rule is applied to the raw line
//! and to its normalised form; a raw match replaces the matched bytes with `[REDACTED:<rule>]`,
//! and a match that exists only after normalisation, or is longer there, replaces the whole raw
//! line. Documented
//! escapes: a secret straddling the 64 KiB limit, and one that is split over lines.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::normalise::{normalise_line, normalise_traced};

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
        self.shown_marker().into_bytes()
    }

    fn shown_marker(&self) -> String {
        format!("[REDACTED:{}]", self.name)
    }
}

/// What a match in a raw line asks for, with the marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Match {
    /// The matched bytes go.
    Part(String),
    /// The whole line goes: the match, or a part of it, exists only in its normalised form.
    Line(String),
}

/// A raw line while the rules replace parts of it: each byte with the bytes it came from.
struct Traced {
    bytes: Vec<u8>,
    from: Vec<Range<usize>>,
}

impl Traced {
    /// Replaces what `rule` matches; gives the places in the line as it came.
    fn replace(&mut self, rule: &Rule) -> Vec<Range<usize>> {
        let found: Vec<_> = rule.raw.find_iter(&self.bytes).map(|m| m.range()).collect();
        let marker = rule.marker();
        let mut next = Traced {
            bytes: Vec::with_capacity(self.bytes.len()),
            from: Vec::with_capacity(self.from.len()),
        };
        let mut places = Vec::new();
        let mut done = 0;
        for m in found {
            next.bytes.extend_from_slice(&self.bytes[done..m.start]);
            next.from.extend_from_slice(&self.from[done..m.start]);
            let place = self.place(&m);
            next.bytes.extend_from_slice(&marker);
            next.from.resize(next.bytes.len(), place.clone());
            places.push(place);
            done = m.end;
        }
        next.bytes.extend_from_slice(&self.bytes[done..]);
        next.from.extend_from_slice(&self.from[done..]);
        *self = next;
        places
    }

    fn place(&self, m: &Range<usize>) -> Range<usize> {
        let from = &self.from[m.clone()];
        let start = from.iter().map(|r| r.start).min().unwrap_or(0);
        let end = from.iter().map(|r| r.end).max().unwrap_or(start);
        start..end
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
        let (bytes, found) = self.redact(body);
        let mut out = match found.last() {
            Some((_, Match::Line(marker))) => marker.clone().into_bytes(),
            _ => bytes,
        };
        out.extend_from_slice(end);
        out
    }

    /// What [`Rules::line`] would replace in `raw`, as places in it. Counts the same.
    pub(crate) fn matches(&mut self, raw: &[u8]) -> Vec<(Range<usize>, Match)> {
        self.redact(raw.strip_suffix(b"\n").unwrap_or(raw)).1
    }

    /// The line with its raw matches replaced, and what was found. [`Match::Line`] comes last.
    fn redact(&mut self, body: &[u8]) -> (Vec<u8>, Vec<(Range<usize>, Match)>) {
        let mut out = Vec::new();
        let mut bytes = body.to_vec();
        if self.rules.iter().any(|r| r.raw.is_match(body)) {
            bytes = self.replace(body, &mut out);
        }
        let normalised = normalise_line(&bytes);
        let whole = match self.rules.iter().find(|r| r.text.is_match(&normalised)) {
            Some(rule) => Some((rule, rule.text.find_iter(&normalised).count() as u64)),
            None => self.longer(body, &out),
        };
        if let Some((rule, n)) = whole {
            let marker = rule.shown_marker();
            *self.counts.entry(rule.name.clone()).or_default() += n;
            out.push((0..body.len(), Match::Line(marker)));
        }
        (bytes, out)
    }

    /// Replaces every raw match; the places go to `out`.
    fn replace(&mut self, body: &[u8], out: &mut Vec<(Range<usize>, Match)>) -> Vec<u8> {
        let mut line = Traced {
            bytes: body.to_vec(),
            from: (0..body.len()).map(|i| i..i + 1).collect(),
        };
        for rule in &self.rules {
            if !rule.raw.is_match(&line.bytes) {
                continue;
            }
            let places = line.replace(rule);
            *self.counts.entry(rule.name.clone()).or_default() += places.len() as u64;
            let marker = rule.shown_marker();
            out.extend(places.into_iter().map(|p| (p, Match::Part(marker.clone()))));
        }
        line.bytes
    }

    /// A rule that matches more in the normalised form of the line as it came than the raw matches
    /// `taken` have: the raw line had only a piece of it, and the marker hides the rest. With it how
    /// many matches it adds to the count: none when a piece was counted.
    fn longer(&self, body: &[u8], taken: &[(Range<usize>, Match)]) -> Option<(&Rule, u64)> {
        if taken.is_empty() {
            return None;
        }
        let mut gone = vec![false; body.len()];
        for (place, _) in taken {
            gone[place.clone()].fill(true);
        }
        let mut text = String::with_capacity(body.len());
        let mut kept = Vec::with_capacity(body.len());
        for (c, at) in normalise_traced(body) {
            text.push(c);
            kept.resize(text.len(), !gone[at]);
        }
        self.rules.iter().find_map(|rule| {
            let mut found = rule.text.find_iter(&text).map(|m| &kept[m.range()]);
            let more = found.find(|kept| kept.contains(&true))?;
            Some((rule, u64::from(!more.contains(&false))))
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.rules.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The matches of one rule in a text, not counted.
    pub(crate) fn places(&self, rule: usize, text: &str) -> Vec<Range<usize>> {
        let rule = self.rules.get(rule);
        rule.map(|r| r.text.find_iter(text).map(|m| m.range()).collect())
            .unwrap_or_default()
    }

    /// Counts one match of a rule.
    pub(crate) fn count(&mut self, rule: usize) {
        if let Some(rule) = self.rules.get(rule) {
            *self.counts.entry(rule.name.clone()).or_default() += 1;
        }
    }

    /// The matches of one rule in a text, counted.
    pub(crate) fn find(&mut self, rule: usize, text: &str) -> Vec<Range<usize>> {
        let found = self.places(rule, text);
        found.iter().for_each(|_| self.count(rule));
        found
    }

    /// The marker of one rule.
    pub(crate) fn marker(&self, rule: usize) -> String {
        self.rules
            .get(rule)
            .map(Rule::shown_marker)
            .unwrap_or_default()
    }

    /// Whether any rule matches a text; the first one that does is counted.
    pub(crate) fn any(&mut self, text: &str) -> bool {
        (0..self.rules.len()).any(|rule| !self.find(rule, text).is_empty())
    }

    /// Redacts a value (a gate's actual value, an info): the same rules on the text. Every rule looks
    /// at the value as it came, so the marker of one cannot hide the rest of another's match (D195).
    pub fn value(&mut self, value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        let mut done = 0;
        for place in self.joined(value) {
            out.push_str(&value[done..place.at.start]);
            out.push_str(&self.marker(place.rule));
            done = place.at.end;
        }
        out.push_str(&value[done..]);
        out
    }

    /// Where the rules match in a text, in its order, with overlapping matches joined. Every match
    /// is counted for its rule; an empty one is none.
    fn joined(&mut self, text: &str) -> Vec<Place> {
        let mut found = Vec::new();
        for rule in 0..self.rules.len() {
            for at in self
                .places(rule, text)
                .into_iter()
                .filter(|m| !m.is_empty())
            {
                self.count(rule);
                found.push((at, rule));
            }
        }
        found.sort_by_key(|(at, rule)| (at.start, *rule));
        let mut joined: Vec<Place> = Vec::new();
        for (at, rule) in found {
            match joined.last_mut().filter(|last| at.start < last.at.end) {
                Some(last) => last.join(at, rule),
                None => joined.push(Place {
                    longest: at.len(),
                    at,
                    rule,
                }),
            }
        }
        joined
    }
}

/// A part of a value that goes: one match, or several that overlap.
struct Place {
    at: Range<usize>,
    /// The rule of the longest match in it; of equally long ones the first rule.
    rule: usize,
    longest: usize,
}

impl Place {
    fn join(&mut self, at: Range<usize>, rule: usize) {
        let len = at.len();
        self.at.end = self.at.end.max(at.end);
        if len > self.longest || (len == self.longest && rule < self.rule) {
            (self.longest, self.rule) = (len, rule);
        }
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

    /// An escape sequence inside the secret: the raw line has a match only on the first piece.
    #[test]
    fn a_match_that_is_longer_after_normalisation_replaces_the_whole_line() {
        for raw in [
            &b"SECRET-1\x1b[31m23456 x\n"[..],
            b"a SECRET-9 SECRET-1\x1b[0m\x1b[1m2 x\r\n",
            b"SECRET-1x\x0823456 x\n",
        ] {
            let mut r = rules();
            assert_eq!(r.line(raw), b"[REDACTED:key]\n", "{raw:?}");
            let mut m = rules();
            let whole = Match::Line("[REDACTED:key]".into());
            assert_eq!(m.matches(raw).last(), Some(&(0..raw.len() - 1, whole)));
            assert_eq!(m.counts(), r.counts());
        }
        let mut r = rules();
        r.line(b"SECRET-1\x1b[31m23456 x\n");
        assert_eq!(r.counts().get("key"), Some(&1), "found both ways");
    }

    #[test]
    fn a_line_whose_raw_matches_have_everything_keeps_its_other_bytes() {
        let mut r = rules();
        let raw = b"\x1b[31ma SECRET-12\x1b[0m b\xff SECRET-3\r\n";
        let want = b"\x1b[31ma [REDACTED:key]\x1b[0m b\xff [REDACTED:key]\r\n";
        assert_eq!(r.line(raw), want);
        assert_eq!(r.counts().get("key"), Some(&2));
    }

    /// The marker of one rule must not hide what another one matches.
    #[test]
    fn a_longer_match_of_a_later_rule_replaces_the_whole_line() {
        let rule = |n: &str, p: &str| Rule::new(n, p).unwrap_or_else(|e| panic!("{e}"));
        let mut r = Rules::new(vec![rule("a", "KEY-[0-9]"), rule("b", "KEY-[0-9]+")]);
        assert_eq!(r.line(b"x KEY-12 y\n"), b"[REDACTED:b]\n");
        assert_eq!((r.counts()["a"], r.counts()["b"]), (1, 0));
    }

    #[test]
    fn values_are_redacted_with_the_same_rules() {
        let mut r = rules();
        assert_eq!(r.value("x SECRET-1"), "x [REDACTED:key]");
        assert_eq!(r.value("clean"), "clean");
    }

    fn named(rules: &[(&str, &str)]) -> Rules {
        let rule = |(n, p): &(&str, &str)| Rule::new(n, p).unwrap_or_else(|e| panic!("{e}"));
        Rules::new(rules.iter().map(rule).collect())
    }

    /// The marker of a short match must not hide the rest of a longer one, in either order. `K`,
    /// `Y`, `-`, `4` and `7` occur only in the secret.
    #[test]
    fn overlapping_rules_leave_nothing_of_a_value_d195() {
        let (short, long) = (("a", "KEY-[0-9]"), ("b", "KEY-[0-9]+"));
        for rules in [[short, long], [long, short]] {
            let mut r = named(&rules);
            let out = r.value("x KEY-47 y");
            assert!(!out.contains(['K', 'Y', '-', '4', '7']), "{out}");
            assert_eq!(out, "x [REDACTED:b] y");
            assert_eq!((r.counts()["a"], r.counts()["b"]), (1, 1));
        }
    }

    /// `B`, `4` and `7` occur only in the secret.
    #[test]
    fn matches_that_overlap_in_part_become_one_place_d195() {
        let (left, right) = (("l", "AB[0-9]+"), ("r", "[0-9]+CD"));
        for (rules, first) in [([left, right], "l"), ([right, left], "r")] {
            let mut r = named(&rules);
            let out = r.value("x AB47CD y");
            assert!(!out.contains(['B', '4', '7']), "{out}");
            assert_eq!(out, format!("x [REDACTED:{first}] y"), "equal length");
            assert_eq!((r.counts()["l"], r.counts()["r"]), (1, 1));
        }
        let mut r = named(&[left, right]);
        assert_eq!(r.value("AB47CDE 5CD"), "[REDACTED:l]E [REDACTED:r]");
        assert_eq!((r.counts()["l"], r.counts()["r"]), (1, 2));
        // Two that do not overlap each other, joined by a third: it is the longest.
        let mut r = named(&[("a", "gh"), ("b", "jk"), ("c", "hij")]);
        assert_eq!(r.value("ghijk"), "[REDACTED:c]");
    }

    #[test]
    fn matches_that_touch_stay_apart_and_an_empty_one_replaces_nothing_d195() {
        let mut r = named(&[("a", "gg"), ("b", "hh")]);
        assert_eq!(r.value("hhgggg"), "[REDACTED:b][REDACTED:a][REDACTED:a]");
        assert_eq!((r.counts()["a"], r.counts()["b"]), (2, 1));
        let mut r = named(&[("z", "z*")]);
        assert_eq!(r.value("h\u{e9}j"), "h\u{e9}j");
        assert_eq!(r.counts()["z"], 0);
        assert_eq!(r.value("hzz\u{e9}"), "h[REDACTED:z]\u{e9}");
        assert_eq!(r.counts()["z"], 1);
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

    #[test]
    fn matches_are_what_a_line_would_replace() {
        let rule = |n: &str, p: &str| Rule::new(n, p).unwrap_or_else(|e| panic!("{e}"));
        let both = || {
            Rules::new(vec![
                rule("key", "SECRET-[0-9]+"),
                rule("at", r"\[RED.*\] at"),
            ])
        };
        let mut r = both();
        let part = |m: &str| Match::Part(format!("[REDACTED:{m}]"));
        assert_eq!(
            r.matches(b"a SECRET-12 at b\n"),
            [(2..11, part("key")), (2..14, part("at"))]
        );
        let mut line = both();
        line.line(b"a SECRET-12 at b\n");
        assert_eq!(r.counts(), line.counts());
        let whole = Match::Line("[REDACTED:key]".into());
        assert_eq!(rules().matches(b"SEC\x1b[0mRET-9 tail\n"), [(0..17, whole)]);
        assert!(rules().matches(b"nothing\n").is_empty());
    }

    /// On a pipe there are no rows: a secret assembled across lines by cursor movement.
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
