//! The human, as the flows see them (D100): typed questions, and for each question the one rule
//! that says what an answer means. A client shows the prompt and returns the line that was
//! typed; it never decides. An answer carries the question's id, run and document sha256, and
//! an answer to another question is dropped, so a line typed for one run never approves
//! another.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use ordo_exec::stream::Stream;
use ordo_exec::syntax::Piece;
use ordo_model::refresh::RefreshDocument;
use ordo_model::{Dialect, ProjectConfig};
use ordo_store::cancel::FinallyStep;

use crate::requests::Cancelled;

/// Where a client shows text for a human. The text is already safe for a terminal (D110).
pub trait Sink {
    /// Shows `text` (line mode: stdout).
    fn out(&mut self, text: &str);
    /// Shows `text` as a diagnostic (line mode: stderr).
    fn err(&mut self, text: &str);
    /// Shows, on a line of its own behind `label`, the sha256 whose first 8 digits the next question
    /// asks for. A client may mark them; it changes no character (D198).
    fn document_hash(&mut self, label: &str, sha256: &str) {
        self.out(&format!("{label}: {sha256}\n"));
    }
    /// Shows a script inside a document. A client may colour and number it; it changes no
    /// character (D207). There is no default: a sink that hands the text on as plain text says so,
    /// and one that wraps another sink cannot lose the script without anybody noticing (D210).
    fn script(&mut self, script: &ScriptText<'_>);
}

/// A step text or a parser script text inside a document (D210): the code that prints the
/// document says where it is and in which dialect, so that no client looks for it in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptText<'a> {
    /// The dialect of the executor that runs it.
    pub dialect: Dialect,
    /// The text as it runs, not yet safe for a terminal.
    pub text: &'a str,
    /// How many lines come before the script's line 1: those of the preamble.
    pub numbered_from: usize,
}

impl<'a> ScriptText<'a> {
    /// A step text as ordo makes it: the preamble, and the script behind its separator.
    pub fn step(dialect: Dialect, text: &'a str) -> ScriptText<'a> {
        ScriptText {
            dialect,
            text,
            numbered_from: ordo_exec::preamble::lines_before_the_script(text),
        }
    }

    /// The text as plain text, safe for a terminal (D110): what a client without colours shows.
    pub fn shown(&self) -> String {
        ordo_exec::visible::text(self.text)
    }

    /// The script as a region of a document that has `before` already, with the text that it adds
    /// to the document. None when the script does not take whole lines there: then a client has
    /// no rows that are the script's alone.
    pub fn region(&self, before: &str) -> Option<(String, Region)> {
        let shown = self.shown();
        let whole_lines = before.is_empty() || before.ends_with('\n');
        if !whole_lines || !shown.ends_with('\n') {
            return None;
        }
        let mut lines = ordo_exec::syntax::lines(self.dialect, self.text);
        // The text ends with a line end, so the last line is the empty one behind it.
        lines.pop();
        let region = Region {
            at: before.len()..before.len() + shown.len(),
            numbered_from: self.numbered_from,
            lines,
        };
        Some((shown, region))
    }
}

/// A script inside a document that a client keeps as text: where it is, and what its pieces are
/// (D207, D210).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// The bytes of the document's text that are the script: whole lines, each with its end.
    pub at: Range<usize>,
    /// How many of its lines come before the script's line 1.
    pub numbered_from: usize,
    /// Its lines as pieces. The pieces of a line, joined, are that line of the text.
    pub lines: Vec<Vec<Piece>>,
}

/// The document that a question is about: its text exactly as line mode prints it without
/// colours, and the scripts in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// The text.
    pub text: String,
    /// The scripts in it, in their order.
    pub scripts: std::sync::Arc<Vec<Region>>,
}

/// What a prompt got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A line, without its line ending.
    Text(String),
    /// Ctrl-C.
    Interrupt,
    /// The input closed.
    Eof,
    /// The question was withdrawn: a cancel request was applied to the run (D107).
    Requested,
    /// The view of a recovery offer was closed: the offer stays open (D127). A client sends it
    /// to no other question.
    Left,
}

/// What the human wants of a flow that asks nothing right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupt {
    /// Nothing.
    No,
    /// Ctrl-C: the flow asks what it means.
    Pressed,
    /// The client already asked, and the human said that the run is to be cancelled.
    Confirmed,
}

