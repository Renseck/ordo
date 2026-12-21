//! The operator's terminal: one stdin reader thread for the whole session, so line prompts and
//! passthrough keystrokes never compete for stdin; Ctrl-C while a run exists is swallowed and
//! surfaces as [`Line::Interrupt`] (spec 13.1).
//!
//! On Windows the console's input stays in raw mode for the whole session and [`Term`] edits
//! prompt lines itself (echo, backspace, Enter, Ctrl-C as byte 0x03): a cooked `ReadConsole`
//! already waiting when passthrough switches to raw keeps waiting for Enter (V31), so keystrokes
//! would never reach the PTY. On Linux prompts stay cooked; the kernel re-reads the termios of a
//! blocked `read` when raw mode starts (V31, settled by the approve PTY test in CI).

use std::io::{IsTerminal, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use ordo_exec::pty::Screen;
use ordo_exec::visible::RESET;

/// Whether this process runs in an agent context: stdin or stdout is not a terminal, or
/// `CLAUDECODE` is set (spec 13.1; not enforcement, section 14.3).
pub fn agent_context() -> bool {
    let claude = std::env::var_os("CLAUDECODE").is_some_and(|v| !v.is_empty());
    claude || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal()
}

/// The OS user, for approvals and releases.
pub fn operator() -> String {
    let user = crate::ctx::var("USERNAME")
        .or_else(|| crate::ctx::var("USER"))
        .unwrap_or_else(|| "unknown".into());
    format!("{user} (operator client, tty)")
}

/// What a prompt got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A line, without its line ending.
    Text(String),
    /// Ctrl-C.
    Interrupt,
    /// stdin closed.
    Eof,
}

/// Ctrl-C as a byte, which raw input delivers instead of a console control event.
const CTRL_C: u8 = 0x03;

