//! The sound of a new entry in the queue (spec 17.8, D197): when it plays, and how.
//!
//! On Windows it is `PlaySoundW` with a sound from ordo's own memory. That call, declared by hand, is
//! the only `unsafe` here (D20). Elsewhere it is the terminal's bell.

#![cfg_attr(windows, allow(unsafe_code))]

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ordo_operator::QueueState;
use ordo_operator::facts::QueueEntry;
use ordo_operator::supervisor::Supervisor;
use ordo_operator::view::QueueSound;

/// What was in the queue so far.
#[derive(Default)]
pub(crate) struct Listener {
    /// Every entry that was ever seen queued.
    known: HashSet<String>,
    /// Whether the last reading that succeeded had a queued entry; `None` before the first.
    queued: Option<bool>,
}

impl Listener {
    /// Takes in a reading; whether it is one to play the sound for. The first one only tells what is
    /// there already, and one that failed tells nothing.
    pub(crate) fn hears(
        &mut self,
        queue: &Result<Vec<Arc<QueueEntry>>, String>,
        when: QueueSound,
    ) -> bool {
        let Ok(entries) = queue else {
            return false;
        };
        let (mut queued, mut new) = (false, false);
        for e in entries.iter().filter(|e| e.state == QueueState::Queued) {
            queued = true;
            new |= self.known.insert(e.id.clone());
        }
        let Some(before) = self.queued.replace(queued) else {
            return false;
        };
        match when {
            QueueSound::Every => new,
            QueueSound::First => queued && !before,
            QueueSound::Off => false,
        }
    }
}

/// What plays the sound, for one console.
#[derive(Default)]
pub(crate) struct Sound {
    /// Windows: that it could not be played was told. Elsewhere: the bell is to ring.
    flag: AtomicBool,
}

#[cfg(windows)]
impl Sound {
    /// Begins the sound, and waits for nothing. That it cannot be played is told once.
    pub(crate) fn play(&self, supervisor: &Supervisor) {
        if !system::play() && !self.flag.swap(true, Ordering::Relaxed) {
            supervisor.note("the sound of the queue could not be played");
        }
    }

    /// There is no bell to ring here.
    pub(crate) fn ring(&self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(not(windows))]
impl Sound {
    /// Has the bell rung by the thread that draws: only that one writes to the terminal.
    pub(crate) fn play(&self, _: &Supervisor) {
        self.flag.store(true, Ordering::Relaxed);
    }

    /// Rings the bell when it is to ring. Called while the console has the terminal.
    pub(crate) fn ring(&self) -> std::io::Result<()> {
        use std::io::Write;
        if !self.flag.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let mut out = std::io::stdout();
        out.write_all(b"\x07")?;
        out.flush()
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    /// Two notes; `docs/decisions.md`, D197, says how it was made.
    pub(super) static WAV: &[u8] = include_bytes!("../assets/queue.wav");

    /// `SND_ASYNC`: the call does not wait for the end of the sound.
    const ASYNC: u32 = 0x1;
    /// `SND_NODEFAULT`: no other sound when this one cannot be played.
    const NO_DEFAULT: u32 = 0x2;
    /// `SND_MEMORY`: the first argument is the sound itself.
    const MEMORY: u32 = 0x4;

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const c_void, module: *mut c_void, flags: u32) -> i32;
    }

    /// Whether Windows took it.
    pub(super) fn play() -> bool {
        // SAFETY: with SND_MEMORY the first argument points to a whole WAV file, whose header says
        // how long it is. It is a static, so it is there for as long as the sound plays. The module
        // is not used without SND_RESOURCE and may be null.
        unsafe {
            PlaySoundW(
                WAV.as_ptr().cast(),
                std::ptr::null_mut(),
                ASYNC | NO_DEFAULT | MEMORY,
            ) != 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, state: QueueState) -> Arc<QueueEntry> {
        Arc::new(QueueEntry {
            id: id.to_owned(),
            state,
            run: Ok(None),
            file: Ok(Vec::new()),
        })
    }

    fn queued(ids: &[&str]) -> Result<Vec<Arc<QueueEntry>>, String> {
        Ok(ids.iter().map(|i| entry(i, QueueState::Queued)).collect())
    }

    /// What each reading gives.
    fn heard(when: QueueSound, readings: &[Result<Vec<Arc<QueueEntry>>, String>]) -> Vec<bool> {
        let mut listener = Listener::default();
        let all = readings.iter().map(|r| listener.hears(r, when));
        all.collect()
    }

    #[test]
    fn every_is_for_each_new_entry_and_first_for_an_empty_queue_d197() {
        let readings = [
            queued(&[]),
            queued(&["a"]),
            queued(&["a"]),
            queued(&["a", "b", "c"]),
            queued(&["c"]),
            queued(&[]),
            queued(&["d"]),
        ];
        let every = [false, true, false, true, false, false, true];
        let first = [false, true, false, false, false, false, true];
        assert_eq!(heard(QueueSound::Every, &readings), every);
        assert_eq!(heard(QueueSound::First, &readings), first);
        assert_eq!(heard(QueueSound::Off, &readings), [false; 7]);
    }

    #[test]
    fn what_was_there_before_or_during_a_failed_reading_is_not_new() {
        let failed = || Err("denied".to_owned());
        let readings = [
            failed(),
            queued(&["a"]),
            failed(),
            queued(&["a"]),
            queued(&["a", "b"]),
        ];
        let every = [false, false, false, false, true];
        assert_eq!(heard(QueueSound::Every, &readings), every);
        assert_eq!(heard(QueueSound::First, &readings), [false; 5]);
    }

    #[test]
    fn only_a_queued_entry_counts() {
        let others = vec![
            entry("a", QueueState::Taken),
            entry("b", QueueState::Withdrawn),
        ];
        let readings = [queued(&[]), Ok(others)];
        for when in [QueueSound::Every, QueueSound::First] {
            assert_eq!(heard(when, &readings), [false, false]);
        }
    }

    /// The header is what tells Windows how much of the memory to read.
    #[cfg(windows)]
    #[test]
    fn the_sound_is_a_whole_wav_file() {
        let number = |at: usize| {
            let bytes = system::WAV[at..at + 4].try_into();
            u32::from_le_bytes(bytes.unwrap_or_default()) as usize
        };
        assert_eq!(&system::WAV[..4], b"RIFF");
        assert_eq!(&system::WAV[8..16], b"WAVEfmt ");
        assert_eq!(&system::WAV[36..40], b"data");
        assert_eq!(number(4) + 8, system::WAV.len());
        assert_eq!(number(40) + 44, system::WAV.len());
    }
}
