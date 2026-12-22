//! The one owner of the process's Ctrl-C flag. A run, a prompt or a client that must outlive a
//! Ctrl-C holds it; the flag goes off when the last holder lets go, so one run that ends never
//! makes Ctrl-C kill another.

use std::sync::{Mutex, PoisonError};

static HOLDERS: Holders = Holders {
    count: Mutex::new(0),
    set: ordo_exec::ignore_interrupts,
};

/// Who holds a flag, and how it is set.
struct Holders {
    count: Mutex<usize>,
    set: fn(bool),
}

/// While this lives, Ctrl-C does not end ordo; it is noted for [`ordo_exec::take_interrupt`].
#[must_use = "Ctrl-C ends ordo again once this is dropped"]
pub struct Held(&'static Holders);

/// Holds Ctrl-C. The handler is installed by the client's start ([`ordo_exec::install_interrupts`]).
pub fn hold() -> Held {
    HOLDERS.hold()
}

impl Holders {
    fn hold(&'static self) -> Held {
        let mut count = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        *count += 1;
        if *count == 1 {
            (self.set)(true);
        }
        Held(self)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut count = self.0.count.lock().unwrap_or_else(PoisonError::into_inner);
        *count = count.saturating_sub(1);
        if *count == 0 {
            (self.0.set)(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// A flag of its own: the flows of other tests hold the process's.
    static FLAG: AtomicBool = AtomicBool::new(false);
    static OWN: Holders = Holders {
        count: Mutex::new(0),
        set: |on| FLAG.store(on, Ordering::SeqCst),
    };

    #[test]
    fn the_flag_stays_on_until_the_last_holder_lets_go() {
        let first = OWN.hold();
        assert!(FLAG.load(Ordering::SeqCst));
        let second = OWN.hold();
        drop(first);
        assert!(FLAG.load(Ordering::SeqCst));
        drop(second);
        assert!(!FLAG.load(Ordering::SeqCst));
    }
}
