//! The one owner of the process's Ctrl-C flag. A run, a prompt or a client that must outlive a
//! Ctrl-C holds it; the flag goes off when the last holder lets go, so one run that ends never
//! makes Ctrl-C kill another.

use std::sync::{Mutex, PoisonError};

static HOLDERS: Mutex<usize> = Mutex::new(0);

/// While this lives, Ctrl-C does not end ordo; it is noted for [`ordo_exec::take_interrupt`].
#[must_use = "Ctrl-C ends ordo again once this is dropped"]
pub struct Held(());

/// Holds Ctrl-C. The handler is installed by the client's start ([`ordo_exec::install_interrupts`]).
pub fn hold() -> Held {
    let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    *holders += 1;
    if *holders == 1 {
        ordo_exec::ignore_interrupts(true);
    }
    Held(())
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut holders = HOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        *holders = holders.saturating_sub(1);
        if *holders == 0 {
            ordo_exec::ignore_interrupts(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_stays_on_until_the_last_holder_lets_go() {
        let first = hold();
        let second = hold();
        drop(first);
        assert!(ordo_exec::interrupts_ignored());
        drop(second);
        assert!(!ordo_exec::interrupts_ignored());
    }
}
