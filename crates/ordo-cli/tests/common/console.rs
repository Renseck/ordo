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

/// Input that came within the moment after a question is dropped; a human is slower.
pub fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

/// The first 8 digits of the hash in the view on the screen.
pub fn hash(pty: &mut Pty) -> String {
    pty.shows(&["approve: type the first 8 hex digits"]);
    pause();
    // The end of the document has its hash.
    pty.type_bytes(b"\x1b[F");
    let text = pty.shows(&["document sha256: "]);
    let at = text.find("document sha256: ").unwrap_or_default() + 17;
    text[at..].chars().take(8).collect()
}

/// Goes to 2 Queue and presses Enter on the entry that `named` names, once it is the selected
/// one: the list is read from disk every half second, and Enter is for what it shows. That
/// `named` is on the screen says nothing, for the header has the path of the test's folder.
pub fn enter(pty: &mut Pty, named: &str) {
    pty.type_bytes(b"2");
    let row = |l: &str| l.starts_with("> ") && l.contains(named);
    pty.shows_that(&format!("{named:?} selected in 2 Queue"), |text| {
        text.contains("[2 Queue]") && text.lines().any(row)
    });
    pty.type_bytes(b"\r");
}

/// Opens the queued entry that `named` names and approves its document.
pub fn take(pty: &mut Pty, named: &str) {
    pause();
    enter(pty, named);
    approve(pty);
}

/// Answers the question for a document's hash with that hash.
pub fn approve(pty: &mut Pty) {
    let digits = hash(pty);
    pty.type_line(&digits);
}

/// Answers the question that shows `prompt`.
pub fn answer(pty: &mut Pty, prompt: &str, text: &str) {
    pty.shows(&[prompt]);
    pause();
    pty.type_line(text);
}

/// Closes the console, which nothing refuses now.
pub fn quit(pty: &mut Pty) {
    pause();
    pty.type_bytes(b"q");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}
