//! The terminal of the console while a tty step has it (D113; spec 9.2). The step's flow writes
//! to it from its own thread; the thread that draws hands over the screen, brings the keys, and
//! takes the screen back when the human has read the end.

use std::io::{Write, stdout};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ordo_exec::visible::field;
use ordo_operator::supervisor::Tty;

#[cfg(any(windows, test))]
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::quiet::QUIET;

/// What a program can leave behind: its alternate screen, a style, a hidden cursor (V38).
const RESET: &str = "\x1b[?1049l\x1b[0m\x1b[?25h";
const LOOK: Duration = Duration::from_millis(20);

/// Where the hand-over is.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Stage {
    /// The console has the terminal.
    #[default]
    Console,
    /// This step waits until the console is off the screen.
    Wanted(String),
    /// The step has it.
    Step(String),
    /// The step ended then, with this rc; its last output is still on the screen.
    Ended(String, Option<i32>, Instant),
}

#[derive(Default)]
struct State {
    stage: Stage,
    keys: Vec<u8>,
}

/// The terminal, as the flow of a tty step gets it.
#[derive(Default)]
pub(crate) struct Foreground {
    state: Mutex<State>,
    changed: Condvar,
}

impl Foreground {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, stage: Stage) {
        let mut state = self.state();
        state.stage = stage;
        // Keys go to the step they were typed for, never to a later one (hard rule 7).
        state.keys.clear();
        drop(state);
        self.changed.notify_all();
    }

    /// The step that wants the terminal.
    pub(crate) fn wanted(&self) -> Option<String> {
        match &self.state().stage {
            Stage::Wanted(step) => Some(step.clone()),
            _ => None,
        }
    }

    /// Lends the terminal, off the console's screen and raw, to `step` until it ended and the
    /// human pressed Enter. `pump` brings the keys ([`Foreground::typed`]) and waits a moment.
    pub(crate) fn lend(
        &self,
        step: String,
        pump: &mut dyn FnMut() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        write(&format!(
            "ordo: {} (tty) has the terminal; keys go to the program only; Ctrl-] asks to cancel\r\n",
            field(&step)
        ))?;
        self.set(Stage::Step(step));
        let mut told = false;
        loop {
            let stage = self.state().stage.clone();
            match stage {
                Stage::Ended(step, rc, _) if !told => {
                    let rc = rc.map_or_else(|| "-".to_owned(), |rc| rc.to_string());
                    let step = field(&step);
                    write(&format!(
                        "{RESET}\r\nordo: {step} ended rc {rc}; Enter returns to the console\r\n"
                    ))?;
                    told = true;
                }
                Stage::Console => return write(RESET),
                _ => {}
            }
            pump()?;
        }
    }

    /// These keys were typed: the step gets them, and once it ended an Enter gives the terminal
    /// back. Whether the console has it now.
    pub(crate) fn typed(&self, keys: &[u8]) -> bool {
        let mut state = self.state();
        match &state.stage {
            Stage::Step(_) => state.keys.extend_from_slice(keys),
            // An Enter that was still typed for the step is not for this.
            Stage::Ended(_, _, at)
                if at.elapsed() >= QUIET && keys.iter().any(|k| matches!(k, b'\r' | b'\n')) =>
            {
                state.stage = Stage::Console;
            }
            _ => {}
        }
        state.stage == Stage::Console
    }
}

fn write(text: &str) -> std::io::Result<()> {
    let mut out = stdout();
    out.write_all(text.as_bytes())?;
    out.flush()
}

impl Tty for Foreground {
    fn enter(&self, step: &str) {
        self.set(Stage::Wanted(step.to_owned()));
        let waits = |s: &mut State| matches!(s.stage, Stage::Wanted(_));
        let waited = self.changed.wait_while(self.state(), waits);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }

    fn leave(&self, rc: Option<i32>) {
        let stage = self.state().stage.clone();
        if let Stage::Step(step) = stage {
            self.set(Stage::Ended(step, rc, Instant::now()));
        }
    }

    fn write(&self, bytes: &[u8]) {
        let mut out = stdout();
        let _ = out.write_all(bytes).and_then(|()| out.flush());
    }

    fn keys(&self) -> Option<Vec<u8>> {
        let keys = std::mem::take(&mut self.state().keys);
        (!keys.is_empty()).then_some(keys)
    }
}

/// Brings the terminal's keys as bytes for as long as a step has it. The console's own event
/// reader does not run meanwhile (V37).
pub(crate) struct Keys {
    foreground: Arc<Foreground>,
    #[cfg(not(windows))]
    reader: std::thread::JoinHandle<std::io::Result<()>>,
}

#[cfg(windows)]
impl Keys {
    pub(crate) fn start(foreground: &Arc<Foreground>) -> std::io::Result<Keys> {
        let foreground = Arc::clone(foreground);
        Ok(Keys { foreground })
    }

    /// Windows reports keys, not bytes: each becomes what a terminal sends for it.
    pub(crate) fn pump(&mut self) -> std::io::Result<()> {
        use ratatui::crossterm::event::{Event, KeyEventKind, poll, read};
        if !poll(LOOK)? {
            return Ok(());
        }
        if let Event::Key(key) = read()?
            && key.kind != KeyEventKind::Release
        {
            self.foreground.typed(&bytes_of(key));
        }
        Ok(())
    }
}

/// Elsewhere the bytes are read as they are. A read that waits cannot be called off, so a thread
/// reads until the Enter that gives the terminal back.
#[cfg(not(windows))]
impl Keys {
    pub(crate) fn start(foreground: &Arc<Foreground>) -> std::io::Result<Keys> {
        use std::io::Read;
        let mut tty = std::fs::File::open("/dev/tty")?;
        let theirs = Arc::clone(foreground);
        let read = move || {
            let mut buf = [0; 1024];
            loop {
                let n = tty.read(&mut buf)?;
                if n == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                if theirs.typed(&buf[..n]) {
                    return Ok(());
                }
            }
        };
        Ok(Keys {
            foreground: Arc::clone(foreground),
            reader: std::thread::Builder::new()
                .name("keys".into())
                .spawn(read)?,
        })
    }

