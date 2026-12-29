//! Redaction and storage of a pseudo-terminal's stream on the rows of the reader (spec section
//! 9.4). The bytes are held until no row that they touch can change any more: it left the window,
//! or the step ended. Then the rules of the project have seen the row as a reader sees it, and the
//! raw lines as [`Rules::line`] sees them, so nothing that is redacted on a pipe stays here.
//!
//! What is stored must read back as the redacted lines, row by row. So a movement that places rows
//! always stays, and a row with a match is written anew: its text at once, then the cursor back to
//! the column that the next movement starts from.
//!
//! At [`HOLD_LIMIT`] the rules are applied to what is there and it is stored.

use std::collections::VecDeque;
use std::ops::Range;

use crate::redact::{LINE_LIMIT, LineBuffer, Match, Rules};
use crate::terminal::{Cell, Did, Size, Terminal};
use crate::tokens::{Op, Part, Tokens};

/// The most bytes that are held: as many full line buffers as the window has rows.
pub const HOLD_LIMIT: usize = crate::pty::ROWS as usize * LINE_LIMIT;

/// What a held operation is for the storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Characters in cells beside each other, the first at the operation's column.
    Text,
    /// Text that no terminal draws.
    Body,
    /// It stays inside its row, or does nothing: a row that is written anew does without it.
    Inner,
    /// It can leave the row or change others. It always stays.
    Outer {
        /// It clears this part of the window, and the cursor stays.
        clears: Option<Part>,
        /// What it does depends on the column.
        column: bool,
    },
}

/// One held operation, or a run of characters.
#[derive(Debug, Clone)]
struct Held {
    at: u64,
    len: usize,
    row: usize,
    column: usize,
    kind: Kind,
    changed: bool,
    /// The last character's end: a run goes on only there.
    next: usize,
    /// What is stored for it, once its row was seen.
    done: Option<Vec<u8>>,
}

/// A place where the raw lines have a match.
#[derive(Debug, Clone)]
struct Mark {
    bytes: Range<u64>,
    /// The raw line that it is in. These are in stream order.
    line: Range<u64>,
    found: Match,
}

/// The holding end of one stream.
pub(crate) struct Hold {
    terminal: Terminal,
    tokens: Tokens,
    /// The bytes from `base` on.
    bytes: VecDeque<u8>,
    base: u64,
    /// Where the next operation begins.
    at: u64,
    held: VecDeque<Held>,
    /// How many operations were stored.
    passed: u64,
    /// The raw lines, cut as for a pipe, and the end of the last one that is whole.
    buffer: LineBuffer,
    whole: u64,
    marks: VecDeque<Mark>,
    limit: usize,
    /// The redacted lines by their first row, for the tests.
    #[cfg(test)]
    seen: std::cell::RefCell<std::collections::BTreeMap<usize, String>>,
}

impl Hold {
    pub(crate) fn new(size: Size) -> Hold {
        Hold::with_limit(size, HOLD_LIMIT)
    }

    fn with_limit(size: Size, limit: usize) -> Hold {
        Hold {
            terminal: Terminal::new(size),
            tokens: Tokens::default(),
            bytes: VecDeque::new(),
            base: 0,
            at: 0,
            held: VecDeque::new(),
            passed: 0,
            buffer: LineBuffer::default(),
            whole: 0,
            marks: VecDeque::new(),
            limit,
            #[cfg(test)]
            seen: Default::default(),
        }
    }

    /// Takes a chunk; gives what can be stored now.
    pub(crate) fn push(&mut self, chunk: &[u8], rules: &mut Rules) -> Vec<u8> {
        let mut out = Vec::new();
        // In parts, so that one chunk cannot pass the limit by much.
        for part in chunk.chunks(LINE_LIMIT) {
            self.take(part, rules);
            out.extend(self.ready(rules, false));
            if self.bytes.len() >= self.limit {
                out.extend(self.force(rules));
            }
        }
        out
    }

    /// The rest at the end of the stream.
    pub(crate) fn finish(&mut self, rules: &mut Rules) -> Vec<u8> {
        let mut tokens = std::mem::take(&mut self.tokens);
        tokens.finish(&mut |op, len| self.apply(op, len));
        if let Some(rest) = self.buffer.finish() {
            self.look(&rest, rules);
        }
        self.ready(rules, true)
    }

    /// Applies the rules to everything that is there and gives it, though its rows can still change.
    fn force(&mut self, rules: &mut Rules) -> Vec<u8> {
        if let Some(rest) = self.buffer.finish() {
            self.look(&rest, rules);
        }
        for row in self.terminal.rows_mut().filter(|r| r.held > 0) {
            row.forced = true;
        }
        self.ready(rules, true)
    }

    fn take(&mut self, chunk: &[u8], rules: &mut Rules) {
        self.bytes.extend(chunk);
        let mut tokens = std::mem::take(&mut self.tokens);
        tokens.push(chunk, &mut |op, len| self.apply(op, len));
        self.tokens = tokens;
        for line in self.buffer.push(chunk) {
            self.look(&line, rules);
        }
    }

    /// Finds the matches of a raw line, which begins where the last one ended.
    fn look(&mut self, line: &[u8], rules: &mut Rules) {
        let raw = self.whole..self.whole + line.len() as u64;
        for (bytes, found) in rules.matches(line) {
            self.marks.push_back(Mark {
                bytes: raw.start + bytes.start as u64..raw.start + bytes.end as u64,
                line: raw.clone(),
                found,
            });
        }
        self.whole = raw.end;
    }

