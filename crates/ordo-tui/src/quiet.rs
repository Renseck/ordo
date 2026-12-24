//! A moment in which input is dropped. When the prompt line gets another question, or an answer
//! was given, what was typed or pasted before that can still be under way: a terminal sends a
//! paste as single keys, one after another (V37). So input counts again only once the console
//! looked for a moment and none was there. The clock does not tell that: after a stall the keys
//! that waited meanwhile would be new ones (D141).

use std::time::Duration;

/// How long nothing may come. The keys of a paste follow each other much faster; a human who
/// read the question answers it later.
pub const QUIET: Duration = Duration::from_millis(100);

/// Whether input is dropped now.
#[derive(Debug, Default)]
pub(crate) struct Quiet {
    /// How long the console still has to look and find nothing.
    left: Option<Duration>,
}

impl Quiet {
    /// Input is dropped from now on, until the console looked for [`QUIET`] and none came.
    pub(crate) fn start(&mut self) {
        self.left = Some(QUIET);
    }

    /// The console looked for input for `waited`, to the end of that time, and there was none.
    pub(crate) fn looked(&mut self, waited: Duration) {
        let left = self.left.map(|left| left.saturating_sub(waited));
        self.left = left.filter(|left| !left.is_zero());
    }

    /// Whether a look of `waited` that finds nothing ends the quiet moment.
    pub(crate) fn ends_after(&self, waited: Duration) -> bool {
        self.left.is_some_and(|left| left <= waited)
    }

    /// Whether the input that was just read is dropped.
    pub(crate) fn drops(&mut self) -> bool {
        if self.left.is_none() {
            return false;
        }
        self.start();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_looks_that_found_nothing_end_it_and_input_starts_it_again() {
        let look = QUIET / 2;
        let mut quiet = Quiet::default();
        assert!(!quiet.drops());
        quiet.start();
        assert!(!quiet.ends_after(look) && quiet.ends_after(QUIET));
        // However long a paste is, and with a look between its keys.
        for _ in 0..50 {
            assert!(quiet.drops());
            quiet.looked(look);
        }
        assert!(quiet.drops());
        quiet.looked(look);
        assert!(quiet.ends_after(look));
        quiet.looked(look);
        assert!(!quiet.drops());
        assert!(!quiet.drops() && !quiet.ends_after(QUIET), "it is over");
    }
}
