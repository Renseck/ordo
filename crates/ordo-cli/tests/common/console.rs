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

/// Opens the queued entry that `named` names and approves its document.
pub fn take(pty: &mut Pty, named: &str) {
    pause();
    pty.type_bytes(b"2");
    pty.shows(&["[2 Queue]", named]);
    pty.type_bytes(b"\r");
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
