//! ordo-exec: executors, the preamble and quoting, spawning, streaming, the normaliser and
//! redaction, untrusted text on a terminal, the kill-tree and the hardened git module (spec
//! sections 6.3, 8, 9).

pub mod artifacts;
#[cfg(windows)]
mod descendants;
pub mod dirty;
pub mod env;
pub mod fixed;
pub mod git;
mod hold;
mod kill;
#[cfg(windows)]
mod libraries;
pub mod normalise;
pub mod preamble;
pub mod process;
pub mod pty;
pub mod redact;
pub mod shells;
pub mod stream;
pub mod syntax;
mod tail;
pub mod template;
mod terminal;
mod tokens;
pub mod visible;

/// Installs the interrupt handling of the operator client: call once, from the main thread.
pub fn install_interrupts() {
    kill::install_interrupts();
}

/// Puts the operator client in a kill-on-close job of its own on Windows, so every process it
/// starts, the PTY child included, dies with it (V29, spec 9.1). Nothing to do on Unix.
pub fn contain_self() -> std::io::Result<()> {
    kill::contain_self()
}

/// While `on`, Ctrl-C does not end ordo; it is recorded for [`take_interrupt`].
pub fn ignore_interrupts(on: bool) {
    kill::ignore_interrupts(on);
}

/// Whether a Ctrl-C arrived while interrupts were ignored (and clears it).
pub fn take_interrupt() -> bool {
    kill::take_interrupt()
}

/// Unix: while `leave` is set, SIGTERM, SIGHUP and an unhandled SIGINT write it to the terminal
/// and put back the terminal's settings of the first call, after every step's tree is killed
/// (V39). Call it before the terminal is made raw. Windows ends the process itself, and its
/// terminal needs nothing.
pub fn restore_on_signal(leave: Option<&'static str>) {
    #[cfg(unix)]
    kill::restore_on_signal(leave);
    #[cfg(windows)]
    let _ = leave;
}

/// For tests: whether process `pid` still runs.
pub fn alive(pid: u32) -> bool {
    kill::alive(pid)
}

/// Whether this thread ended a process tree that was not confirmed dead (D128): then nothing the
/// tree may still use is released or deleted.
pub fn tree_left_behind() -> bool {
    kill::tree_left_behind()
}

/// Ends ordo with `code` the way an interrupt does: every step's tree is killed first.
pub fn end_now(code: i32) -> ! {
    kill::end_now(code)
}

/// A suffix unique within this process, for private temporary files.
pub(crate) fn random_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    format!("{}-{n}", std::process::id())
}

#[cfg(test)]
mod process_tests;
