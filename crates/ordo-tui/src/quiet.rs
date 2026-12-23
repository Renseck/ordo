//! A moment in which input is dropped. When the prompt line gets another question, or an answer
//! was given, what was typed or pasted before that can still be under way: a terminal sends a
//! paste as single keys, one after another (V37). So input counts again only once none came for a
//! moment.

use std::time::{Duration, Instant};

/// How long nothing may come. The keys of a paste follow each other much faster; a human who
/// read the question answers it later.
pub const QUIET: Duration = Duration::from_millis(100);

/// Whether input is dropped now.
#[derive(Debug, Default)]
pub(crate) struct Quiet {
    since: Option<Instant>,
}

impl Quiet {
    /// Input is dropped from now on, until none came for [`QUIET`].
    pub(crate) fn start(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Whether the input that came at `now` is dropped.
    pub(crate) fn drops(&mut self, now: Instant) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        if now.saturating_duration_since(since) >= QUIET {
            self.since = None;
            return false;
        }
        self.since = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_of_any_length_is_dropped_to_its_end() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut quiet = Quiet::default();
        assert!(!quiet.drops(start));
        quiet.start(start);
        assert!((0..50).all(|n| quiet.drops(at(n * 90))));
        let last = 49 * 90;
        assert!(!quiet.drops(at(last + 100)));
        assert!(!quiet.drops(at(last + 101)), "it is over");
    }
}
