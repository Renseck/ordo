//! What a process writes, read by a thread per stream, and how long ordo reads on after the
//! process has ended (spec 9.5, D147). A process outside the tree can hold a stream for ever.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::stream::Stream;

/// How long ordo waits for the streams after the end of a process, or after it killed the tree.
pub(crate) const LIMIT: Duration = Duration::from_secs(5);

/// The code of a stream that was still open when ordo stopped waiting for it (D147).
pub const STREAM_LEFT_OPEN: &str = "stream-left-open";

/// One look at the queue. The most that a look counts for the limit, too: when ordo or the whole
/// machine stands still, no time passes.
pub(crate) const LOOK: Duration = Duration::from_millis(50);

enum Msg {
    Chunk(Stream, Vec<u8>),
    Eof(Stream),
}

/// A reader's end of the queue.
pub(crate) struct Feed {
    tx: Sender<Msg>,
    sent: Arc<AtomicU64>,
    stream: Stream,
}

impl Feed {
    /// Whether anybody still listens. Counted first: a chunk on its way is one to wait for.
    pub(crate) fn chunk(&self, bytes: &[u8]) -> bool {
        self.sent.fetch_add(1, Ordering::SeqCst);
        self.tx
            .send(Msg::Chunk(self.stream, bytes.to_vec()))
            .is_ok()
    }

    /// The end of the stream.
    pub(crate) fn end(self) {
        self.sent.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(Msg::Eof(self.stream));
    }
}

/// Reads `pipe` to its end on a thread of its own, which ends at the next chunk once nobody
/// listens.
pub(crate) fn read(mut pipe: impl Read + Send + 'static, feed: Feed) {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) if feed.chunk(&buf[..n]) => {}
                Ok(_) => return,
            }
        }
        feed.end();
    });
}

/// What the readers of a process deliver, in the order it came. No bound: a reader never waits
/// for whoever stores the chunks.
pub(crate) struct Queue {
    rx: Receiver<Msg>,
    sent: Arc<AtomicU64>,
    got: u64,
    open: Vec<Stream>,
}

impl Queue {
    /// A queue and the end of each of `streams`.
    pub(crate) fn new<const N: usize>(streams: [Stream; N]) -> (Queue, [Feed; N]) {
        let (tx, rx) = mpsc::channel();
        let sent = Arc::new(AtomicU64::new(0));
        let feeds = streams.map(|stream| Feed {
            tx: tx.clone(),
            sent: Arc::clone(&sent),
            stream,
        });
        let queue = Queue {
            rx,
            sent,
            got: 0,
            open: streams.to_vec(),
        };
        (queue, feeds)
    }

    /// Whether every stream has ended.
    pub(crate) fn closed(&self) -> bool {
        self.open.is_empty()
    }

    /// Looks once, for `wait` at most: a chunk, if one came. Once every stream has ended it only
    /// waits, for the process can outlive them.
    pub(crate) fn look(&mut self, wait: Duration) -> Option<(Stream, Vec<u8>)> {
        if self.open.is_empty() {
            std::thread::sleep(wait);
            return None;
        }
        match self.rx.recv_timeout(wait) {
            Ok(Msg::Chunk(stream, bytes)) => {
                self.got += 1;
                Some((stream, bytes))
            }
            Ok(Msg::Eof(stream)) => {
                self.got += 1;
                self.open.retain(|s| *s != stream);
                None
            }
            Err(RecvTimeoutError::Timeout) => None,
            // A reader that panicked: nothing more comes.
            Err(RecvTimeoutError::Disconnected) => {
                self.open.clear();
                None
            }
        }
    }

    /// The process has ended, or its tree was killed: from now on the limit counts.
    pub(crate) fn ended(self, limit: Duration) -> Tail {
        Tail {
            backlog: self.sent.load(Ordering::SeqCst),
            queue: self,
            limit,
            left: limit,
            last: Instant::now(),
        }
    }
}