    fn apply(&mut self, op: Op, len: usize) {
        let at = self.at;
        self.at += len as u64;
        let did = self.terminal.apply(op, at);
        let kind = match op {
            Op::Char { .. } => Kind::Text,
            Op::Body => Kind::Body,
            Op::Quiet | Op::Return | Op::Columns(_) | Op::Column(_) => Kind::Inner,
            Op::Erase(_) | Op::ClearRow(_) => Kind::Inner,
            _ => Kind::Outer {
                clears: match op {
                    Op::ClearWindow(part) => Some(part),
                    _ => None,
                },
                column: !matches!(op, Op::To(..) | Op::Lines(_)),
            },
        };
        if self.joined(kind, did, len) {
            return;
        }
        let number = self.passed + self.held.len() as u64;
        if let Some(row) = self.terminal.row_mut(did.row) {
            row.held += 1;
            row.last = number;
        }
        self.held.push_back(Held {
            at,
            len,
            row: did.row,
            column: did.column,
            kind,
            changed: did.changed,
            next: did.column + 1,
            done: None,
        });
    }

    /// Adds a character to the run before it, when it goes on there.
    fn joined(&mut self, kind: Kind, did: Did, len: usize) -> bool {
        let Some(last) = self.held.back_mut().filter(|h| h.kind == kind) else {
            return false;
        };
        let goes_on = match kind {
            Kind::Text => last.next == did.column && last.done.is_none(),
            Kind::Body => last.done.is_none(),
            _ => false,
        };
        if !goes_on || last.row != did.row {
            return false;
        }
        last.len += len;
        last.next = did.column + 1;
        last.changed |= did.changed;
        true
    }

    /// Gives the stored form of the operations at the front whose rows cannot change, or of all.
    fn ready(&mut self, rules: &mut Rules, all: bool) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(front) = self.held.front() {
            if front.done.is_none() && !self.settle(front.row, rules, all) {
                break;
            }
            let Some(held) = self.held.pop_front() else {
                break;
            };
            let len = held.len;
            self.bytes.drain(..len);
            self.base += len as u64;
            self.passed += 1;
            out.extend(held.done.unwrap_or_default());
            if let Some(row) = self.terminal.row_mut(held.row) {
                row.held -= 1;
            }
        }
        let base = self.base;
        while self.marks.front().is_some_and(|m| m.bytes.end <= base) {
            self.marks.pop_front();
        }
        while self.terminal.first() < self.terminal.top()
            && self
                .terminal
                .row(self.terminal.first())
                .is_some_and(|r| r.held == 0)
            && !self.goes_on()
        {
            self.terminal.take();
        }
        out
    }

    /// The first row's line goes on in a row that is held.
    fn goes_on(&self) -> bool {
        let (_, to) = self.terminal.line(self.terminal.first());
        (self.terminal.first()..to).any(|r| self.terminal.row(r).is_some_and(|r| r.held > 0))
            || to > self.terminal.top()
    }

    /// Decides what is stored for the line of `row`; false while it can still change.
    fn settle(&mut self, row: usize, rules: &mut Rules, all: bool) -> bool {
        let (from, to) = self.terminal.line(row);
        let rows = from..to;
        if !all && to > self.terminal.top() {
            return false;
        }
        let last = rows
            .clone()
            .filter_map(|r| self.terminal.row(r))
            .map(|r| r.last)
            .max();
        let last = last.unwrap_or(0).saturating_sub(self.passed);
        let last = usize::try_from(last).unwrap_or(usize::MAX);
        let end = self.held.get(last).map(|h| h.at + h.len as u64);
        if end.is_none_or(|end| end > self.whole) {
            return false;
        }
        let held = (0..=last).filter(|i| rows.contains(&self.held[*i].row));
        let held: Vec<usize> = held.collect();
        let stored = match rules.is_empty() {
            true => held.iter().map(|i| self.raw(&self.held[*i])).collect(),
            false => self.stored(rows, &held, rules),
        };
        for (i, bytes) in held.into_iter().zip(stored) {
            self.held[i].done = Some(bytes);
        }
        true
    }

    /// What is stored for the operations `held` of the line `rows`.
    fn stored(&self, rows: Range<usize>, held: &[usize], rules: &mut Rules) -> Vec<Vec<u8>> {
        let held: Vec<&Held> = held.iter().map(|i| &self.held[*i]).collect();
        let columns = self.terminal.columns();
        let mut cells = Vec::new();
        let mut masked = false;
        for (i, row) in rows.clone().enumerate() {
            cells.resize(cells.len().max(i * columns), Cell { c: None, at: 0 });
            if let Some(row) = self.terminal.row(row) {
                cells.extend_from_slice(&row.cells);
                masked |= row.forced || row.wrapped;
            }
        }
        let line = Line {
            hold: self,
            rows,
            columns,
            cells,
            held,
        };
        let seen = line.look(rules);
        #[cfg(test)]
        self.seen.borrow_mut().insert(
            line.rows.start,
            match &seen {
                None => line.text(&[]).text,
                Some(seen) if masked => line.shown(&line.masks(seen)),
                Some(seen) => line.fitting(seen),
            },
        );
        match seen {
            None => line.held.iter().map(|h| self.raw(h)).collect(),
            Some(seen) if masked => line.masked(&line.masks(&seen)),
            Some(seen) => line.anew(&seen),
        }
    }

    fn raw(&self, held: &Held) -> Vec<u8> {
        let from = usize::try_from(held.at - self.base).unwrap_or(0);
        self.bytes.range(from..from + held.len).copied().collect()
    }

    /// The characters of a run with their places in the stream.
    fn chars(&self, held: &Held) -> Vec<(char, u64)> {
        let raw = self.raw(held);
        let mut out = Vec::with_capacity(raw.len());
        let mut at = held.at;
        for chunk in raw.utf8_chunks() {
            for c in chunk.valid().chars() {
                out.push((c, at));
                at += c.len_utf8() as u64;
            }
            if !chunk.invalid().is_empty() {
                out.push((char::REPLACEMENT_CHARACTER, at));
                at += chunk.invalid().len() as u64;
            }
        }
        out
    }
}

