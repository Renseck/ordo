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

use ordo_exec::stream::Stream;
use ordo_operator::human::{Answer, Human, Interrupt, Line, Question, Sink};
use ordo_tui::theme::Theme;

/// Whether this process runs in an agent context: stdin or stdout is not a terminal, or
/// `CLAUDECODE` is set (spec 13.1; not enforcement, section 14.3).
pub fn agent_context() -> bool {
    let claude = std::env::var_os("CLAUDECODE").is_some_and(|v| !v.is_empty());
    claude || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal()
}

/// Ctrl-C as a byte, which raw input delivers instead of a console control event.
const CTRL_C: u8 = 0x03;

fn write_out(bytes: &[u8]) {
    let mut out = std::io::stdout();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

/// `sha256` with its first 8 digits, the ones to type, bold and underlined, and with `colour` also
/// in the colour of `needs you`, the rest dim (D198).
fn marked(sha256: &str, colour: bool) -> String {
    let Some((digits, rest)) = sha256.split_at_checked(8) else {
        return sha256.to_owned();
    };
    if !colour {
        return format!("\x1b[1;4m{digits}\x1b[0m{rest}");
    }
    format!("\x1b[1;4;35m{digits}\x1b[0;90m{rest}\x1b[0m")
}

/// Whether the terminal takes escape sequences; on Windows this also turns them on.
fn takes_escapes() -> bool {
    let dumb = std::env::var_os("TERM").is_some_and(|t| t == "dumb");
    #[cfg(windows)]
    let able = crossterm::ansi_support::supports_ansi();
    #[cfg(not(windows))]
    let able = true;
    able && !dumb
}

/// The session's terminal input.
pub struct Term {
    rx: Receiver<Option<Vec<u8>>>,
    pending: Vec<u8>,
    eof: bool,
    /// Whether this session put the console in raw mode (Windows, stdin a terminal).
    raw: bool,
    /// Whether a tty step's passthrough put the terminal in raw mode (Linux).
    passthrough_raw: bool,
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
            passthrough_raw: false,
            after_cr: false,
        }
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

    /// Prints `prompt` and reads one line, unless `stop` says the question is withdrawn.
    fn line(&mut self, prompt: &str, stop: &mut dyn FnMut() -> bool) -> Line {
        write_out(prompt.as_bytes());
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
            if stop() {
                write_out(b"\r\n");
                return Line::Requested;
            }
            self.fill(Duration::from_millis(50));
        }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if self.raw {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
}

/// stdout and stderr, for the text the commands print before and without a [`Term`].
pub struct Stdio;

impl Sink for Stdio {
    fn out(&mut self, text: &str) {
        print!("{text}");
    }

    fn err(&mut self, text: &str) {
        eprint!("{text}");
    }
}

impl Sink for Term {
    fn out(&mut self, text: &str) {
        Stdio.out(text);
    }

    fn err(&mut self, text: &str) {
        Stdio.err(text);
    }

    fn document_hash(&mut self, label: &str, sha256: &str) {
        let shown = if takes_escapes() {
            let no_color = std::env::var_os("NO_COLOR");
            marked(sha256, !Theme::no_color(no_color.as_deref()))
        } else {
            sha256.to_owned()
        };
        self.out(&format!("{label}: {shown}\n"));
    }
}

impl Human for Term {
    fn ask(&mut self, question: &Question, stop: &mut dyn FnMut() -> bool) -> Answer {
        let line = self.line(&question.prompt, stop);
        question.answer(line)
    }

    /// Ctrl-C, as a console control event or (raw mode) as a byte typed while no prompt is
    /// open. Other keys typed meanwhile stay pending for the next prompt.
    fn interrupted(&mut self) -> Interrupt {
        if ordo_exec::take_interrupt() {
            return Interrupt::Pressed;
        }
        self.fill(Duration::ZERO);
        let Some(at) = self.pending.iter().position(|b| *b == CTRL_C) else {
            return Interrupt::No;
        };
        self.pending.drain(..=at);
        Interrupt::Pressed
    }

    fn live(&mut self, stream: Stream, text: &str) {
        if text.is_empty() {
            return;
        }
        match stream {
            Stream::Err => {
                let _ = std::io::stderr().write_all(text.as_bytes());
            }
            _ => write_out(text.as_bytes()),
        }
    }

    /// Raw mode, unless the session is raw already (Windows).
    fn enter_passthrough(&mut self, _: &str) {
        self.passthrough_raw = !self.raw && crossterm::terminal::enable_raw_mode().is_ok();
    }

    fn leave_passthrough(&mut self, _: Option<i32>) {
        if std::mem::take(&mut self.passthrough_raw) {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }

    fn write_passthrough(&mut self, bytes: &[u8]) {
        write_out(bytes);
    }

    fn passthrough_keys(&mut self) -> Option<Vec<u8>> {
        self.fill(Duration::ZERO);
        let out = std::mem::take(&mut self.pending);
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_eight_digits_are_marked_and_none_is_changed_d198() {
        let sha = "0123456789abcdef".repeat(4);
        let (digits, rest) = sha.split_at(8);
        assert_eq!(
            marked(&sha, true),
            format!("\x1b[1;4;35m{digits}\x1b[0;90m{rest}\x1b[0m")
        );
        assert_eq!(
            marked(&sha, false),
            format!("\x1b[1;4m{digits}\x1b[0m{rest}")
        );
        assert_eq!(marked("0123", true), "0123");
    }
}