/// Whether the process is over, by what [`crate::kill`] says of it. Where it cannot tell (D19, or an
/// error), the end of every stream counts; the wait for the process then has no limit.
pub(crate) fn over(exited: std::io::Result<bool>, closed: bool) -> bool {
    let tells = cfg!(any(windows, target_os = "linux"));
    match exited {
        Ok(exited) if tells => exited,
        _ => closed,
    }
}

/// The rest of the streams of a process that has ended.
pub(crate) struct Tail {
    queue: Queue,
    /// How much was read by then: all of it is taken, however long that lasts.
    backlog: u64,
    limit: Duration,
    left: Duration,
    last: Instant,
}

impl Tail {
    /// Gives every chunk to `each` until the streams have ended, or the limit is over. Then it
    /// says which are still open; nobody listens to them any more.
    pub(crate) fn drain(mut self, mut each: impl FnMut(Stream, &[u8])) -> Option<String> {
        while !self.queue.open.is_empty() {
            if self.left.is_zero() {
                return Some(self.still_open());
            }
            if let Some((stream, bytes)) = self.queue.look(LOOK) {
                each(stream, &bytes);
            }
            self.count();
        }
        None
    }

    fn count(&mut self) {
        let now = Instant::now();
        let spent = now.duration_since(self.last).min(LOOK);
        self.last = now;
        if self.queue.got >= self.backlog {
            self.left = self.left.saturating_sub(spent);
        }
    }

    fn still_open(&self) -> String {
        let names: Vec<_> = self.queue.open.iter().map(|s| s.name()).collect();
        let seconds = self.limit.as_secs();
        format!(
            "{} still open {seconds} s after the end of the process, held by one outside its tree",
            names.join(" and ")
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// A stream whose reader stands still until it is told to go on.
    struct Paused<R>(R, Receiver<()>);

    impl<R: Read> Read for Paused<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.1.recv();
            self.0.read(buf)
        }
    }

    fn all(tail: Tail) -> (Vec<u8>, Option<String>) {
        let mut out = Vec::new();
        let open = tail.drain(|_, bytes| out.extend_from_slice(bytes));
        (out, open)
    }

    const SHORT: Duration = Duration::from_millis(200);

    #[test]
    fn a_stall_longer_than_the_limit_loses_nothing_d147() {
        let (rx, mut tx) = std::io::pipe().unwrap_or_else(|e| panic!("{e}"));
        tx.write_all(b"left in the pipe\n")
            .unwrap_or_else(|e| panic!("{e}"));
        drop(tx);
        let (go, stopped) = mpsc::channel();
        let (queue, [feed]) = Queue::new([Stream::Out]);
        read(Paused(rx, stopped), feed);
        let tail = queue.ended(SHORT);
        // Everything stands still: neither the reader nor whoever stores the chunks looks.
        std::thread::sleep(SHORT * 5);
        drop(go);
        assert_eq!(all(tail), (b"left in the pipe\n".to_vec(), None));
    }

    #[test]
    fn what_was_read_before_the_end_is_taken_however_slowly_d147() {
        let (queue, [feed]) = Queue::new([Stream::Out]);
        for _ in 0..20 {
            assert!(feed.chunk(b"x"));
        }
        let mut taken = 0;
        let open = queue.ended(SHORT).drain(|_, _| {
            taken += 1;
            std::thread::sleep(LOOK);
        });
        assert_eq!(taken, 20);
        let open = open.unwrap_or_default();
        assert!(open.starts_with("stdout still open"), "{open}");
        assert!(!feed.chunk(b"late"), "nobody listens any more");
    }

    #[test]
    fn a_stream_that_never_pauses_ends_at_the_limit_too_d147() {
        let (queue, [feed]) = Queue::new([Stream::Err]);
        let flood = std::thread::spawn(move || {
            while feed.chunk(b"x") {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let (out, open) = all(queue.ended(SHORT));
        assert!(!out.is_empty());
        assert!(open.is_some_and(|o| o.starts_with("stderr still open")));
        flood.join().unwrap_or_else(|_| panic!("the flood"));
    }
}