/// One line, all of it, before it is stored.
struct Line<'a> {
    hold: &'a Hold,
    rows: Range<usize>,
    columns: usize,
    /// The cells of its rows, one row after the other.
    cells: Vec<Cell>,
    held: Vec<&'a Held>,
}

/// The characters of one run as [`Line::drawn`] gives them, kept for the next mark in it.
#[derive(Default)]
struct Run {
    held: Option<usize>,
    drawn: Vec<(char, u64, usize, bool)>,
}

/// What the rules found in a line.
#[derive(Debug, Default)]
struct Seen {
    /// The marker for all of it.
    whole: Option<String>,
    /// Cells with the marker for them, in order.
    parts: Vec<(Range<usize>, String)>,
}

/// A line's text while the rules go over it: where each byte came from, `None` for a marker's.
struct Traced {
    text: String,
    from: Vec<Option<usize>>,
}

impl Line<'_> {
    /// The index in `cells` of a run's first character.
    fn first_cell(&self, held: &Held) -> usize {
        (held.row - self.rows.start) * self.columns + held.column
    }

    /// The characters of a run with their cells, and whether the cell shows this one: it was drawn
    /// there last, or drawn again without a change.
    fn drawn(&self, held: &Held) -> impl Iterator<Item = (char, u64, usize, bool)> {
        let first = self.first_cell(held);
        let chars = self.hold.chars(held).into_iter().enumerate();
        chars.map(move |(i, (c, at))| {
            let cell = self.cells.get(first + i);
            let shown = cell.is_some_and(|cell| cell.c == Some(c) && cell.at <= at);
            (c, at, first + i, shown)
        })
    }

    /// Applies the rules; `None` when there is nothing to redact.
    fn look(&self, rules: &mut Rules) -> Option<Seen> {
        let mut seen = Seen::default();
        let mut touched = false;
        let mut run = Run::default();
        for mark in self.marks() {
            let Some(cells) = self.under(mark, &mut run) else {
                continue;
            };
            touched = true;
            match &mark.found {
                // Its text is gone from the row: there is nothing to put a marker for.
                _ if cells.is_empty() => {}
                Match::Line(marker) => {
                    seen.whole.get_or_insert_with(|| marker.clone());
                }
                Match::Part(marker) => seen.parts.push((cells, marker.clone())),
            }
        }
        if seen.whole.is_some() {
            return Some(seen);
        }
        merge(&mut seen.parts);
        if self.look_at_original(&mut seen, rules) && seen.whole.is_none() {
            self.look_at_text(&mut seen, rules);
        }
        // A line that is written anew has only the text that it shows.
        let anew = touched || seen.whole.is_some() || !seen.parts.is_empty();
        (anew || self.look_at_hidden(rules)).then_some(seen)
    }

    /// The marks of the raw lines that this line has a part of.
    fn marks(&self) -> impl Iterator<Item = &Mark> {
        let marks = &self.hold.marks;
        let from = self.held.first().map_or(0, |h| h.at);
        let to = self.held.last().map_or(0, |h| h.at + h.len as u64);
        let first = marks.partition_point(|m| m.line.end <= from);
        marks.range(first..).take_while(move |m| m.line.start < to)
    }

    /// The cells whose text `mark` has; `None` when it has no text of this line at all, and an empty
    /// range when that text is not shown, or only spaces of it are. `run` is what the mark before it
    /// needed: both are in stream order, but for marks of several rules.
    fn under(&self, mark: &Mark, run: &mut Run) -> Option<Range<usize>> {
        let (mut any, mut cells) = (false, None::<Range<usize>>);
        let mut ink = false;
        let bytes = &mark.bytes;
        let first = self
            .held
            .partition_point(|h| h.at + h.len as u64 <= bytes.start);
        for (i, held) in self.held.iter().enumerate().skip(first) {
            if held.at >= bytes.end {
                break;
            }
            any |= matches!(held.kind, Kind::Text | Kind::Body);
            if held.kind != Kind::Text {
                continue;
            }
            if run.held != Some(i) {
                run.held = Some(i);
                run.drawn = self.drawn(held).collect();
            }
            let from = run.drawn.partition_point(|(_, at, ..)| *at < bytes.start);
            for &(c, at, cell, shown) in &run.drawn[from..] {
                if at >= bytes.end {
                    break;
                }
                if !shown {
                    continue;
                }
                ink |= c != ' ';
                cells = Some(match cells {
                    Some(c) => c.start.min(cell)..c.end.max(cell + 1),
                    None => cell..cell + 1,
                });
            }
        }
        any.then(|| cells.filter(|_| ink).unwrap_or(0..0))
    }

    /// The rules on the line's text without any marker, for a marker can hide the rest of a longer
    /// match: the raw line ended inside it, or an earlier rule took a piece. Such a match goes with
    /// all of its cells, and counts only when nothing of it was found before. One that has no piece
    /// yet and whose bytes do not stand together takes the whole line. False when the text with the
    /// markers needs no look, for it is the same and no rule matches.
    fn look_at_original(&self, seen: &mut Seen, rules: &mut Rules) -> bool {
        let text = self.text(&[]);
        let mut again = !seen.parts.is_empty();
        for rule in 0..rules.len() {
            let mut found = Vec::new();
            for bytes in rules.places(rule, &text.text) {
                again = true;
                let from = &text.from[bytes];
                // An empty match has no cells.
                let (Some(Some(first)), Some(Some(last))) = (from.first(), from.last()) else {
                    continue;
                };
                let cells = *first..last + 1;
                let i = seen.parts.partition_point(|(p, _)| p.end <= cells.start);
                let known = seen.parts.get(i).is_some_and(|p| p.0.start < cells.end);
                if !known {
                    rules.count(rule);
                }
                if !known && self.together(from).is_none() {
                    seen.whole.get_or_insert_with(|| rules.marker(rule));
                }
                found.push((cells, rules.marker(rule)));
            }
            seen.parts.extend(found);
            merge(&mut seen.parts);
        }
        again
    }

    /// The rules on the line as a reader sees it, with the markers in it. A match whose bytes stand together is replaced; one
    /// that exists only after reading takes the whole line, as on a pipe.
    fn look_at_text(&self, seen: &mut Seen, rules: &mut Rules) {
        for rule in 0..rules.len() {
            let text = self.text(&seen.parts);
            let found = rules.find(rule, &text.text);
            if found.is_empty() {
                continue;
            }
            let marker = rules.marker(rule);
            for bytes in found {
                let Some(cells) = self.together(&text.from[bytes]) else {
                    seen.whole = Some(marker);
                    return;
                };
                seen.parts.push((cells, marker.clone()));
            }
            merge(&mut seen.parts);
        }
        let text = self.text(&seen.parts).text;
        let again = (0..rules.len()).find(|r| !rules.find(*r, &text).is_empty());
        seen.whole = again.map(|r| rules.marker(r));
    }

    /// The cells of a match, when they were drawn one after the other without a byte between them.
    fn together(&self, from: &[Option<usize>]) -> Option<Range<usize>> {
        let mut cells: Vec<usize> = from.iter().copied().collect::<Option<_>>()?;
        cells.dedup();
        let (first, last) = (*cells.first()?, *cells.last()?);
        let mut next = self.cells.get(first)?.at;
        for cell in cells {
            let cell = self.cells.get(cell)?;
            if cell.at != next {
                return None;
            }
            next += cell.c?.len_utf8() as u64;
        }
        Some(first..last + 1)
    }

    /// The text with the markers in it.
    fn text(&self, parts: &[(Range<usize>, String)]) -> Traced {
        let mut out = Traced {
            text: String::with_capacity(self.cells.len()),
            from: Vec::with_capacity(self.cells.len()),
        };
        let mut parts = parts.iter().peekable();
        let mut i = 0;
        while i < self.cells.len() {
            if let Some((cells, marker)) = parts.next_if(|(cells, _)| cells.start == i) {
                out.text.push_str(marker);
                out.from.resize(out.text.len(), None);
                i = cells.end;
                continue;
            }
            out.text.push(self.cells[i].shown());
            out.from.resize(out.text.len(), Some(i));
            i += 1;
        }
        out
    }

    /// Whether a rule matches text that was drawn over or cleared: it is in the bytes, not in the row.
    fn look_at_hidden(&self, rules: &mut Rules) -> bool {
        let runs = || self.held.iter().filter(|h| h.kind == Kind::Text);
        let drawn: usize = runs().map(|h| h.next - h.column).sum();
        if drawn <= self.cells.iter().filter(|c| c.c.is_some()).count() {
            return false;
        }
        let mut found = false;
        let (mut stroke, mut next) = (String::new(), None);
        for held in runs() {
            let gap = next
                .and_then(|n| held.column.checked_sub(n))
                .filter(|_| self.rows.len() == 1);
            match gap {
                Some(gap) => stroke.extend(std::iter::repeat_n(' ', gap)),
                None => found |= rules.any(&std::mem::take(&mut stroke)),
            }
            stroke.extend(self.hold.chars(held).into_iter().map(|(c, _)| c));
            next = Some(held.next);
        }
        found | rules.any(&stroke)
    }

    /// Every byte of the line anew: all of its text at once, after the last change to it, and
    /// the cursor's column where a movement out of the row needs it.
    fn anew(&self, seen: &Seen) -> Vec<Vec<u8>> {
        let text = self.fitting(seen);
        let slots = self.slots();
        let at = self.home(&slots, &self.drawn_cells(seen));
        let mut out: Vec<Vec<u8>> = self.held.iter().map(|h| self.kept(h)).collect();
        for (i, slot) in slots.iter().enumerate() {
            let first = slot.inner.start;
            let start = self
                .held
                .get(first)
                .or(self.held.last())
                .map_or(0, |h| h.column);
            let mut bytes = Vec::new();
            let mut column = start;
            if i == at && !text.is_empty() {
                if start != 0 {
                    bytes.push(b'\r');
                }
                bytes.extend_from_slice(text.as_bytes());
                column = text.chars().count();
            }
            let needed = self.column_after(slot, text.is_empty());
            if let Some(needed) = needed.filter(|n| *n != column) {
                bytes.push(b'\r');
                if needed > 0 {
                    bytes.extend_from_slice(format!("\x1b[{needed}C").as_bytes());
                }
            }
            match out.get_mut(first) {
                Some(host) => {
                    bytes.append(host);
                    *host = bytes;
                }
                None => {
                    if let Some(host) = out.last_mut() {
                        host.append(&mut bytes);
                    }
                }
            }
        }
        out
    }

    /// The column that the cursor must have after a slot: where the movement out of the row starts, and
    /// at the end of the stream where it stands, for an empty row counts by that alone.
    fn column_after(&self, slot: &Slot, empty: bool) -> Option<usize> {
        match self.held.get(slot.inner.end) {
            Some(outer) => {
                matches!(outer.kind, Kind::Outer { column: true, .. }).then_some(outer.column)
            }
            None => {
                let (row, column) = self.hold.terminal.cursor();
                (empty && row == self.rows.start).then_some(column)
            }
        }
    }

    fn kept(&self, held: &Held) -> Vec<u8> {
        match held.kind {
            Kind::Outer { .. } => self.hold.raw(held),
            _ => Vec::new(),
        }
    }

    /// The line's new text, which must fit into its row: only the marker when it does not.
    fn fitting(&self, seen: &Seen) -> String {
        let text = match &seen.whole {
            Some(marker) => marker.clone(),
            None => self.text(&seen.parts).text,
        };
        let marker = seen.parts.first().map(|(_, marker)| marker);
        match marker {
            Some(marker) if text.chars().count() > self.columns => marker.clone(),
            _ => text,
        }
        .chars()
        .take(self.columns)
        .collect()
    }

    /// What the line has between the movements out of it.
    fn slots(&self) -> Vec<Slot> {
        let mut slots = Vec::new();
        let mut from = 0;
        let mut cleared = None;
        for (i, held) in self.held.iter().enumerate() {
            let Kind::Outer { clears, .. } = held.kind else {
                continue;
            };
            let inner = from..i;
            slots.push(Slot { inner, cleared });
            from = i + 1;
            cleared = clears.map(|part| (i, part));
        }
        if from < self.held.len() || cleared.is_some() {
            let inner = from..self.held.len();
            slots.push(Slot { inner, cleared });
        }
        slots
    }

    /// The slot that gets the text: the last one in which the row changed, or before which a clear of
    /// the window took something of the row.
    fn home(&self, slots: &[Slot], new: &[bool]) -> usize {
        let has =
            |s: &Slot, f: &dyn Fn(&Held) -> bool| self.held[s.inner.clone()].iter().any(|h| f(h));
        let changed = slots.iter().rposition(|s| {
            let wiped = s.cleared.is_some_and(|(i, part)| self.wipes(i, part, new));
            wiped || has(s, &|h| h.changed)
        });
        let text = || {
            slots
                .iter()
                .rposition(|s| has(s, &|h| h.kind == Kind::Text))
        };
        changed
            .or_else(text)
            .unwrap_or(slots.len().saturating_sub(1))
    }

    /// Of each column of the new text whether something is drawn there; the rest was jumped over.
    fn drawn_cells(&self, seen: &Seen) -> Vec<bool> {
        let new = self.text(&seen.parts);
        // Then it is the marker alone, see `fitting`.
        if seen.whole.is_some() || new.text.chars().count() > self.columns {
            return vec![true; self.columns];
        }
        let from = new.text.char_indices().map(|(i, _)| new.from[i]);
        from.map(|cell| cell.is_none_or(|cell| self.cells[cell].c.is_some()))
            .collect()
    }

    /// Whether the clear took text of the row, or would take some of its new text.
    fn wipes(&self, clear: usize, part: Part, new: &[bool]) -> bool {
        let clear = self.held[clear];
        let inside = |column: usize| match part {
            Part::After => column >= clear.column,
            Part::Before => column <= clear.column,
            Part::All => true,
        };
        clear.changed || new.iter().enumerate().any(|(i, drawn)| *drawn && inside(i))
    }

    /// The character that each cell gets instead of its own. The marker fills the cells of its match,
    /// as far as it fits.
    fn masks(&self, seen: &Seen) -> Vec<Option<char>> {
        let mut masks: Vec<Option<char>> = vec![None; self.cells.len()];
        let ink = self.ink();
        let all = [(0..self.cells.len(), seen.whole.clone().unwrap_or_default())];
        let parts = match &seen.whole {
            Some(_) => &all[..],
            None => &seen.parts[..],
        };
        for (cells, marker) in parts {
            let mut text = marker.chars().chain(std::iter::repeat(' '));
            for cell in cells.clone().filter(|c| !self.blank(*c, &ink)) {
                masks[cell] = text.next();
            }
        }
        masks
    }

    /// When each row got the first of the text that it shows.
    fn ink(&self) -> Vec<Option<u64>> {
        let rows = self.cells.chunks(self.columns);
        let first = |row: &[Cell]| row.iter().filter(|c| c.shown() != ' ').map(|c| c.at).min();
        rows.map(first).collect()
    }

    /// Whether a cell was blank before its row had text. A marker there would give the row text at a
    /// time when the rows above could still get theirs.
    fn blank(&self, cell: usize, ink: &[Option<u64>]) -> bool {
        let first = ink.get(cell / self.columns).copied().flatten();
        let cell = self.cells[cell];
        cell.shown() == ' ' && first.is_none_or(|first| cell.c.is_none() || cell.at < first)
    }

    #[cfg(test)]
    fn shown(&self, masks: &[Option<char>]) -> String {
        let cells = self.cells.iter().zip(masks);
        cells
            .map(|(c, m)| c.c.and(*m).unwrap_or(c.shown()))
            .collect()
    }

    /// The line with other characters in the same cells: for rows that text ran over into, whose
    /// wraps must stay, and for one that was stored in part.
    fn masked(&self, masks: &[Option<char>]) -> Vec<Vec<u8>> {
        let one = |held: &&Held| -> Vec<u8> {
            match held.kind {
                Kind::Inner | Kind::Outer { .. } => self.hold.raw(held),
                Kind::Body => Vec::new(),
                Kind::Text => {
                    let drawn = self.drawn(held);
                    let new = drawn.map(|(c, _, cell, shown)| {
                        let mask = masks.get(cell).copied().flatten();
                        if shown { mask.unwrap_or(c) } else { ' ' }
                    });
                    new.collect::<String>().into_bytes()
                }
            }
        };
        self.held.iter().map(one).collect()
    }
}

