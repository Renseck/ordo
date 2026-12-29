//! A small simulation of how ConPTY draws, against the reader and the redaction: the text of a
//! program goes into rows, and frames are drawn at random moments. It follows the renderer in
//! Microsoft's source of v1.21 (`XtermEngine`), which moves upward after a scroll. No capture of V54
//! has that, and other builds of Windows may.

use super::tests::store;
use crate::normalise::normalise;
use crate::terminal::{Size, read};

const ROWS: usize = 6;
const WINDOW: Size = Size {
    columns: 32767,
    rows: ROWS,
};
/// The seeds are 0 to 2999, in four tests that run beside each other.
const STREAMS: u64 = 750;

/// The letters of the secrets, which are in no other text, no sequence and no marker.
const LETTERS: &[char] = &['Q', 'V', 'W', 'Y', 'Z', 'q', 'z'];
const RULES: [&str; 2] = ["^QV[QVWYZ]+", "pw: +[qz]+"];

/// SplitMix64: the same seed gives the same stream on every machine.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn letters(&mut self, of: &[char], n: usize) -> String {
        (0..n).map(|_| of[self.below(of.len())]).collect()
    }
}

/// The console's buffer, what of it was drawn, and what was written to draw it. Rows are counted
/// from the start of the stream.
#[derive(Default)]
struct Console {
    rows: Vec<Vec<char>>,
    drawn: Vec<Vec<char>>,
    /// The program's cursor.
    at: (usize, usize),
    top: usize,
    /// The cursor and the first row of the window that the frames were written for.
    pen: (usize, usize),
    shown_top: usize,
    out: String,
    upward: usize,
}

impl Console {
    fn new() -> Console {
        Console {
            rows: vec![Vec::new()],
            drawn: vec![Vec::new()],
            ..Console::default()
        }
    }

    fn put(&mut self, c: char) {
        let (row, column) = self.at;
        match c {
            '\n' => return self.line_feed(),
            '\r' => {
                self.at.1 = 0;
                return;
            }
            _ => {}
        }
        match self.rows[row].get_mut(column) {
            Some(cell) => *cell = c,
            None => self.rows[row].push(c),
        }
        self.at.1 += 1;
    }

    fn line_feed(&mut self) {
        if self.at.0 + 1 == self.top + ROWS {
            if self.rows[self.top] != self.drawn[self.top] {
                self.frame();
            }
            self.top += 1;
        }
        self.at = (self.at.0 + 1, 0);
        self.rows.push(Vec::new());
        self.drawn.push(Vec::new());
    }

    fn frame(&mut self) {
        self.out.push_str("\x1b[?25l");
        let scrolled = self.top - self.shown_top;
        if scrolled > 0 {
            self.go((self.shown_top + ROWS - 1, 0));
            self.out.extend(std::iter::repeat_n('\n', scrolled));
            self.pen.0 += scrolled;
            self.shown_top = self.top;
        }
        for row in self.top..self.rows.len() {
            self.paint(row);
        }
        self.go(self.at);
        self.out.push_str("\x1b[?25h");
    }

    /// Paints a row from its first changed column.
    fn paint(&mut self, row: usize) {
        let (new, old) = (self.rows[row].clone(), &self.drawn[row]);
        let changed = |i: &usize| new.get(*i) != old.get(*i);
        let Some(first) = (0..new.len()).find(changed) else {
            return;
        };
        self.go((row, first));
        let ink = new.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1);
        let spaces = new.len() - ink.max(first);
        let end = if spaces > 8 {
            ink.max(first)
        } else {
            new.len()
        };
        self.out.extend(&new[first..end]);
        if spaces > 8 {
            self.out.push_str(&format!("\x1b[{spaces}X"));
        }
        self.pen.1 = end;
        self.drawn[row] = new;
    }

    /// `XtermEngine::_MoveCursor`.
    fn go(&mut self, to: (usize, usize)) {
        let (row, column) = self.pen;
        let step = match to {
            _ if to == self.pen => String::new(),
            (r, 0) if r == row + 1 => "\r\n".into(),
            (r, 0) if r == row => "\r".into(),
            (r, c) if r == row + 1 && c == column => "\n".into(),
            (r, c) if r == row && c + 1 == column => "\x08".into(),
            (r, c) if r == row && c > column => format!("\x1b[{}C", c - column),
            (r, c) => format!("\x1b[{};{}H", r - self.shown_top + 1, c + 1),
        };
        self.upward += usize::from(to.0 < row);
        self.out.push_str(&step);
        self.pen = to;
    }
}