/// Where a flow is, for a client that shows more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// The entry is taken, or the start under way; no question was asked yet.
    Taken,
    /// The input form is open.
    Form,
    /// A choices command is offered or runs.
    Choices,
    /// The approval view is open.
    Approval,
    /// The run is approved, and between steps or waiting for locks or an answer.
    Run,
    /// A step's process runs.
    Step {
        /// The step.
        id: String,
        /// Whether its executor is remote: killed, its outcome is not known.
        remote: bool,
    },
    /// This tty step waits for the terminal, with nothing of it started (D104).
    Terminal {
        /// The step.
        id: String,
    },
    /// It waits for the end of a blackout window; an interrupt asks what to do about that.
    Blackout,
    /// The flow failed and its run has no end: the run is repaired now (D128).
    Repair,
}

/// What a question is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The run approval: the short hash of the approval document.
    RunHash,
    /// An approve step: the short hash of the step document (D29).
    StepHash,
    /// Yes or no.
    YesNo,
    /// What to cancel of a refresh: this run, all of it, or nothing (D152).
    Cancel,
    /// A finally offer, yes or no: a cancel request never answers it (D107).
    Finally,
    /// A note; empty means no.
    Note,
    /// An input's value or choice (D35).
    Input,
    /// An entry of the queue.
    Pick,
    /// What to do about a blackout window (D49).
    Blackout,
}

/// What a question is about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subject {
    /// The run, when there is one.
    pub run: Option<String>,
    /// The sha256 of the document shown, for the hash questions.
    pub sha256: Option<String>,
}

impl Subject {
    /// About no run.
    pub fn none() -> Subject {
        Subject::default()
    }

    /// About `run`.
    pub fn run(run: &str) -> Subject {
        Subject {
            run: Some(run.to_owned()),
            sha256: None,
        }
    }

    /// About the document with `sha256` of `run`.
    pub fn document(run: &str, sha256: &str) -> Subject {
        Subject {
            run: Some(run.to_owned()),
            sha256: Some(sha256.to_owned()),
        }
    }
}

/// One question to the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Unique in this process.
    pub id: u64,
    /// What it is for.
    pub kind: Kind,
    /// What it is about.
    pub subject: Subject,
    /// The prompt, safe for a terminal; a leading `\r\n` leaves the line a step's output is on.
    pub prompt: String,
}

impl Question {
    /// The answer `line` to this question.
    pub fn answer(&self, line: Line) -> Answer {
        Answer {
            id: self.id,
            subject: self.subject.clone(),
            line,
        }
    }
}

/// The human's answer to one question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    id: u64,
    subject: Subject,
    line: Line,
}

/// A client's side of the conversation.
pub trait Human: Sink {
    /// Shows the question and waits for its answer ([`Question::answer`]). While it waits it
    /// calls `stop` at least every 100 ms, and answers [`Line::Requested`] once that is true.
    fn ask(&mut self, question: &Question, stop: &mut dyn FnMut() -> bool) -> Answer;

    /// What the human wants since the last call, while no question was open; clears it.
    fn interrupted(&mut self) -> Interrupt;

    /// A running pipe step's output, filtered (D110).
    fn live(&mut self, stream: Stream, text: &str);

    /// Whether the client's runs share one terminal: then a tty step waits for it (D104).
    fn shares_terminal(&self) -> bool {
        false
    }

    /// Whether the human gave this flow the terminal, and it did not give it back.
    fn has_terminal(&mut self) -> bool {
        true
    }

    /// The flow gives it back.
    fn release_terminal(&mut self) {}

    /// Gives the terminal to a tty step (spec 9.2): `step` names its run, number and id.
    fn enter_passthrough(&mut self, step: &str);

    /// Takes the terminal back; the step ended with `rc`, when it has one.
    fn leave_passthrough(&mut self, rc: Option<i32>);

    /// Writes a tty step's bytes to the terminal as they are.
    fn write_passthrough(&mut self, bytes: &[u8]);

    /// The keystrokes typed since the last call; never recorded (hard rule 7).
    fn passthrough_keys(&mut self) -> Option<Vec<u8>>;