/// The operations between two movements out of a line, as indices of [`Line::held`].
#[derive(Debug)]
struct Slot {
    inner: Range<usize>,
    /// The operation before it, when that cleared a part of the window.
    cleared: Option<(usize, Part)>,
}

/// Sorts the parts and makes one of those that touch the same cells, with the first one's marker.
fn merge(parts: &mut Vec<(Range<usize>, String)>) {
    parts.sort_by_key(|(cells, _)| (cells.start, std::cmp::Reverse(cells.end)));
    parts.dedup_by(|next, kept| {
        let same = next.0.start < kept.0.end;
        if same {
            kept.0.end = kept.0.end.max(next.0.end);
        }
        same
    });
}

#[cfg(test)]
#[path = "hold_frames.rs"]
mod frames;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::redact::Rule;
    use crate::terminal::{SIZE, read};

    const SMALL: Size = Size {
        columns: 16,
        rows: 4,
    };

    fn rules(patterns: &[&str]) -> Rules {
        let rule = |p: &&str| Rule::new("k", p).unwrap_or_else(|e| panic!("{e}"));
        Rules::new(patterns.iter().map(rule).collect())
    }

    /// What is stored of `chunks`, and the redacted lines that it must read back as.
    pub(super) fn store(
        chunks: &[&[u8]],
        patterns: &[&str],
        size: Size,
    ) -> (Vec<u8>, Vec<String>, u64) {
        let mut rules = rules(patterns);
        let mut hold = Hold::new(size);
        let mut out = Vec::new();
        for chunk in chunks {
            out.extend(hold.push(chunk, &mut rules));
        }
        out.extend(hold.finish(&mut rules));
        let lines = read(&chunks.concat(), size).lines.len();
        let seen = hold.seen.borrow();
        let mut want: Vec<String> = Vec::new();
        let mut terminal = Terminal::new(size);
        let mut tokens = Tokens::default();
        let mut step = |op: Op, _: usize| {
            terminal.apply(op, 0);
        };
        tokens.push(&chunks.concat(), &mut step);
        tokens.finish(&mut step);
        for row in 0..terminal.end() {
            if terminal.row(row).is_some_and(|r| !r.continued) {
                want.push(seen.get(&row).cloned().unwrap_or_default());
            }
        }
        assert_eq!(want.len(), lines);
        (out, want, rules.counts()["k"])
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    const KEY: &str = "KEY-[0-9]+";

    #[test]
    fn a_match_on_a_plain_line_leaves_the_rest_of_it() {
        let (out, want, n) = store(&[b"a KEY-1 b\r\nnext\r\n"], &[KEY], SIZE);
        assert_eq!(text(&out), "a [REDACTED:k] b\r\nnext\r\n");
        assert_eq!(
            (want, n),
            (vec!["a [REDACTED:k] b".into(), "next".into()], 1)
        );
    }

    /// A raw line ends, or is interrupted, inside the secret: the rule matches a short piece there.
    #[test]
    fn the_rest_of_a_secret_goes_with_the_piece_that_a_raw_line_has() {
        // Where one raw line has the whole secret, all of the line goes, as on a pipe.
        for (raw, first) in [
            (&b"KEY-1\x1b[?25h\x1b[?25l23456 x\r\n"[..], "[REDACTED:k]"),
            (b"KEY-1\r\n\x1b[1;6H23456 x\r\n", "[REDACTED:k] x"),
            (b"KEY-1\x1b[31m23456 x\n", "[REDACTED:k]"),
        ] {
            let (out, want, n) = store(&[raw], &[KEY], SIZE);
            assert_eq!(want[0], first, "{}", text(raw));
            assert_eq!(read(&out, SIZE).lines, want, "{}", text(raw));
            assert!(!text(&out).contains("23456"), "{}", text(&out));
            assert_eq!(n, 1, "{}", text(raw));
            for cut in 1..raw.len() {
                let (head, tail) = raw.split_at(cut);
                assert_eq!(store(&[head, tail], &[KEY], SIZE).0, out, "cut at {cut}");
            }
        }
    }

    /// The marker of one rule must not hide what another one matches.
    #[test]
    fn a_longer_match_of_a_later_rule_is_redacted_too() {
        let (out, want, n) = store(&[b"KEY-1\r\n\x1b[1;6H2 b\r\n"], &["KEY-[0-9]", KEY], SIZE);
        assert_eq!(want, ["[REDACTED:k] b"]);
        assert_eq!((read(&out, SIZE).lines, n), (want, 1));
    }

    /// As before: without a match in the raw lines the whole row goes.
    #[test]
    fn a_match_whose_bytes_do_not_stand_together_takes_the_row() {
        let (_, want, n) = store(&[b"KE\r\n\x1b[1;3HY-1 x\r\n"], &[KEY], SIZE);
        assert_eq!((want, n), (vec!["[REDACTED:k]".into()], 1));
    }

    #[test]
    fn a_rule_sees_the_start_and_the_end_of_a_row_after_an_empty_line() {
        for pattern in ["^KEY-[0-9]+", "KEY-[0-9]+$", r"\bKEY-[0-9]+"] {
            let raw = b"x\x1b[3;1HKEY-1\x1b[5;1Hy\r\n";
            let (out, want, n) = store(&[raw], &[pattern], SIZE);
            assert!(!text(&out).contains("KEY-1"), "{pattern}: {}", text(&out));
            assert_eq!(want, ["x", "", "[REDACTED:k]", "", "y"], "{pattern}");
            assert_eq!(read(&out, SIZE).lines, want, "{pattern}");
            assert_eq!(n, 1, "{pattern}");
        }
    }

    #[test]
    fn a_rule_sees_spaces_that_were_drawn_as_a_movement() {
        let raw = b"key:\x1b[5X\x1b[5Cabc\r\nafter\r\n";
        let (out, want, _) = store(&[raw], &["key: +[a-z]+"], SIZE);
        assert_eq!(text(&out), "[REDACTED:k]\r\nafter\r\n");
        assert_eq!(want, ["[REDACTED:k]", "after"]);
    }

    #[test]
    fn a_row_keeps_its_place_when_its_text_is_replaced() {
        // The line feeds and the positions of the rows stay, the title and the colours go.
        let raw = b"a\n\x1b[31mKEY-1\x1b]0;KEY-2\x07\n\x1b[4;3Hb\x1b[6;1Hc\r\n";
        let (out, want, n) = store(&[raw], &[KEY], SIZE);
        assert_eq!(want, ["a", " [REDACTED:k]", "", "  b", "", "c"]);
        assert_eq!(read(&out, SIZE).lines, want);
        assert_eq!(
            text(&out),
            "a\n\r [REDACTED:k]\r\x1b[6C\n\x1b[4;3Hb\x1b[6;1Hc\r\n"
        );
        assert_eq!(n, 2);
    }

    #[test]
    fn text_that_was_drawn_over_is_redacted_too() {
        for (raw, pattern) in [
            (&b"KEY-1\rdone    \r\n"[..], KEY),
            (b"a\x1b[3;1HKEY-1\rdone    \r\n", "^KEY-[0-9]+"),
            (b"KEY-1\x1b[2J\x1b[Hdone\r\n", KEY),
        ] {
            let (out, _, n) = store(&[raw], &[pattern], SIZE);
            assert!(!text(&out).contains("KEY-1"), "{}", text(&out));
            assert!(text(&out).contains("done"), "{}", text(&out));
            assert_eq!(n, 1);
        }
    }

    #[test]
    fn what_a_pipe_redacts_is_redacted_across_rows_too() {
        // Version 1 read this as one line, and took all of it.
        let raw = b"a KE\x1b[3;1HY-4 b\r\nc\r\n";
        let (out, want, n) = store(&[raw], &[KEY], SIZE);
        assert_eq!(want, ["[REDACTED:k]", "", "[REDACTED:k]", "c"]);
        assert_eq!(read(&out, SIZE).lines, want);
        assert_eq!(n, 1);
        // Its place in an empty row is all that the last line has.
        let (out, want, _) = store(&[b"a\r\n\x1b[3C\x1b]0;KEY-5\x07"], &[KEY], SIZE);
        assert_eq!(
            (text(&out), want),
            ("a\r\n\r\x1b[3C".into(), vec!["a".into(), "".into()])
        );
    }

    #[test]
    fn a_wrap_stays_when_the_row_after_it_was_cleared() {
        let raw = b"KEY-1def ghi jkl m\r\x1b[Ja";
        let (out, want, _) = store(&[raw], &[KEY], SMALL);
        assert_eq!(want, ["[REDAdef ghi jkl", "a"]);
        assert_eq!(read(&out, SMALL).lines, want);
    }

    #[test]
    fn a_cleared_row_gets_no_marker() {
        let (out, want, n) = store(&[b"\x1b[31mKEY-1\r\x1b[2K\r\nb"], &["^KEY-[0-9]+"], SIZE);
        assert_eq!((text(&out), n), ("\nb".into(), 1));
        assert_eq!(want, ["", "b"]);
        // On a pipe the three rows are one line that begins with the match. One shows only spaces.
        let raw = b"\x1b[31mKEY-1\x1b[4;1H  \x1b[2;1Hb\r\n";
        let (out, want, _) = store(&[raw], &["^KEY-[0-9]+"], SIZE);
        assert_eq!(want, ["[REDACTED:k]", "[REDACTED:k]", "", "  "]);
        assert_eq!(read(&out, SIZE).lines, want);
    }

    #[test]
    fn the_captures_of_conpty_keep_their_rows_when_words_are_redacted() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/conpty-26300"
        );
        let mut found = 0;
        for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{e}")) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            if path.extension().is_none_or(|e| e != "pty") {
                continue;
            }
            let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{e}"));
            for pattern in ["^[a-z]+", "[a-zA-Z]+$", "e", ": +ok"] {
                let (out, want, n) = store(&[&raw], &[pattern], SIZE);
                assert_eq!(read(&out, SIZE).lines, want, "{pattern} in {path:?}");
                found += n;
            }
        }
        assert!(found > 100, "{found}");
    }

    #[test]
    fn a_marker_does_not_give_a_row_text_too_early() {
        // The last row has spaces before the first one gets its text, and its own text after it.
        let raw = b"\r\n\n  \x1b[2Fa \n\x1b[3dx1KEY-1abc abc a";
        let (out, want, _) = store(&[raw], &["^x1", KEY], SMALL);
        assert_eq!(want[0], "a ");
        assert_eq!(read(&out, SMALL).lines, want);
    }

    #[test]
    fn a_clear_that_took_nothing_does_not_move_the_text() {
        let raw = b"  \r\na\x1b[1;1H\x1b[1J\x1b]0;KEY-5\x07\r\n";
        let (out, want, _) = store(&[raw], &[KEY], SIZE);
        assert_eq!(read(&out, SIZE).lines, want);
        // The marker is longer than the text, and reaches into the part that was cleared.
        let raw = b"KEY-23 \x1b[1;13H\x1b[J\r\n";
        let (out, want, _) = store(&[raw], &[KEY], SIZE);
        assert_eq!(read(&out, SIZE).lines, want);
    }

    #[test]
    fn a_line_of_two_rows_keeps_both() {
        let raw = b"aaaaaaaaaaaaKEY-123456 b\x1b[4;1Hc\r\n";
        let (out, want, _) = store(&[raw], &[KEY], SMALL);
        assert_eq!(want, ["aaaaaaaaaaaa[REDACTED: b", "", "c"]);
        assert_eq!(read(&out, SMALL).lines, want);
    }

    #[test]
    fn a_row_is_stored_once_it_has_left_the_window() {
        let mut rules = rules(&[KEY]);
        let mut hold = Hold::new(SMALL);
        assert!(hold.push(b"1\r\n2\r\n3\r\n4", &mut rules).is_empty());
        assert_eq!(text(&hold.push(b"\r\n5", &mut rules)), "1\r\n");
        assert_eq!(text(&hold.push(b"\r\n\r\n", &mut rules)), "2\r\n3\r\n");
        assert_eq!(text(&hold.finish(&mut rules)), "4\r\n5\r\n\r\n");
    }

    #[test]
    fn at_the_limit_the_rules_are_applied_to_what_is_there() {
        let mut rules = rules(&[KEY]);
        let mut hold = Hold::with_limit(SMALL, 40);
        let mut out = Vec::new();
        for i in 0..9 {
            out.extend(hold.push(format!("\r KEY-{i} {i}%").as_bytes(), &mut rules));
        }
        assert!(out.len() > 40, "{}", text(&out));
        assert!(hold.bytes.len() < 40);
        out.extend(hold.finish(&mut rules));
        assert!(!text(&out).contains("KEY-"), "{}", text(&out));
        assert!(text(&out).contains("8%"), "{}", text(&out));
    }

    /// Whether a space was drawn over an empty cell of a row above other text. That is no change, so
    /// the row does not get longer by it; when the other text is redacted away, it does.
    fn space_above(raw: &[u8]) -> bool {
        let mut terminal = Terminal::new(SMALL);
        let mut tokens = Tokens::default();
        let mut seen = false;
        tokens.push(raw, &mut |op, _| {
            let did = terminal.apply(op, 0);
            let row = terminal.row(did.row);
            let cell = row.and_then(|r| r.cells.get(did.column)).and_then(|c| c.c);
            seen |= matches!(op, Op::Char { .. }) && !did.changed && cell.is_none();
        });
        seen
    }

    fn piece() -> impl Strategy<Value = Vec<u8>> {
        let fixed = |s: &'static [&'static str]| {
            proptest::sample::select(s).prop_map(|s| s.as_bytes().to_vec())
        };
        let moves = (
            0u8..7,
            0u8..18,
            proptest::sample::select(&b"ABCDEFGHdXKJ"[..]),
        )
            .prop_map(|(a, b, last)| match last {
                b'H' => format!("\x1b[{a};{b}H").into_bytes(),
                b'K' | b'J' => format!("\x1b[{}{}", a % 3, char::from(last)).into_bytes(),
                _ => format!("\x1b[{a}{}", char::from(last)).into_bytes(),
            });
        prop_oneof![
            6 => fixed(&["a", "bc ", "  ", "x1", "KEY-1", "KEY-23 ", "KE", "Y-4", "def ghi jkl m"]),
            6 => fixed(&["\r\n", "\r\n\n", "\n", "\r", "\x08"]),
            2 => fixed(&["\x1b[31m", "\x1b[m", "\x1b]0;KEY-5\x07", "\x1b[?25l", "\u{e9}", "\t"]),
            3 => moves,
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1500))]

        /// The lines of the stored bytes are the redacted lines, row by row, and nothing that
        /// matches a rule stays.
        #[test]
        fn what_is_stored_reads_back_as_the_redacted_lines(
            pieces in proptest::collection::vec(piece(), 0..40),
            cut in 1usize..50,
        ) {
            let raw = pieces.concat();
            let whole = read(&raw, SMALL);
            let patterns = [KEY, "^x1"];
            let (out, want, _) = store(&[&raw], &patterns, SMALL);
            let key = regex::Regex::new(KEY).unwrap_or_else(|e| panic!("{e}"));
            prop_assert!(!key.is_match(&text(&out)), "{:?} {:?}", text(&raw), text(&out));
            if whole.unresolved.is_none() {
                prop_assert!(!want.iter().any(|l| key.is_match(l)), "{want:?}");
            }
            if whole.unresolved.is_none() && !space_above(&raw) {
                prop_assert_eq!(&read(&out, SMALL).lines, &want, "{:?} {:?}", text(&raw), text(&out));
            }
            let chunks: Vec<&[u8]> = raw.chunks(cut).collect();
            prop_assert_eq!(text(&store(&chunks, &patterns, SMALL).0), text(&out));
        }

        /// Without a match the bytes are stored as they came.
        #[test]
        fn what_no_rule_matches_is_stored_as_it_came(
            pieces in proptest::collection::vec(piece(), 0..40),
        ) {
            let raw = pieces.concat();
            prop_assert_eq!(&store(&[&raw], &["never"], SMALL).0, &raw);
            let mut rules = Rules::default();
            let mut hold = Hold::new(SMALL);
            let mut out = hold.push(&raw, &mut rules);
            out.extend(hold.finish(&mut rules));
            prop_assert_eq!(&out, &raw);
        }
    }
}
