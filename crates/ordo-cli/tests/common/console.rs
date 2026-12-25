//! `ordo console` on a PTY, as a human operates it.
//!
//! The console drops input that comes too soon after a question (D141), and nothing on the screen
//! tells when that moment is over. So a key is sent together with what proves its effect, and sent
//! again while the screen still is as it was before the key.

use std::time::{Duration, Instant};

use super::{Fixture, Pty};

/// How often a key is sent at most.
const SENDS: usize = 3;

/// How long the effect of a key may take before it is sent again.
const EFFECT: Duration = Duration::from_secs(3);

/// The console, past its start screen.
pub fn console(f: &Fixture) -> Pty {
    let mut pty = f.pty_of(&["console"], 140, 40, &[]);
    start(&mut pty);
    pty
}

/// Leaves the start screen once the start is done.
pub fn start(pty: &mut Pty) {
    pty.shows(&["start: done"]);
    let still = |text: &str| text.contains("start: done");
    press(pty, b"\r", "[1 Needs you]", still);
}

/// A human's moment after a question, with which a key counts at the first try on all but a very
/// slow machine.
pub fn pause() {
    std::thread::sleep(Duration::from_millis(600));
}

/// Sends `bytes` until `shown` is on the screen: again only while the screen is `as_before`.
pub fn press(pty: &mut Pty, bytes: &[u8], shown: &str, as_before: impl Fn(&str) -> bool) {
    let what = format!("{shown:?}");
    press_until(pty, bytes, &what, |text| text.contains(shown), as_before);
}

/// Sends `bytes` until the screen is as `done` wants it, which `what` names: again only while the
/// screen is `as_before`, and [`SENDS`] times at most.
pub fn press_until(
    pty: &mut Pty,
    bytes: &[u8],
    what: &str,
    done: impl Fn(&str) -> bool,
    as_before: impl Fn(&str) -> bool,
) {
    pause();
    for sent in 1..=SENDS {
        pty.type_bytes(bytes);
        let until = Instant::now() + EFFECT;
        while Instant::now() < until {
            if done(&pty.screen().text()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if sent == SENDS || !as_before(&pty.screen().text()) {
            break;
        }
        repeats(what);
    }
    pty.shows_that(what, done);
}

/// Tells that a key is sent again. Past libtest, which shows nothing that a green test prints:
/// `tools/dev.ps1` counts these lines.
fn repeats(what: &str) {
    use std::io::Write;
    let thread = std::thread::current();
    let test = thread.name().unwrap_or("?");
    let line = format!("key repeated: {test}: {what}\n");
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// The question for a document's hash, as the prompt line begins it.
pub const APPROVE: &str = "approve: type the first 8 hex digits";

/// What is typed behind the question that begins with `prompt`; `None` when it is not asked.
pub fn typed(screen: &str, prompt: &str) -> Option<String> {
    let at = screen.rfind(prompt)?;
    let (_, typed) = screen[at..].split_once(" >")?;
    Some(typed.lines().next().unwrap_or_default().trim().to_owned())
}

/// Whether the question that begins with `prompt` is asked and nothing is typed behind it.
pub fn blank(screen: &str, prompt: &str) -> bool {
    typed(screen, prompt).as_deref() == Some("")
}

/// Waits until `prompt` is asked and nothing is typed behind it yet.
pub fn asks(pty: &Pty, prompt: &str) -> String {
    let what = format!("{prompt:?} with nothing typed");
    pty.shows_that(&what, |text| blank(text, prompt))
}

/// Waits until keys count at the question that begins with `prompt`: a letter is typed until it is
/// there, and erased. One letter, for every dropped key makes the console drop for longer.
pub fn counts(pty: &mut Pty, prompt: &str) {
    asks(pty, prompt);
    press_until(
        pty,
        b"x",
        &format!("a letter typed behind {prompt:?}"),
        |screen| typed(screen, prompt).as_deref() == Some("x"),
        |screen| blank(screen, prompt),
    );
    pty.type_bytes(b"\x7f");
    asks(pty, prompt);
}

/// Answers the question that begins with `prompt`. Enter goes only once the prompt line shows
/// `text`, so a question with nothing typed after this is another one, never this one still.
pub fn answer(pty: &mut Pty, prompt: &str, text: &str) {
    counts(pty, prompt);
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
    let label = "document sha256: ";
    press(pty, b"\x1b[F", label, |text| blank(text, APPROVE));
    let text = pty.shows(&[label]);
    let at = text.find(label).unwrap_or_default() + label.len();
    text[at..].chars().take(8).collect()
}

/// Whether the row that `named` names is the selected one.
pub fn selected(screen: &str, named: &str) -> bool {
    let row = |l: &str| l.starts_with("> ") && l.contains(named);
    screen.lines().any(row)
}

/// Opens tab `tab`, and closes the view that lies on it.
pub fn go(pty: &mut Pty, tab: &str) {
    let open = format!("[{tab}]");
    let key = &tab.as_bytes()[..1];
    let done = |text: &str| text.contains(&open) && !viewing(text);
    press_until(pty, key, &format!("{open} without a view"), done, |_| true);
}

/// Whether a view is open: only then Esc is among the keys at the bottom.
pub fn viewing(screen: &str) -> bool {
    screen.contains("Esc ")
}

/// Closes the view on the screen, if there is one.
pub fn close(pty: &mut Pty) {
    press_until(pty, b"\x1b", "no view open", |text| !viewing(text), viewing);
}

/// Goes to 2 Queue and presses Enter on the entry that `named` names.
pub fn enter(pty: &mut Pty, named: &str) {
    enter_in(pty, "2 Queue", named);
}

/// Goes to tab `tab` and presses Enter on the row that `named` names, once it is the selected
/// one: the list is read from disk every half second, and Enter is for what it shows. That
/// `named` is on the screen says nothing, for the header has the path of the test's folder.
pub fn enter_in(pty: &mut Pty, tab: &str, named: &str) {
    go(pty, tab);
    pty.shows_that(&format!("{named:?} selected in {tab}"), |text| {
        selected(text, named)
    });
    let still = |text: &str| selected(text, named);
    let what = format!("{named:?} opened");
    press_until(pty, b"\r", &what, |text| !still(text), still);
}

/// Presses Enter on the queued entry that `named` names, which is refused with `why`.
pub fn refused(pty: &mut Pty, named: &str, why: &str) {
    go(pty, "2 Queue");
    pty.shows_that(&format!("{named:?} selected"), |text| selected(text, named));
    press(pty, b"\r", why, |text| selected(text, named));
}

/// Opens the queued entry that `named` names and approves its document.
pub fn take(pty: &mut Pty, named: &str) {
    enter(pty, named);
    approve(pty);
}

/// Answers the question for a document's hash with that hash, and waits until the console has
/// taken the answer.
pub fn approve(pty: &mut Pty) {
    let digits = hash(pty);
    answer(pty, APPROVE, &digits);
    pty.shows_that("the approval's question gone", |text| {
        typed(text, APPROVE).is_none()
    });
}

/// Closes the console, which nothing refuses now.
pub fn quit(pty: &mut Pty) {
    quit_by(pty, b"q");
}

/// The same with the key `bytes`.
pub fn quit_by(pty: &mut Pty, bytes: &[u8]) {
    pause();
    for sent in 1..=SENDS {
        pty.type_bytes(bytes);
        if sent == SENDS || pty.ends_within(EFFECT) {
            break;
        }
        repeats("the console closed");
    }
    assert_eq!(pty.wait(), 0, "{}", pty.text());
}