    /// The flow is now here.
    fn phase(&mut self, _phase: Phase) {}

    /// The flow goes on with this copy of the definitions (D129): what it writes from here on is
    /// kept under the redaction rules of that copy.
    fn definitions(&mut self, _config: &ProjectConfig) {}

    /// What is shown from here on, until it is called with `false`, is the document the next
    /// question is about.
    fn view(&mut self, _on: bool) {}

    /// `run` is now at this finally step, or at none: a cancel request must name it (D107).
    fn at_finally(&mut self, _run: &str, _step: Option<FinallyStep>) {}

    /// In a refresh: `run` is the one whose turn it is now, or none is.
    fn at_run(&mut self, _run: Option<&str>) {}

    /// The human approved this refresh: its runs start now, one after another.
    fn refreshes(&mut self, _document: &RefreshDocument) {}

    /// Whether the human cancelled the whole refresh while no question of the flow was open.
    fn all_cancelled(&self) -> bool {
        false
    }

    /// One run of the document that the open question is about, in full. The question stays about the
    /// document.
    fn in_full(&mut self, _title: &str, text: &str) {
        self.view(true);
        self.out(text);
        self.view(false);
    }

    /// Whether a cancel request for `run` was taken and applies now. A client does not
    /// implement this or the next two: the flows' own wrapper does.
    fn cancel_request(&mut self, run: &str) -> bool {
        let _ = run;
        false
    }

    /// Notes that the human cancelled `run`, for its record.
    fn cancelled(&mut self, run: &str) {
        let _ = run;
    }

    /// In a refresh: what to ask when `run` is to be cancelled, which offers the whole refresh too.
    fn cancel_in_refresh(&self, run: &str) -> Option<String> {
        let _ = run;
        None
    }

    /// Notes that the human cancelled the whole refresh: no other run of it starts (D152).
    fn cancel_refresh(&mut self) {}

    /// How `run` was cancelled, if it was.
    fn cancel_of(&self, run: &str) -> Option<Cancelled> {
        let _ = run;
        None
    }
}

/// The operator, for approvals and releases.
pub fn operator() -> String {
    let user = crate::ctx::var("USERNAME")
        .or_else(|| crate::ctx::var("USER"))
        .unwrap_or_else(|| "unknown".into());
    format!("{user} (operator client, tty)")
}

/// A question of its own number.
pub(crate) fn question(kind: Kind, subject: &Subject, prompt: &str) -> Question {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    // The leading line break is ordo's own; the rest may name something untrusted (D110).
    let (lead, rest) = match prompt.strip_prefix("\r\n") {
        Some(rest) => ("\r\n", rest),
        None => ("", prompt),
    };
    Question {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        kind,
        subject: subject.clone(),
        prompt: format!("{lead}{}", ordo_exec::visible::field(rest)),
    }
}

/// Asks until the answer is to this question.
pub(crate) fn ask(human: &mut dyn Human, kind: Kind, subject: &Subject, prompt: &str) -> Line {
    let question = question(kind, subject, prompt);
    loop {
        let answer = human.ask(&question, &mut || false);
        if answer.id == question.id && answer.subject == question.subject {
            return answer.line;
        }
    }
}

/// What the human said to a yes/no question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum YesNo {
    /// `y` or `yes`.
    Yes,
    /// Anything else.
    No,
    /// Ctrl-C or end of input.
    Stop,
}

/// Asks a yes/no question.
pub(crate) fn yes_no(human: &mut dyn Human, kind: Kind, subject: &Subject, prompt: &str) -> YesNo {
    match ask(human, kind, subject, prompt) {
        Line::Text(t) if matches!(t.trim(), "y" | "Y" | "yes") => YesNo::Yes,
        Line::Text(_) => YesNo::No,
        Line::Interrupt | Line::Eof | Line::Requested | Line::Left => YesNo::Stop,
    }
}

/// Asks a yes/no question; anything but `y` or `yes` is no.
pub(crate) fn yes(human: &mut dyn Human, subject: &Subject, prompt: &str) -> bool {
    yes_no(human, Kind::YesNo, subject, prompt) == YesNo::Yes
}

/// A yes/no question about no run, for a command outside the flows (`ordo cancel`).
pub fn ask_yes(human: &mut dyn Human, prompt: &str) -> bool {
    yes(human, &Subject::none(), prompt)
}