    pub(crate) fn pump(&mut self) -> std::io::Result<()> {
        std::thread::sleep(LOOK);
        // It ends before the terminal is given back only when that is gone.
        if self.reader.is_finished() && self.foreground.state().stage != Stage::Console {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }
}

/// What a terminal sends for `key`. Ctrl-] is reported as Ctrl-5 by some (V37).
#[cfg(any(windows, test))]
fn bytes_of(key: KeyEvent) -> Vec<u8> {
    let held = |m| key.modifiers.contains(m);
    let (shift, alt) = (held(KeyModifiers::SHIFT), held(KeyModifiers::ALT));
    let ctrl = held(KeyModifiers::CONTROL);
    // As xterm numbers them, for the keys that have no character.
    let with = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let letter = |c: char| match with {
        1 => format!("\x1b[{c}").into_bytes(),
        _ => format!("\x1b[1;{with}{c}").into_bytes(),
    };
    let number = |n: u8| match with {
        1 => format!("\x1b[{n}~").into_bytes(),
        _ => format!("\x1b[{n};{with}~").into_bytes(),
    };
    let plain = match key.code {
        // AltGr is Ctrl and Alt together, and types a character.
        KeyCode::Char(c) if ctrl && alt => return c.to_string().into_bytes(),
        KeyCode::Char(c) if ctrl => vec![control(c)],
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Esc => vec![0x1b],
        KeyCode::BackTab => return b"\x1b[Z".to_vec(),
        KeyCode::Up => return letter('A'),
        KeyCode::Down => return letter('B'),
        KeyCode::Right => return letter('C'),
        KeyCode::Left => return letter('D'),
        KeyCode::End => return letter('F'),
        KeyCode::Home => return letter('H'),
        KeyCode::Insert => return number(2),
        KeyCode::Delete => return number(3),
        KeyCode::PageUp => return number(5),
        KeyCode::PageDown => return number(6),
        KeyCode::F(n @ 1..=4) if with == 1 => return vec![0x1b, b'O', b'O' + n],
        KeyCode::F(n @ 1..=4) => return letter(char::from(b'O' + n)),
        KeyCode::F(n @ 5..=12) => {
            let numbers = [15, 17, 18, 19, 20, 21, 23, 24];
            return number(numbers[usize::from(n) - 5]);
        }
        _ => return Vec::new(),
    };
    if alt {
        [vec![0x1b], plain].concat()
    } else {
        plain
    }
}

/// The control character of Ctrl and `c`.
#[cfg(any(windows, test))]
fn control(c: char) -> u8 {
    match c {
        'a'..='z' | 'A'..='Z' => c as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        // A terminal that reports the character itself.
        '\0'..='\x1f' => c as u8,
        c => u8::try_from(c).unwrap_or(b'?'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(code: KeyCode, held: KeyModifiers) -> Vec<u8> {
        bytes_of(KeyEvent::new(code, held))
    }

    #[test]
    fn a_key_becomes_the_bytes_a_terminal_sends_for_it() {
        let (none, ctrl) = (KeyModifiers::NONE, KeyModifiers::CONTROL);
        let altgr = ctrl | KeyModifiers::ALT;
        for (code, held, want) in [
            (KeyCode::Char('é'), none, "é".as_bytes()),
            (KeyCode::Char('A'), KeyModifiers::SHIFT, b"A"),
            (KeyCode::Char('@'), altgr, b"@"),
            (KeyCode::Char('x'), KeyModifiers::ALT, b"\x1bx"),
            (KeyCode::Char('c'), ctrl, b"\x03"),
            (KeyCode::Char(']'), ctrl, b"\x1d"),
            (KeyCode::Char('5'), ctrl, b"\x1d"),
            (KeyCode::Char('\u{1d}'), ctrl, b"\x1d"),
            (KeyCode::Enter, none, b"\r"),
            (KeyCode::Backspace, none, b"\x7f"),
            (KeyCode::Up, none, b"\x1b[A"),
            (KeyCode::Right, ctrl, b"\x1b[1;5C"),
            (KeyCode::Delete, none, b"\x1b[3~"),
            (KeyCode::F(1), none, b"\x1bOP"),
            (KeyCode::F(12), none, b"\x1b[24~"),
            (KeyCode::CapsLock, none, b""),
        ] {
            assert_eq!(sent(code, held), want, "{code:?}");
        }
    }

    #[test]
    fn keys_reach_the_step_that_has_the_terminal_and_no_other() {
        let f = Arc::new(Foreground::default());
        assert!(f.typed(b"for the console"));
        let flow = {
            let f = Arc::clone(&f);
            std::thread::spawn(move || f.enter("r-1 step 1 a"))
        };
        while f.wanted().is_none() {
            std::thread::yield_now();
        }
        f.typed(b"too early");
        f.set(Stage::Step("r-1 step 1 a".into()));
        assert!(flow.join().is_ok());
        assert_eq!(f.keys(), None);
        f.typed(b"in\r");
        assert_eq!(f.keys(), Some(b"in\r".to_vec()));
        f.typed(b"never read");
        f.leave(Some(0));
        assert_eq!(f.keys(), None);
        assert!(!f.typed(b"\r"), "still under way when it ended");
        std::thread::sleep(QUIET);
        assert!(!f.typed(b"q"));
        assert!(f.typed(b"\r"));
        assert_eq!(f.keys(), None);
    }
}
