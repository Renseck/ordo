//! What the console reads from disk, away from the thread that draws: a slow disk holds up
//! neither the keys nor a question. Disk is history here (hard rule 6 of spec 17.1); nothing
//! read this way is ever acted on.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ordo_model::facts::{Obligations, Status, Unreadable};
use ordo_model::record::RunState;
use ordo_operator::facts::{self, QueueEntry, RunList};
use ordo_operator::human::Phase;
use ordo_operator::supervisor::{About, FlowKind, Supervisor};

/// How long a reading may be old before the next one starts.
const EVERY: Duration = Duration::from_millis(500);

/// One reading.
#[derive(Debug)]
pub struct Snapshot {
    /// What `ordo status` tells; `None` before the first reading.
    pub status: Option<Status>,
    /// The queue, or why it cannot be read.
    pub queue: Result<Vec<Arc<QueueEntry>>, String>,
    /// Every run.
    pub runs: RunList,
}

impl Default for Snapshot {
    fn default() -> Snapshot {
        Snapshot {
            status: None,
            queue: Ok(Vec::new()),
            runs: RunList::default(),
        }
    }
}

impl Snapshot {
    /// Reads now; `before` is the last reading, whose files that never change are kept.
    pub fn read(supervisor: &Supervisor, before: &Snapshot) -> Snapshot {
        let known = before.queue.as_deref().unwrap_or_default();
        Snapshot {
            status: Some(facts::overview(supervisor.session())),
            queue: facts::queue(supervisor.session().store(), known),
            runs: facts::run_list(supervisor.session().store(), &before.runs),
        }
    }

    fn in_state(&self, state: RunState) -> usize {
        let runs = self.status.iter().flat_map(|s| &s.active);
        runs.filter(|r| r.state == state).count()
    }

    pub(crate) fn running(&self) -> usize {
        self.in_state(RunState::Running)
    }

    pub(crate) fn blocked(&self) -> usize {
        self.in_state(RunState::Blocked)
    }

    pub(crate) fn obligations(&self) -> usize {
        match self.status.as_ref().map(|s| &s.obligations) {
            Some(Obligations::Open(list)) => list.len(),
            _ => 0,
        }
    }

    /// What is wrong with the state dir's contents, and needs a look: a line for each.
    pub(crate) fn wrong(&self) -> Vec<String> {
        let Some(s) = &self.status else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in &s.sensitive_leftovers {
            let why = l.detail.as_ref().map(|d| format!(" ({d})"));
            out.push(format!(
                "sensitive artifact not deleted: run {} step {} {}{}",
                l.run,
                l.n,
                l.name,
                why.unwrap_or_default()
            ));
        }
        out.extend(s.unreadable_runs.iter().map(Unreadable::line));
        let active = s.active_unreadable.iter().map(Unreadable::line);
        let active: Vec<_> = active.filter(|l| !out.contains(l)).collect();
        out.extend(active);
        for u in &s.unverified_recovery {
            let run = u.run.as_deref().unwrap_or("(runs directory)");
            out.push(format!(
                "run {run}: sensitive artifacts and hand-off files not deleted: {}",
                u.reason
            ));
        }
        let queue = s.queue_error.iter().map(|e| format!("the queue: {e}"));
        let lock = s.lock_error.iter().map(|e| format!("console.lock: {e}"));
        out.extend(queue.chain(lock));
        if let Obligations::Unreadable { error } = &s.obligations {
            out.push(format!("the obligations: {error}"));
        }
        out
    }

    /// How much waits for the human.
    pub(crate) fn waiting(&self, supervisor: &Supervisor) -> usize {
        let flows = supervisor.flows();
        let asked = supervisor.questions();
        let asked = asked.iter().filter(|a| a.about == About::Flow).count();
        let terminal = |p: &Phase| matches!(p, Phase::Terminal { .. });
        let live = flows.iter().filter(|f| f.ended.is_none());
        let terminals = live.clone().filter(|f| terminal(&f.phase)).count();
        let open = |run: &String| {
            let kind = FlowKind::Offer(run.clone());
            live.clone().any(|f| f.kind == kind)
        };
        let offers = supervisor.offers();
        asked + terminals + offers.iter().filter(|r| !open(r)).count()
    }
}

#[derive(Default)]
struct Shared {
    seen: Mutex<(Arc<Snapshot>, bool)>,
    stop: Condvar,
}

/// Reads again and again on a thread of its own until it is dropped. It also removes the cancel
/// requests nobody takes (D107).
pub struct Reader {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    /// Starts reading.
    pub fn start(supervisor: Arc<Supervisor>) -> std::io::Result<Reader> {
        let shared = Arc::<Shared>::default();
        let at = Arc::clone(&shared);
        let run = move || {
            let mut before = Arc::<Snapshot>::default();
            loop {
                let began = Instant::now();
                supervisor.sweep();
                let seen = Arc::new(Snapshot::read(&supervisor, &before));
                before = Arc::clone(&seen);
                // A state dir that takes long to read is read less often.
                let pause = EVERY.max(began.elapsed() * 3);
                let mut to = at.seen.lock().unwrap_or_else(PoisonError::into_inner);
                to.0 = seen;
                let wait = at.stop.wait_timeout_while(to, pause, |(_, stop)| !*stop);
                if wait.unwrap_or_else(PoisonError::into_inner).0.1 {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("read".into()).spawn(run)?;
        Ok(Reader {
            shared,
            thread: Some(thread),
        })
    }

    /// The last reading.
    pub fn seen(&self) -> Arc<Snapshot> {
        let seen = self.shared.seen.lock();
        Arc::clone(&seen.unwrap_or_else(PoisonError::into_inner).0)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let seen = self.shared.seen.lock();
        seen.unwrap_or_else(PoisonError::into_inner).1 = true;
        self.shared.stop.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