/// After Ctrl-C: whether to cancel `run`. A request that arrives meanwhile is a yes. In a refresh the
/// question is another one, and `a` cancels the runs that did not start too (D152).
pub(crate) fn confirm_cancel(human: &mut dyn Human, run: &str, prompt: &str) -> bool {
    let whole = human.cancel_in_refresh(run);
    let (kind, prompt) = match &whole {
        // On a line of its own when a step's output may be on this one.
        Some(q) if prompt.starts_with("\r\n") => (Kind::Cancel, format!("\r\n{q}")),
        Some(q) => (Kind::Cancel, q.clone()),
        None => (Kind::YesNo, prompt.to_owned()),
    };
    match ask(human, kind, &Subject::run(run), &prompt) {
        Line::Text(t) if matches!(t.trim(), "y" | "Y" | "yes") => {
            human.cancelled(run);
            true
        }
        Line::Text(t) if whole.is_some() && t.trim() == "a" => {
            human.cancel_refresh();
            human.cancelled(run);
            true
        }
        Line::Requested => true,
        Line::Text(_) | Line::Interrupt | Line::Eof | Line::Left => false,
    }
}

/// Whether the human wants `run` cancelled now, asking with `prompt` when the client did not.
pub(crate) fn wants_cancel(human: &mut dyn Human, run: &str, prompt: &str) -> bool {
    match human.interrupted() {
        Interrupt::No => false,
        Interrupt::Pressed => confirm_cancel(human, run, prompt),
        Interrupt::Confirmed => {
            human.cancelled(run);
            true
        }
    }
}

/// What the human said to a request for a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Note {
    /// The note, trimmed, not empty.
    Text(String),
    /// Nothing but spaces.
    Empty,
    /// Ctrl-C, or a cancel request.
    Interrupt,
    /// End of input.
    Eof,
}

/// Asks for a note.
pub(crate) fn note(human: &mut dyn Human, subject: &Subject, prompt: &str) -> Note {
    match ask(human, Kind::Note, subject, prompt) {
        Line::Text(t) if t.trim().is_empty() => Note::Empty,
        Line::Text(t) => Note::Text(t.trim().to_owned()),
        Line::Interrupt | Line::Requested | Line::Left => Note::Interrupt,
        Line::Eof => Note::Eof,
    }
}

/// What the human said to a hash question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Approval {
    /// The document's first 8 hex digits.
    Approved,
    /// `n`, or end of input.
    Declined,
    /// Ctrl-C, or a cancel request.
    Interrupt,
    /// The view was closed without an answer (a recovery offer).
    Left,
}

/// Asks for the first 8 hex digits of the document sha256 `subject` names, or `n`; anything
/// else prints `wrong` and asks again. With `sha256` missing there is nothing that approves
/// (D29: an output changed).
pub(crate) fn hash(
    human: &mut dyn Human,
    kind: Kind,
    subject: &Subject,
    prompt: &str,
    wrong: &str,
) -> Approval {
    let short = subject.sha256.as_deref().and_then(|s| s.get(..8));
    loop {
        match ask(human, kind, subject, prompt) {
            Line::Text(t) if Some(t.trim()) == short => return Approval::Approved,
            Line::Text(t) if matches!(t.trim(), "n" | "N" | "no") => return Approval::Declined,
            Line::Text(_) => crate::out::say!(human, "{wrong}"),
            Line::Interrupt | Line::Requested => return Approval::Interrupt,
            Line::Eof => return Approval::Declined,
            Line::Left => return Approval::Left,
        }
    }
}

/// The run approval: the short hash of the approval document of `run`.
pub(crate) fn approve_run(human: &mut dyn Human, run: &str, sha256: &str) -> bool {
    ask_run(human, run, sha256) == Approval::Approved
}

