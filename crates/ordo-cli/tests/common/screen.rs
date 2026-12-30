//! What a terminal shows after the bytes that were written to it: enough of one for ratatui's
//! and ConPTY's output. Every character counts as one column.

/// A terminal's screen.
pub struct Screen {
    rows: Vec<Vec<char>>,
    row: usize,
    col: usize,
    /// Whether the alternate screen is on.
    pub alternate: bool,
    /// Whether the cursor is shown.
    pub cursor: bool,
    /// The main screen and its cursor, while the alternate one is on.
    main: Option<(Vec<Vec<char>>, usize, usize)>,
}

impl Screen {
    /// The screen of this size after `bytes`.
    pub fn after(bytes: &[u8], width: usize, height: usize) -> Screen {
        let mut s = Screen {
            rows: vec![vec![' '; width]; height],
            row: 0,
            col: 0,
            alternate: false,
            cursor: true,
            main: None,
        };
        let text = String::from_utf8_lossy(bytes);
        let mut rest = text.chars();
        while let Some(c) = rest.next() {
            match c {
                '\u{1b}' => s.escape(&mut rest),
                '\r' => s.col = 0,
                '\n' => s.down(),
                '\u{8}' => s.col = s.col.saturating_sub(1),
                c if c.is_control() => {}
                c => s.put(c),
            }
        }
        s
    }

    /// Its lines, without the spaces at their ends.
    pub fn text(&self) -> String {
        let line = |r: &Vec<char>| r.iter().collect::<String>().trim_end().to_owned();
        self.rows.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    fn put(&mut self, c: char) {
        if self.col >= self.rows[0].len() {
            self.col = 0;
            self.down();
        }
        self.rows[self.row][self.col] = c;
        self.col += 1;
    }

    fn down(&mut self) {
        if self.row + 1 < self.rows.len() {
            self.row += 1;
            return;
        }
        let empty = vec![' '; self.rows[0].len()];
        self.rows.remove(0);
        self.rows.push(empty);
    }

    fn escape(&mut self, rest: &mut std::str::Chars) {
        match rest.next() {
            Some('[') => self.control(rest),
            // An OSC ends with BEL or ESC \.
            Some(']') => {
                while let Some(c) = rest.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && rest.next() == Some('\\')) {
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    fn control(&mut self, rest: &mut std::str::Chars) {
        let mut args = String::new();
        let end = loop {
            match rest.next() {
                Some(c) if ('@'..='~').contains(&c) => break c,
                Some(c) => args.push(c),
                None => return,
            }
        };
        let number = |n: usize| args.split(';').nth(n).and_then(|a| a.parse().ok());
        let count = number(0).unwrap_or(1).max(1);
        let (width, height) = (self.rows[0].len(), self.rows.len());
        let here = self.row * width + self.col.min(width - 1);
        let line = self.row * width;
        match end {
            'H' | 'f' => {
                self.row = (count - 1).min(height - 1);
                self.col = (number(1).unwrap_or(1).max(1) - 1).min(width - 1);
            }
            'A' => self.row = self.row.saturating_sub(count),
            'B' => self.row = (self.row + count).min(height - 1),
            'C' => self.col = (self.col + count).min(width - 1),
            'D' => self.col = self.col.saturating_sub(count),
            'G' => self.col = (count - 1).min(width - 1),
            'd' => self.row = (count - 1).min(height - 1),
            'X' => self.blank(here, (here + count).min(line + width)),
            'K' => match number(0).unwrap_or(0) {
                0 => self.blank(here, line + width),
                1 => self.blank(line, here + 1),
                _ => self.blank(line, line + width),
            },
            'J' => match number(0).unwrap_or(0) {
                0 => self.blank(here, width * height),
                1 => self.blank(0, here + 1),
                _ => self.blank(0, width * height),
            },
            'h' | 'l' => match args.as_str() {
                "?1049" => self.switch(end == 'h'),
                "?25" => self.cursor = end == 'h',
                _ => {}
            },
            _ => {}
        }
    }

    /// To the alternate screen, which is empty then, or back to the main one as it was left.
    fn switch(&mut self, alternate: bool) {
        if alternate == self.alternate {
            return;
        }
        self.alternate = alternate;
        if let Some((rows, row, col)) = self.main.take() {
            (self.rows, self.row, self.col) = (rows, row, col);
            return;
        }
        self.main = Some((self.rows.clone(), self.row, self.col));
        self.blank(0, self.rows.len() * self.rows[0].len());
    }

    fn blank(&mut self, from: usize, to: usize) {
        let width = self.rows[0].len();
        for at in from..to {
            self.rows[at / width][at % width] = ' ';
        }
    }
}
