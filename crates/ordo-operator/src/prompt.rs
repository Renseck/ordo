//! The console's one prompt line (spec 17.2, 17.4): what is typed for the active question. A
//! switch to another question clears it, and nothing typed before a question was on the screen
//! ever answers it.

use crate::human::Line;

/// The prompt line. What it holds is never logged or written (hard rule 7).
#[derive(Default)]
pub struct Prompt {
    question: Option<u64>,
    /// The question is on the screen and older input is gone.
    ready: bool,
    text: String,
}

impl Prompt {
    /// The active question is this one now, by its id. Called before every frame is drawn.
    pub fn follow(&mut self, active: Option<u64>) {
        if self.question != active {
            self.question = active;
            self.ready = false;
            self.text.clear();
        }
    }

    /// The frame with the question was drawn. The first time, `discard` drops every key and
    /// paste that waits: they were typed before the human could see it.
    pub fn drawn(&mut self, discard: impl FnOnce()) {
        if self.question.is_some() && !self.ready {
            discard();
            self.ready = true;
        }
    }

    /// Clears what was typed (the screen got too small).
    pub fn clear(&mut self) {
        self.text.clear();
    }

    /// What was typed so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Typed or pasted text. The first line break ends the line and gives the question's id
    /// with it; what a paste has after that is dropped, it was not typed for the next question.
    pub fn insert(&mut self, text: &str) -> Option<(u64, Line)> {
        let id = self.question.filter(|_| self.ready)?;
        let (line, ended) = match text.split_once(['\r', '\n']) {
            Some((line, _)) => (line, true),
            None => (text, false),
        };
        self.text.extend(line.chars().filter(|c| !c.is_control()));
        ended.then(|| self.end(id, Line::Text))
    }

    /// Backspace.
    pub fn erase(&mut self) {
        if self.ready {
            self.text.pop();
        }
    }

    /// An answer that is no text: Ctrl-C, or the view was left.
    pub fn give(&mut self, line: Line) -> Option<(u64, Line)> {
        let id = self.question.filter(|_| self.ready)?;
        Some(self.end(id, |_| line))
    }

    fn end(&mut self, id: u64, line: impl FnOnce(String) -> Line) -> (u64, Line) {
        // Not ready again before the next frame: a second Enter answers nothing.
        self.ready = false;
        (id, line(std::mem::take(&mut self.text)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(id: u64) -> Prompt {
        let mut p = Prompt::default();
        p.follow(Some(id));
        p.drawn(|| {});
        p
    }

    #[test]
    fn input_from_before_the_question_was_drawn_never_answers_it() {
        let mut p = Prompt::default();
        assert_eq!(p.insert("y\n"), None);
        p.follow(Some(1));
        assert_eq!(p.insert("y\n"), None, "not drawn yet");
        let mut waiting = vec!["y", "\n"];
        p.drawn(|| waiting.clear());
        assert!(waiting.is_empty());
        waiting.push("y");
        p.drawn(|| waiting.clear());
        assert_eq!(waiting, ["y"], "typed after it was drawn");
        assert_eq!(p.insert("y"), None);
        assert_eq!(p.insert("\r"), Some((1, Line::Text("y".into()))));
        assert_eq!(p.insert("\r"), None, "one line, one answer");
    }

    #[test]
    fn a_switch_clears_what_was_typed() {
        let mut p = shown(1);
        p.insert("0123ab");
        p.follow(Some(1));
        assert_eq!(p.text(), "0123ab");
        p.follow(Some(2));
        assert_eq!(p.text(), "");
        p.drawn(|| {});
        p.follow(Some(1));
        p.drawn(|| {});
        assert_eq!(p.insert("\n"), Some((1, Line::Text(String::new()))));
    }

    #[test]
    fn a_paste_answers_the_shown_question_and_only_that_one() {
        let mut p = shown(1);
        let got = p.insert("0123abcd\r\ny\r\n");
        assert_eq!(got, Some((1, Line::Text("0123abcd".into()))));
        p.follow(Some(2));
        p.drawn(|| {});
        assert_eq!(p.text(), "");
        assert_eq!(p.insert("a\u{1b}\tb"), None);
        p.erase();
        assert_eq!(p.text(), "a");
        assert_eq!(p.give(Line::Interrupt), Some((2, Line::Interrupt)));
        assert_eq!(p.text(), "");
    }
}