/// The same question, with every answer told apart.
pub(crate) fn ask_run(human: &mut dyn Human, run: &str, sha256: &str) -> Approval {
    hash(
        human,
        Kind::RunHash,
        &Subject::document(run, sha256),
        "approve: type the first 8 hex digits of the document sha256, or n to decline: ",
        "that is not the document's hash",
    )
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    type Reply = Box<dyn Fn(&Question) -> Answer>;

    /// A client that answers from a script; each entry says how to build the answer.
    #[derive(Default)]
    struct Script {
        answers: VecDeque<Reply>,
        shown: String,
        asked: usize,
    }

    impl Script {
        fn then(mut self, f: impl Fn(&Question) -> Answer + 'static) -> Script {
            self.answers.push_back(Box::new(f));
            self
        }

        fn line(self, line: Line) -> Script {
            self.then(move |q| q.answer(line.clone()))
        }

        fn text(self, text: &str) -> Script {
            self.line(Line::Text(text.to_owned()))
        }
    }

    impl Sink for Script {
        fn script(&mut self, script: &crate::human::ScriptText<'_>) {
            self.out(&script.shown());
        }

        fn out(&mut self, text: &str) {
            self.shown.push_str(text);
        }
        fn err(&mut self, _: &str) {}
    }

    impl Human for Script {
        fn ask(&mut self, q: &Question, _: &mut dyn FnMut() -> bool) -> Answer {
            self.asked += 1;
            match self.answers.pop_front() {
                Some(f) => f(q),
                None => q.answer(Line::Eof),
            }
        }
        fn interrupted(&mut self) -> Interrupt {
            Interrupt::No
        }
        fn live(&mut self, _: Stream, _: &str) {}
        fn enter_passthrough(&mut self, _: &str) {}
        fn leave_passthrough(&mut self, _: Option<i32>) {}
        fn write_passthrough(&mut self, _: &[u8]) {}
        fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
            None
        }
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn an_answer_to_another_question_never_approves_d100() {
        let typed = || Line::Text(SHA[..8].to_owned());
        let other_id = move |q: &Question| Answer {
            id: q.id + 1,
            ..q.answer(typed())
        };
        let other_run = move |q: &Question| Answer {
            subject: Subject::document("r-other", SHA),
            ..q.answer(typed())
        };
        let other_doc = move |q: &Question| Answer {
            subject: Subject::document("r-1", &SHA.replace('0', "f")),
            ..q.answer(typed())
        };
        let mut h = Script::default()
            .then(other_id)
            .then(other_run)
            .then(other_doc)
            .text("n");
        assert!(!approve_run(&mut h, "r-1", SHA));
        assert_eq!(h.asked, 4);
        let mut h = Script::default().text(&SHA[..8]);
        assert!(approve_run(&mut h, "r-1", SHA));
    }

    #[test]
    fn only_the_first_eight_digits_approve() {
        let mut h = Script::default()
            .text("0123456")
            .text(SHA)
            .text("y")
            .text("");
        assert!(!approve_run(&mut h, "r-1", SHA));
        assert_eq!(h.shown.matches("not the document's hash").count(), 4);
        for line in [Line::Interrupt, Line::Eof] {
            assert!(!approve_run(&mut Script::default().line(line), "r-1", SHA));
        }
    }

    #[test]
    fn without_a_hash_to_type_nothing_approves_d29() {
        let mut h = Script::default().text("").text(&SHA[..8]).text("no");
        let got = hash(&mut h, Kind::StepHash, &Subject::run("r-1"), "p", "wrong");
        assert_eq!(got, Approval::Declined);
        assert_eq!(h.asked, 3);
    }

    #[test]
    fn yes_is_only_yes_and_a_note_is_never_blank() {
        for (text, want) in [
            ("y", true),
            ("Y ", true),
            ("yes", true),
            ("", false),
            ("yep", false),
        ] {
            let got = yes(&mut Script::default().text(text), &Subject::none(), "?");
            assert_eq!(got, want, "{text:?}");
        }
        let mut h = Script::default().text("  ").text(" fine ");
        assert_eq!(note(&mut h, &Subject::none(), "?"), Note::Empty);
        assert_eq!(
            note(&mut h, &Subject::none(), "?"),
            Note::Text("fine".into())
        );
    }

    #[test]
    fn a_prompt_is_one_safe_line_after_its_own_line_break_d110() {
        let mut h = Script::default().then(|q| {
            assert_eq!(q.prompt, "\r\na\\nb\\x1b[2J? ");
            q.answer(Line::Eof)
        });
        assert!(!yes(&mut h, &Subject::none(), "\r\na\nb\u{1b}[2J? "));
    }
}
