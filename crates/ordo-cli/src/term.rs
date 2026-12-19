//! The operator's terminal in line mode: one stdin reader thread for the whole session, so line
//! prompts and passthrough keystrokes never compete for stdin; Ctrl-C while a run exists is
//! swallowed and surfaces as [`Line::Interrupt`] (spec 13.1).

use std::io::{IsTerminal, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use ordo_exec::pty::Screen;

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

/// The session's terminal input.
pub struct Term {
    rx: Receiver<Option<Vec<u8>>>,
    pending: Vec<u8>,
    eof: bool,
}

impl Term {
    /// Starts the reader thread.
    pub fn start() -> Term {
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
        }
    }

    fn take_line(&mut self) -> Option<String> {
        let at = self.pending.iter().position(|b| *b == b'\n')?;
        let line: Vec<u8> = self.pending.drain(..=at).collect();
        let text = String::from_utf8_lossy(&line);
        Some(text.trim_end_matches(['\r', '\n']).to_owned())
    }

    /// Prints `prompt` and reads one line.
    pub fn ask(&mut self, prompt: &str) -> Line {
        print!("{prompt}");
        let _ = std::io::stdout().flush();
        loop {
            if let Some(line) = self.take_line() {
                return Line::Text(line);
            }
            if self.eof {
                return Line::Eof;
            }
            if ordo_exec::take_interrupt() {
                println!();
                return Line::Interrupt;
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Some(bytes)) => self.pending.extend_from_slice(&bytes),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => self.eof = true,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Asks a yes/no question; anything but `y` or `yes` is no.
    pub fn yes(&mut self, prompt: &str) -> bool {
        matches!(self.ask(prompt), Line::Text(t) if matches!(t.trim(), "y" | "Y" | "yes"))
    }

    /// Keystrokes typed since the last call (passthrough).
    fn keys(&mut self) -> Option<Vec<u8>> {
        let mut out = std::mem::take(&mut self.pending);
        while let Ok(Some(bytes)) = self.rx.try_recv() {
            out.extend_from_slice(&bytes);
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Passthrough for a tty step (spec 9.2): raw mode for its duration, PTY output to the screen,
/// keystrokes to the PTY and nowhere else (hard rule 7).
pub struct Passthrough<'a> {
    term: &'a mut Term,
    raw: bool,
}

impl<'a> Passthrough<'a> {
    /// Enters raw mode.
    pub fn enter(term: &'a mut Term) -> Passthrough<'a> {
        let raw = crossterm::terminal::enable_raw_mode().is_ok();
        Passthrough { term, raw }
    }
}

impl Drop for Passthrough<'_> {
    fn drop(&mut self) {
        if self.raw {
            let _ = crossterm::terminal::disable_raw_mode();
        }
    }
}

impl Screen for Passthrough<'_> {
    fn show(&mut self, bytes: &[u8]) {
        let mut out = std::io::stdout();
        let _ = out.write_all(bytes);
        let _ = out.flush();
    }

    fn keys(&mut self) -> Option<Vec<u8>> {
        self.term.keys()
    }
}
