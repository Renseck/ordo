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
use ordo_exec::syntax::Kind;
use ordo_operator::human::{Answer, Human, Interrupt, Line, Question, ScriptText, Sink};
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

/// The colour of a kind of token, as an SGR parameter; the console's theme has the same ones
/// (D207).
fn sgr(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Plain => None,
        Kind::Comment => Some("32"),
        Kind::String => Some("33"),
        Kind::Variable => Some("36"),
        Kind::Keyword => Some("35"),
        Kind::Operator => Some("94"),
    }
}

/// `script` as line mode prints it. With `colour` each piece has the colour of its kind, and
/// the colour ends with the piece, so none runs on into the next line or the prompt. Without
/// `colour`, and with the escapes taken away, it is the plain text (D207).
fn coloured(script: &ScriptText<'_>, colour: bool) -> String {
    if !colour {
        return script.shown();
    }
    let lines = ordo_exec::syntax::lines(script.dialect, script.text);
    let piece = |p: &ordo_exec::syntax::Piece| match sgr(p.kind) {
        Some(code) => format!("\x1b[{code}m{}\x1b[0m", p.text),
        None => p.text.clone(),
    };
    let line = |l: &Vec<ordo_exec::syntax::Piece>| l.iter().map(piece).collect::<String>();
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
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
    fn script(&mut self, script: &ordo_operator::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        print!("{text}");
    }

    fn err(&mut self, text: &str) {
        eprint!("{text}");
    }
}

impl Sink for Term {
    /// With colours when stdout is a terminal that takes escapes, and `NO_COLOR` is not set.
    fn script(&mut self, script: &ScriptText<'_>) {
        let no_color = std::env::var_os("NO_COLOR");
        let terminal = std::io::stdout().is_terminal() && takes_escapes();
        let colour = terminal && !Theme::no_color(no_color.as_deref());
        self.out(&coloured(script, colour));
    }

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

    /// Line mode and the console have one colour per kind of token.
    #[test]
    fn the_colours_of_line_mode_are_those_of_the_console() {
        let theme = Theme::new(true, false);
        let kinds = [
            (Kind::Plain, None, "None"),
            (Kind::Comment, Some("32"), "Some(Green)"),
            (Kind::String, Some("33"), "Some(Yellow)"),
            (Kind::Variable, Some("36"), "Some(Cyan)"),
            (Kind::Keyword, Some("35"), "Some(Magenta)"),
            (Kind::Operator, Some("94"), "Some(LightBlue)"),
        ];
        for (kind, code, colour) in kinds {
            assert_eq!(sgr(kind), code, "{kind:?}");
            assert_eq!(format!("{:?}", theme.kind(kind).fg), colour, "{kind:?}");
        }
    }

    /// `text` without its SGR sequences.
    fn without_colours(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("\x1b[") {
            out.push_str(&rest[..at]);
            let end = rest[at..].find('m').expect("an SGR sequence ends with m");
            rest = &rest[at + end + 1..];
        }
        out + rest
    }

    #[test]
    fn a_script_has_colours_that_change_no_character_and_end_with_their_line_d207() {
        let text =
            "ORDO_RUN_ID='r-1'\n# --- step script ---\nif x; then echo \"a\nb $y\" | cat; fi # c\n";
        let script = ScriptText::step(ordo_model::Dialect::Bash, text);
        assert_eq!(script.numbered_from, 2);
        // Without colours it is what line mode printed before: the text, safe for a terminal.
        assert_eq!(coloured(&script, false), ordo_exec::visible::text(text));
        let shown = coloured(&script, true);
        assert_eq!(without_colours(&shown), coloured(&script, false));
        let lines: Vec<&str> = shown.lines().collect();
        assert_eq!(lines[0], "ORDO_RUN_ID=\x1b[33m'r-1'\x1b[0m");
        assert_eq!(lines[1], "\x1b[32m# --- step script ---\x1b[0m");
        assert_eq!(
            lines[2],
            "\x1b[35mif\x1b[0m x\x1b[94m;\x1b[0m \x1b[35mthen\x1b[0m echo \x1b[33m\"a\x1b[0m"
        );
        // The string goes on in the next line, and its colour begins again there.
        assert!(lines[3].starts_with("\x1b[33mb \x1b[0m\x1b[36m$y\x1b[0m\x1b[33m\"\x1b[0m"));
        assert!(lines[3].ends_with("\x1b[32m# c\x1b[0m"));
        // An escape sequence in the script is shown, not written (D110).
        let text = "echo '\u{1b}[31m'\n";
        let script = ScriptText::step(ordo_model::Dialect::Sh, text);
        assert_eq!(coloured(&script, true), "echo \x1b[33m'\\x1b[31m'\x1b[0m\n");
    }
}