/// One line of the program, without its end.
fn line(random: &mut Random) -> String {
    let gap = |random: &mut Random| " ".repeat(1 + random.below(14));
    let word = |random: &mut Random| {
        let n = 1 + random.below(7);
        random.letters(&['a', 'b', 'c', 'd', 'e', 'o', 'n', '1', '2'], n)
    };
    let n = 2 + random.below(9);
    match random.below(10) {
        0..=2 => String::new(),
        3 | 4 => {
            let secret = random.letters(&['Q', 'V', 'W', 'Y', 'Z'], n);
            format!("QV{secret}{}{}", gap(random), word(random))
        }
        5 | 6 => {
            let secret = random.letters(&['q', 'z'], n);
            let (before, after) = (word(random), word(random));
            format!("{before} pw:{}{secret} {after}", gap(random))
        }
        7 => format!("{}\r{}", word(random), word(random)),
        8 => format!("{}{}", word(random), gap(random)),
        _ => format!("{}{}{}", gap(random), word(random), gap(random)),
    }
}

/// The program's text, and the console that drew it.
fn stream(seed: u64) -> (String, Console) {
    let mut random = Random(seed);
    let mut text = String::new();
    for _ in 0..1 + random.below(30) {
        text.push_str(&line(&mut random));
        text.push('\n');
    }
    if random.below(2) == 0 {
        text.push_str("end");
    }
    // Some programs are drawn often, others in a few large frames.
    let rate = [3, 12, 60, 400][random.below(4)];
    let mut console = Console::new();
    for c in text.chars() {
        console.put(c);
        if random.below(rate) == 0 {
            console.frame();
        }
    }
    console.frame();
    (text, console)
}

/// Spaces at the end of a line are what ConPTY does not keep.
fn trimmed(lines: &[String]) -> Vec<&str> {
    lines.iter().map(|l| l.trim_end_matches(' ')).collect()
}

#[test]
fn frames_with_movements_upward_are_read_and_redacted_0() {
    check(0);
}

#[test]
fn frames_with_movements_upward_are_read_and_redacted_1() {
    check(1);
}

#[test]
fn frames_with_movements_upward_are_read_and_redacted_2() {
    check(2);
}

#[test]
fn frames_with_movements_upward_are_read_and_redacted_3() {
    check(3);
}

fn check(part: u64) {
    let mut upward = 0;
    for seed in part * STREAMS..(part + 1) * STREAMS {
        let (text, console) = stream(seed);
        let raw = console.out.as_bytes();
        let shown = read(raw, WINDOW);
        assert!(shown.unresolved.is_none(), "seed {seed}: {:?}", console.out);
        let pipe = normalise(text.as_bytes()).lines;
        assert_eq!(
            trimmed(&shown.lines),
            trimmed(&pipe),
            "seed {seed}: {:?}",
            console.out
        );
        let (out, want, _) = store(&[raw], &RULES, WINDOW);
        let stored = String::from_utf8_lossy(&out).into_owned();
        assert!(
            !stored.contains(LETTERS),
            "seed {seed}: {:?} is stored as {stored:?}",
            console.out
        );
        assert_eq!(
            trimmed(&read(&out, WINDOW).lines),
            trimmed(&want),
            "seed {seed}"
        );
        let size = 1 + Random(seed).below(40);
        let chunks: Vec<&[u8]> = raw.chunks(size).collect();
        assert_eq!(store(&chunks, &RULES, WINDOW).0, out, "seed {seed}");
        upward += console.upward;
    }
    println!("{upward} movements upward");
    assert!(upward > 1000, "only {upward} movements upward");
}
