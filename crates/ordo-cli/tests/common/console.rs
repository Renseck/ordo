//! `ordo console` on a PTY, as a human operates it.

use super::{Fixture, Pty};

/// The console, past its start screen.
pub fn console(f: &Fixture) -> Pty {
    let mut pty = f.pty_of(&["console"], 140, 40, &[]);
    pty.shows(&["start: done"]);
    pty.type_bytes(b"\r");
    pty.shows(&["[1 Needs you]"]);
    pty
}

/// Input that came within the 100 ms after a question is dropped (D141); a human is slower. On a
/// busy machine that moment takes 0.3 s, and nothing on the screen tells its end. This outlasts it
/// and no work of the console: wait on the screen for what is to be done.
pub fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(600));
}

/// The question for a document's hash, as the prompt line begins it.
pub const APPROVE: &str = "approve: type the first 8 hex digits";

/// What is typed behind the question that begins with `prompt`; `None` when it is not asked.
pub fn typed(screen: &str, prompt: &str) -> Option<String> {
    let at = screen.rfind(prompt)?;
    let (_, typed) = screen[at..].split_once(" >")?;
    Some(typed.lines().next().unwrap_or_default().trim().to_owned())
}

/// Waits until `prompt` is asked and nothing is typed behind it yet, and until keys count (D141).
pub fn asks(pty: &Pty, prompt: &str) -> String {
    let what = format!("{prompt:?} with nothing typed");
    let seen = pty.shows_that(&what, |text| typed(text, prompt).as_deref() == Some(""));
    pause();
    seen
}

/// Answers the question that begins with `prompt`. Enter goes only once the prompt line shows
/// `text`, so a question with nothing typed after this is another one, never this one still.
pub fn answer(pty: &mut Pty, prompt: &str, text: &str) {
    asks(pty, prompt);
    pty.type_bytes(text.as_bytes());
    // A long text shows its end only.
    let from = text.char_indices().rev().nth(7).map_or(0, |(at, _)| at);
    pty.shows_that(&format!("{text:?} typed behind {prompt:?}"), |screen| {
        typed(screen, prompt).is_some_and(|t| t.ends_with(&text[from..]))
    });
    pty.type_bytes(b"\r");
}

/// The first 8 digits of the hash in the view on the screen.
pub fn hash(pty: &mut Pty) -> String {
    asks(pty, APPROVE);
    // The end of the document has its hash.
    pty.type_bytes(b"\x1b[F");
    let text = pty.shows(&["document sha256: "]);
    let at = text.find("document sha256: ").unwrap_or_default() + 17;
    text[at..].chars().take(8).collect()
}

/// Goes to 2 Queue and presses Enter on the entry that `named` names.
pub fn enter(pty: &mut Pty, named: &str) {
    enter_in(pty, "2 Queue", named);
}

/// Goes to tab `tab` and presses Enter on the row that `named` names, once it is the selected
/// one: the list is read from disk every half second, and Enter is for what it shows. That
/// `named` is on the screen says nothing, for the header has the path of the test's folder.
pub fn enter_in(pty: &mut Pty, tab: &str, named: &str) {
    pty.type_bytes(&tab.as_bytes()[..1]);
    let open = format!("[{tab}]");
    let row = |l: &str| l.starts_with("> ") && l.contains(named);
    pty.shows_that(&format!("{named:?} selected in {tab}"), |text| {
        text.contains(&open) && text.lines().any(row)
    });
    pty.type_bytes(b"\r");
}

/// Opens the queued entry that `named` names and approves its document.
pub fn take(pty: &mut Pty, named: &str) {
    pause();
    enter(pty, named);
    approve(pty);
}

/// Answers the question for a document's hash with that hash, and waits until the console has
/// taken the answer: from then on `pause` is long enough for the next key.
pub fn approve(pty: &mut Pty) {
    let digits = hash(pty);
    answer(pty, APPROVE, &digits);
    pty.shows_that("the approval's question gone", |text| {
        typed(text, APPROVE).is_none()
    });
}

/// Closes the console, which nothing refuses now.
pub fn quit(pty: &mut Pty) {
    pause();
    pty.type_bytes(b"q");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}