fn write_out(bytes: &[u8]) {
    let mut out = std::io::stdout();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

/// The session's terminal input.
pub struct Term {
    rx: Receiver<Option<Vec<u8>>>,
    pending: Vec<u8>,
    eof: bool,
    /// Whether this session put the console in raw mode (Windows, stdin a terminal).
    raw: bool,
    /// A CR ended the last line; a LF right after it belongs to the same Enter.
    after_cr: bool,
}

impl Term {
    /// Starts the reader thread; on Windows with a console, raw mode first, so the thread's
    /// first read is already raw.
    pub fn start() -> Term {
        let raw = cfg!(windows)
            && std::io::stdin().is_terminal()
            && crossterm::terminal::enable_raw_mode().is_ok();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin();
            let mut buf = [0u8; 1024];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(None);
                        return;
                    }
                    Ok(n) => {
                        if tx.send(Some(buf[..n].to_vec())).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Term {
            rx,
            pending: Vec::new(),
            eof: false,
            raw,
            after_cr: false,
        }
    }

    /// Whether the console is in raw mode for the whole session.
    pub fn is_raw(&self) -> bool {
        self.raw
    }

    /// Moves what the reader thread has read into `pending`, waiting up to `wait`.
    fn fill(&mut self, wait: Duration) {
        match self.rx.recv_timeout(wait) {
            Ok(Some(bytes)) => self.pending.extend_from_slice(&bytes),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => self.eof = true,
            Err(RecvTimeoutError::Timeout) => {}
        }
        while let Ok(next) = self.rx.try_recv() {
            match next {
                Some(bytes) => self.pending.extend_from_slice(&bytes),
                None => self.eof = true,
            }
        }
    }

    /// Ctrl-C, as a console control event or (raw mode) as a byte typed while no prompt is
    /// open. Other keys typed meanwhile stay pending for the next prompt.
    pub fn interrupted(&mut self) -> bool {
        if ordo_exec::take_interrupt() {
            return true;
        }
        self.fill(Duration::ZERO);
        let Some(at) = self.pending.iter().position(|b| *b == CTRL_C) else {
            return false;
        };
        self.pending.drain(..=at);
        true
    }

    /// Edits one byte into `line`; returns what ends the prompt, if this byte does.
    fn edit(&mut self, line: &mut Vec<u8>, b: u8) -> Option<Line> {
        let after_cr = std::mem::replace(&mut self.after_cr, b == b'\r');
        match b {
            b'\n' if after_cr => None,
            b'\r' | b'\n' => {
                if self.raw {
                    write_out(b"\r\n");
                }
                let text = String::from_utf8_lossy(line).into_owned();
                Some(Line::Text(text))
            }
            CTRL_C => {
                write_out(b"\r\n");
                Some(Line::Interrupt)
            }
            0x08 | 0x7F => {
                while let Some(last) = line.pop() {
                    if last & 0xC0 != 0x80 {
                        break;
                    }
                }
                if self.raw {
                    write_out(b"\x08 \x08");
                }
                None
            }
            _ => {
                line.push(b);
                if self.raw {
                    write_out(&[b]);
                }
                None
            }
        }
    }

    /// Prints `prompt` and reads one line.
    pub fn ask(&mut self, prompt: &str) -> Line {
        // The leading line break is ordo's own; the rest may name something untrusted (D110).
        let (lead, rest) = match prompt.strip_prefix("\r\n") {
            Some(rest) => ("\r\n", rest),
            None => ("", prompt),
        };
        write_out(format!("{lead}{}", ordo_exec::visible::field(rest)).as_bytes());
        let mut line = Vec::new();
        loop {
            while !self.pending.is_empty() {
                let b = self.pending.remove(0);
                if let Some(done) = self.edit(&mut line, b) {
                    return done;
                }
            }
            if self.eof {
                return Line::Eof;
            }
            if ordo_exec::take_interrupt() {
                write_out(b"\r\n");
                return Line::Interrupt;
            }
            self.fill(Duration::from_millis(50));
        }
    }

    /// Asks a yes/no question; anything but `y` or `yes` is no.
    pub fn yes(&mut self, prompt: &str) -> bool {
        matches!(self.ask(prompt), Line::Text(t) if matches!(t.trim(), "y" | "Y" | "yes"))
    }

    /// Keystrokes typed since the last call (passthrough).
    fn keys(&mut self) -> Option<Vec<u8>> {
        self.fill(Duration::ZERO);
        let out = std::mem::take(&mut self.pending);
        (!out.is_empty()).then_some(out)
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if self.raw {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
}

/// Ctrl-], the passthrough's cancel key (D24): never forwarded to the program.
pub const CANCEL_KEY: u8 = 0x1D;

/// Passthrough for a tty step (spec 9.2): raw mode for its duration, PTY output to the screen,
/// keystrokes to the PTY and nowhere else (hard rule 7). Ctrl-C goes to the program; Ctrl-]
/// asks "cancel the run? [y/N]" on the operator's terminal (D24), and while it asks the PTY's
/// output is held back from the screen (the record gets it as it comes).
pub struct Passthrough<'a> {
    term: &'a mut Term,
    raw: bool,
    asking: bool,
    cancel: bool,
    held: Vec<u8>,
}

impl<'a> Passthrough<'a> {
    /// Enters raw mode, unless the session is raw already (Windows).
    pub fn enter(term: &'a mut Term) -> Passthrough<'a> {
        let raw = !term.is_raw() && crossterm::terminal::enable_raw_mode().is_ok();
        Passthrough {
            term,
            raw,
            asking: false,
            cancel: false,
            held: Vec::new(),
        }
    }

    /// The operator's answer: `y` or `Y` cancels, anything else resumes. The key is consumed.
    fn answer(&mut self, key: u8) {
        self.asking = false;
        self.cancel = matches!(key, b'y' | b'Y');
        write_out(if self.cancel {
            b"y\r\nordo: cancelling the run\r\n"
        } else {
            b"\r\nordo: resumed\r\n"
        });
        let held = std::mem::take(&mut self.held);
        write_out(&held);
    }
}

impl Drop for Passthrough<'_> {
    fn drop(&mut self) {
        // The program owned the terminal and may have left a style set (D110).
        write_out(RESET.as_bytes());
        if self.raw {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
}

impl Screen for Passthrough<'_> {
    fn show(&mut self, bytes: &[u8]) {
        if self.asking {
            self.held.extend_from_slice(bytes);
            return;
        }
        write_out(bytes);
    }

    fn keys(&mut self) -> Option<Vec<u8>> {
        let typed = self.term.keys()?;
        let mut out = Vec::with_capacity(typed.len());
        for key in typed {
            if self.cancel {
                break;
            }
            if self.asking {
                self.answer(key);
                continue;
            }
            if key == CANCEL_KEY {
                self.asking = true;
                write_out(RESET.as_bytes());
                write_out(b"\r\nordo: cancel the run? [y/N] ");
                continue;
            }
            out.push(key);
        }
        (!out.is_empty()).then_some(out)
    }

    fn cancel_requested(&mut self) -> bool {
        self.cancel
    }
}
