//! Passthrough for a tty step (spec 9.2): the terminal is the program's for its duration.

use ordo_exec::pty::Screen;
use ordo_exec::visible::RESET;

use crate::human::Human;

/// Ctrl-], the passthrough's cancel key (D24): never forwarded to the program.
pub const CANCEL_KEY: u8 = 0x1D;

/// Passthrough for a tty step (spec 9.2): raw mode for its duration, PTY output to the screen,
/// keystrokes to the PTY and nowhere else (hard rule 7). Ctrl-C goes to the program; Ctrl-]
/// asks "cancel the run? [y/N]" on the operator's terminal (D24), and while it asks the PTY's
/// output is held back from the screen (the record gets it as it comes).
pub struct Passthrough<'a> {
    human: &'a mut dyn Human,
    run: &'a str,
    rc: Option<i32>,
    asking: bool,
    cancel: bool,
    held: Vec<u8>,
}

impl<'a> Passthrough<'a> {
    /// Enters raw mode, unless the session is raw already (Windows). `step` is the step's
    /// number and id.
    pub fn enter(human: &'a mut dyn Human, run: &'a str, step: &str) -> Passthrough<'a> {
        human.enter_passthrough(&format!("{run} step {step}"));
        Passthrough {
            human,
            run,
            rc: None,
            asking: false,
            cancel: false,
            held: Vec::new(),
        }
    }

    /// The step ended with this rc; the terminal is taken back.
    pub fn ended(mut self, rc: Option<i32>) {
        self.rc = rc;
    }

    /// The operator's answer: `y` or `Y` cancels, anything else resumes. The key is consumed.
    fn answer(&mut self, key: u8) {
        self.asking = false;
        self.cancel = matches!(key, b'y' | b'Y');
        if self.cancel {
            self.human.cancelled(self.run);
        }
        self.human.write_passthrough(if self.cancel {
            b"y\r\nordo: cancelling the run\r\n"
        } else {
            b"\r\nordo: resumed\r\n"
        });
        let held = std::mem::take(&mut self.held);
        self.human.write_passthrough(&held);
    }
}

impl Drop for Passthrough<'_> {
    fn drop(&mut self) {
        // The program owned the terminal and may have left a style set (D110). The terminal is
        // taken back after a panic too; one more panic here would end ordo.
        let (human, rc) = (&mut *self.human, self.rc);
        let back = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            human.write_passthrough(RESET.as_bytes());
            human.leave_passthrough(rc);
        }));
        if let Err(panic) = back
            && !std::thread::panicking()
        {
            std::panic::resume_unwind(panic);
        }
    }
}

impl Screen for Passthrough<'_> {
    fn show(&mut self, bytes: &[u8]) {
        if self.asking {
            self.held.extend_from_slice(bytes);
            return;
        }
        self.human.write_passthrough(bytes);
    }

    fn keys(&mut self) -> Option<Vec<u8>> {
        let typed = self.human.passthrough_keys()?;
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
                self.human.write_passthrough(RESET.as_bytes());
                self.human
                    .write_passthrough(b"\r\nordo: cancel the run? [y/N] ");
                continue;
            }
            out.push(key);
        }
        (!out.is_empty()).then_some(out)
    }

    fn cancel_requested(&mut self) -> bool {
        if !self.cancel && self.human.cancel_request(self.run) {
            self.cancel = true;
            self.human
                .write_passthrough(b"\r\nordo: cancelling the run\r\n");
        }
        self.cancel
    }
}
