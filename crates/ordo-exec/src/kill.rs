//! The process tree of a step (spec sections 3 and 9.1; decision D20).
//!
//! Provenance: copied from planrun (https://github.com/Renseck/planrun),
//! `crates/planrun-exec/src/shell/kill.rs`, commit c24f4398580b0840412904d7d6337959a7f13b58
//! (planrun v0.4.3 is e9d40aee70368aefc93bc5c2afeef427319d2a25). Adapted: an `INTERRUPTED` flag
//! records a Ctrl-C swallowed while interrupts are ignored ([`take_interrupt`]), so the operator
//! client can ask whether to cancel; [`Adopted`] puts a process spawned elsewhere (the PTY
//! child portable-pty starts) in a tree; on Windows [`Tree::spawn`] starts the process suspended
//! and resumes it only once it is in its job, and [`contain_self`] puts the operator client in
//! an outer job (V29); on Unix a signal gives the terminal back once the trees are killed
//! ([`restore_on_signal`], D143); [`outer_job`] and `Adopted::job_handle` lend their job handles to
//! `crate::descendants` (D125, D131); dropping a tree confirms that it is dead
//! ([`tree_left_behind`], D128); the module test spawns sh instead of git (hard rule 6);
//! references to planrun's decisions keep their planrun numbers. A fix needed here and in
//! planrun triggers a shared crate (D2).
//!
//! `unsafe` calls live in this module, for the early descendants of a Windows PTY step in
//! `crate::descendants`, and for the search path of libraries in `crate::libraries` (D20, D131, D190). Here: the job object, the handle wait, the thread snapshot
//! that resumes a suspended child, the job's process list and count, and the console control handler on
//! Windows; `setsid`,
//! `prctl`, `getppid`, `waitid`, `kill`, `signal`, `raise`, `write`, `tcgetattr` and `tcsetattr`
//! on Unix, each declared by hand.
//! The rest of the crate sees safe operations: [`Tree::spawn`], [`Tree::exited`],
//! [`Tree::kill`], [`Tree::wait`], [`Adopted`], [`contain_self`], [`install_interrupts`],
//! [`ignore_interrupts`], [`take_interrupt`] and [`end_now`].

#![allow(unsafe_code)]

use std::io;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// The three pipes of a spawned session.
pub(crate) struct Pipes {
    /// The protocol channel (bash: one line per block); `None` when the session got none.
    pub stdin: Option<ChildStdin>,
    /// The session's stdout.
    pub stdout: ChildStdout,
    /// The session's stderr.
    pub stderr: ChildStderr,
}

/// A spawned process and every process it starts. Killing the tree kills them all; dropping it
/// kills them too, and never waits for anything but the process itself.
pub(crate) struct Tree {
    child: Child,
    reaped: Option<ExitStatus>,
    #[cfg(windows)]
    job: windows::Job,
    /// Its place in the signal handler's table; `None` once the process may be reaped.
    #[cfg(unix)]
    slot: Option<unix::Slot>,
}

/// While set, Ctrl-C does not end ordo: a step runs and the operator client asks first.
static IGNORE_INTERRUPT: AtomicBool = AtomicBool::new(false);

/// Set when a Ctrl-C was swallowed while interrupts were ignored.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Whether a Ctrl-C arrived since the last call (and clears it).
pub(crate) fn take_interrupt() -> bool {
    INTERRUPTED.swap(false, Ordering::SeqCst)
}

impl Tree {
    /// Spawns `command` with piped stdout and stderr, stdin piped or null, detached from
    /// planrun's terminal (Windows: a console of its own; Unix: a session of its own, killed
    /// when planrun dies on Linux), and puts it in a tree. When the tree cannot be made
    /// (Windows: a job that refuses nesting), the process is killed and the spawn fails: there
    /// is no session without the tree kill. On Windows the process starts suspended and runs
    /// only once it is in the job, so no descendant can start outside it (V29). On Unix the
    /// spawn also fails, before anything runs, when the signal handler's table is full (D130).
    pub(crate) fn spawn(command: &mut Command, stdin: bool) -> io::Result<(Tree, Pipes)> {
        #[cfg(unix)]
        let slot = unix::GROUPS.reserve()?;
        Tree::spawn_in(
            #[cfg(unix)]
            slot,
            command,
            stdin,
        )
    }

    fn spawn_in(
        #[cfg(unix)] slot: unix::Slot,
        command: &mut Command,
        stdin: bool,
    ) -> io::Result<(Tree, Pipes)> {
        let input = if stdin { Stdio::piped() } else { Stdio::null() };
        command
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        detach(command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Replaces the flags `detach` set: the same CREATE_NO_WINDOW, plus suspended.
            command.creation_flags(windows::CREATE_NO_WINDOW | windows::CREATE_SUSPENDED);
        }
        #[cfg(windows)]
        let job = windows::Job::new()?;
        let mut child = command.spawn()?;
        #[cfg(windows)]
        if let Err(e) = job
            .assign(&child)
            .and_then(|()| windows::resume(child.id()))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        #[cfg(unix)]
        slot.fill(child.id());
        let input = child.stdin.take();
        let pipes = match (input, child.stdout.take(), child.stderr.take()) {
            (input, Some(stdout), Some(stderr)) if input.is_some() == stdin => Pipes {
                stdin: input,
                stdout,
                stderr,
            },
            _ => {
                let _ = child.kill();
                #[cfg(unix)]
                drop(slot);
                let _ = child.wait();
                return Err(io::Error::other("the session's pipes were not created"));
            }
        };
        let tree = Tree {
            child,
            reaped: None,
            #[cfg(windows)]
            job,
            #[cfg(unix)]
            slot: Some(slot),
        };
        Ok((tree, pipes))
    }

    /// True when the process itself has exited, without reaping it: on Linux `waitid` with
    /// `WNOWAIT`, so its process group id stays reserved for [`Tree::kill`] (D64); on Windows a
    /// zero wait on the handle the tree keeps open. Other Unix systems always answer false
    /// (D19).
    pub(crate) fn exited(&mut self) -> io::Result<bool> {
        if self.reaped.is_some() {
            return Ok(true);
        }
        #[cfg(windows)]
        let exited = windows::exited(&self.child);
        #[cfg(target_os = "linux")]
        let exited = unix::exited(self.child.id());
        #[cfg(all(unix, not(target_os = "linux")))]
        let exited = Ok(false);
        exited
    }

    /// Kills the process and all its descendants. Does nothing once the process was waited on:
    /// on Unix its process group id could then belong to someone else.
    pub(crate) fn kill(&mut self) -> io::Result<()> {
        if self.reaped.is_some() {
            return Ok(());
        }
        #[cfg(windows)]
        let killed = self.job.terminate();
        #[cfg(unix)]
        let killed = unix::kill_group(self.child.id());
        if killed.is_err() {
            let _ = self.child.kill();
        }
        killed
    }

    /// Waits for the process itself (not its descendants) and remembers its status. On Unix its
    /// group leaves the interrupt handler's list first, so the handler never signals a group id
    /// that may be reused.
    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.reaped {
            return Ok(status);
        }
        #[cfg(unix)]
        drop(self.slot.take());
        let status = self.child.wait()?;
        self.reaped = Some(status);
        Ok(status)
    }
}

/// Kills the tree and confirms that nothing of it lives ([`tree_left_behind`]). A tree that is
/// not confirmed dead is not waited for: that could take forever.
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = self.kill();
        #[cfg(windows)]
        let gone = self.job.settle();
        #[cfg(unix)]
        let gone = unix::settle(self.child.id());
        if gone {
            let _ = self.wait();
            return;
        }
        LEFT_BEHIND.set(true);
        // Its group stays in the table: the leader is not reaped, so the id is still its own.
        #[cfg(unix)]
        std::mem::forget(self.slot.take());
    }
}

thread_local! {
    static LEFT_BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How long a killed tree may take to be gone.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Asks `gone` until it says yes, says it cannot tell, or [`SETTLE`] is over.
fn settled(gone: impl Fn() -> io::Result<bool>) -> bool {
    let deadline = std::time::Instant::now() + SETTLE;
    loop {
        match gone() {
            Ok(true) => return true,
            Ok(false) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(false) | Err(_) => return false,
        }
    }
}

/// Whether this thread dropped a tree that was not confirmed dead (D128): on Windows its job
/// still had a process, on Linux its process group still had one that is no zombie; other Unix
/// systems cannot tell.
pub(crate) fn tree_left_behind() -> bool {
    LEFT_BEHIND.get()
}

/// What a tree around a process another crate spawns needs, taken before that spawn, so that a
/// tree that cannot be made means nothing ran (D130): on Windows its job, on Unix its place in
/// the signal handler's table.
pub(crate) struct Reserved {
    #[cfg(windows)]
    job: windows::Job,
    #[cfg(unix)]
    slot: unix::Slot,
}

impl Reserved {
    /// Reserves the job or the place.
    pub(crate) fn new() -> io::Result<Reserved> {
        Ok(Reserved {
            #[cfg(windows)]
            job: windows::Job::new()?,
            #[cfg(unix)]
            slot: unix::GROUPS.reserve()?,
        })
    }

    /// Puts process `pid`, a child of ordo that was not waited on, in a tree.
    pub(crate) fn adopt(self, pid: u32) -> io::Result<Adopted> {
        #[cfg(windows)]
        let process = windows::Process::open(pid)?;
        #[cfg(windows)]
        self.job.assign_handle(&process)?;
        #[cfg(unix)]
        self.slot.fill(pid);
        Ok(Adopted {
            #[cfg(unix)]
            pid,
            released: false,
            #[cfg(unix)]
            slot: Some(self.slot),
            #[cfg(windows)]
            job: self.job,
            #[cfg(windows)]
            process,
        })
    }
}

/// A tree around a process another crate spawned (the PTY child): on Windows a job the process
/// is assigned to right after its spawn, with a process handle of its own; on Unix the process
/// group the spawner made with `setsid` (portable-pty does). Made by [`Reserved::adopt`]; the
/// caller reaps the process itself, after [`Adopted::release`].
pub(crate) struct Adopted {
    #[cfg(unix)]
    pid: u32,
    released: bool,
    #[cfg(unix)]
    slot: Option<unix::Slot>,
    #[cfg(windows)]
    job: windows::Job,
    #[cfg(windows)]
    process: windows::Process,
}

impl Adopted {
    /// True when the process itself has exited, without reaping it (as [`Tree::exited`]).
    pub(crate) fn exited(&self) -> io::Result<bool> {
        #[cfg(windows)]
        let exited = self.process.exited();
        #[cfg(target_os = "linux")]
        let exited = unix::exited(self.pid);
        #[cfg(all(unix, not(target_os = "linux")))]
        let exited = Ok(false);
        exited
    }

    /// Kills the process and all its descendants; does nothing after [`Adopted::release`].
    pub(crate) fn kill(&self) -> io::Result<()> {
        if self.released {
            return Ok(());
        }
        #[cfg(windows)]
        let killed = self.job.terminate();
        #[cfg(unix)]
        let killed = unix::kill_group(self.pid);
        killed
    }

    /// Whether nothing of the killed tree lives, after waiting a moment for it.
    pub(crate) fn settle(&self) -> bool {
        #[cfg(windows)]
        let gone = self.job.settle();
        #[cfg(unix)]
        let gone = unix::settle(self.pid);
        gone
    }

    /// Whether the caller reaps, or reaped, the process.
    pub(crate) fn released(&self) -> bool {
        self.released
    }

    /// The tree's job, for [`crate::descendants`] (D131): live as long as the tree.
    #[cfg(windows)]
    pub(crate) fn job_handle(&self) -> std::os::windows::io::RawHandle {
        self.job.handle()
    }

    /// Called right before the caller reaps the process: the group id may be reused after
    /// that, so it leaves the interrupt handler's list and [`Adopted::kill`] stops.
    pub(crate) fn release(&mut self) {
        #[cfg(unix)]
        drop(self.slot.take());
        self.released = true;
    }
}

/// As for [`Tree`]; the caller still reaps the process.
impl Drop for Adopted {
    fn drop(&mut self) {
        let _ = self.kill();
        if self.settle() {
            return;
        }
        LEFT_BEHIND.set(true);
        #[cfg(unix)]
        std::mem::forget(self.slot.take());
    }
}

/// Detaches a command from planrun's terminal: on Windows `CREATE_NO_WINDOW`, so the session
/// gets a console of its own and its code page changes stay there; on Unix `setsid`, so a read
/// from `/dev/tty` fails instead of stopping the process group, and on Linux
/// `PR_SET_PDEATHSIG`, so the shell dies with planrun (D71).
pub(crate) fn detach(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows::CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    unix::setsid_on_exec(command);
}

/// Puts this process (the operator client) in a job of its own with `KILL_ON_JOB_CLOSE`, kept
/// open until the process ends (V29, spec 9.1). Its children start in that job, the PTY child
/// too, which portable-pty creates with flags ordo cannot change: a grandchild the PTY child
/// starts before [`Reserved::adopt`] is in this job only, until `crate::descendants` puts it in
/// its run's job; one it cannot find is killed when the operator client ends (D125). Nothing to
/// do on Unix, where the PTY child leads its own process group from its first instruction.
/// Calling it twice is harmless.
pub(crate) fn contain_self() -> io::Result<()> {
    #[cfg(windows)]
    windows::contain_self()?;
    Ok(())
}

/// The job of [`contain_self`], for [`crate::descendants`] (D131): never closed; `None` before.
#[cfg(windows)]
pub(crate) fn outer_job() -> Option<std::os::windows::io::RawHandle> {
    windows::outer_job()
}

/// Installs planrun's interrupt handling (D73). Unix: SIGINT, SIGTERM and SIGHUP kill every
/// session's process group, then end planrun as the signal would. Windows: a console control
/// handler that only swallows Ctrl-C while [`ignore_interrupts`] is on; otherwise Windows ends
/// planrun and the job objects kill the sessions. Call it once, from the main thread.
pub(crate) fn install_interrupts() {
    #[cfg(unix)]
    unix::install();
    #[cfg(windows)]
    windows::install();
}

/// What a signal gives back once the trees are killed (D143): `leave` is written to the terminal,
/// and its settings are those of the first call. `None`: nothing.
#[cfg(unix)]
pub(crate) fn restore_on_signal(leave: Option<&'static str>) {
    unix::restore_on_signal(leave);
}

/// Ctrl-C leaves planrun alone while `on` (the `[o]` shell runs in the foreground).
pub(crate) fn ignore_interrupts(on: bool) {
    IGNORE_INTERRUPT.store(on, Ordering::SeqCst);
}

/// Ends planrun with `code` the way an interrupt does (D73, D91): every session's tree is
/// killed, no destructor runs, nothing more is journaled. Windows: exiting closes every job
/// handle, and `KILL_ON_JOB_CLOSE` kills the trees. Unix: every registered process group is
/// killed first, as the signal handler does.
pub(crate) fn end_now(code: i32) -> ! {
    #[cfg(unix)]
    unix::GROUPS.kill_all();
    std::process::exit(code)
}

#[cfg(unix)]
mod unix {
    use std::ffi::c_void;
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    use super::IGNORE_INTERRUPT;

    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGKILL: i32 = 9;
    const SIGTERM: i32 = 15;
    const ESRCH: i32 = 3;
    /// `SIG_DFL`.
    const DEFAULT: usize = 0;

    unsafe extern "C" {
        fn setsid() -> i32;
        fn kill(pid: i32, signal: i32) -> i32;
        fn signal(signum: i32, handler: usize) -> usize;
        fn raise(signum: i32) -> i32;
        fn write(fd: i32, bytes: *const c_void, len: usize) -> isize;
        fn tcgetattr(fd: i32, settings: *mut c_void) -> i32;
        fn tcsetattr(fd: i32, when: i32, settings: *const c_void) -> i32;
    }

    const STDIN: i32 = 0;
    const STDOUT: i32 = 1;
    /// `TCSANOW`.
    const NOW: i32 = 0;
    /// Linux and macOS.
    const SIGTTOU: i32 = 22;
    /// `SIG_IGN`.
    const IGNORE: usize = 1;

    /// A terminal's settings as `tcgetattr` wrote them. They are only given back, never read, so
    /// their layout does not matter; `struct termios` takes 60 bytes on Linux, 72 on macOS.
    struct Settings([u64; 32]);

    /// The terminal as it was: its settings when they could be read, and what leaves the screen.
    struct Before {
        settings: Option<Settings>,
        leave: &'static str,
    }

    static BEFORE: OnceLock<Before> = OnceLock::new();
    static RESTORE: AtomicBool = AtomicBool::new(false);

    pub(super) fn restore_on_signal(leave: Option<&'static str>) {
        if let Some(leave) = leave {
            BEFORE.get_or_init(|| {
                let mut settings = Settings([0; 32]);
                // SAFETY: the buffer is larger than any `struct termios` and aligned for it.
                let read = unsafe { tcgetattr(STDIN, settings.0.as_mut_ptr().cast()) } == 0;
                let settings = read.then_some(settings);
                Before { settings, leave }
            });
        }
        RESTORE.store(leave.is_some(), Ordering::SeqCst);
    }

    /// Only async-signal-safe calls: atomics (a set `OnceLock` is one), `signal`, `write` and
    /// `tcsetattr`. The terminal may be gone; every error is ignored.
    fn give_back() {
        let on = RESTORE.load(Ordering::SeqCst);
        let Some(before) = BEFORE.get().filter(|_| on) else {
            return;
        };
        let leave = before.leave.as_bytes();
        // SAFETY: SIGTTOU would stop a process in the background here, so it is ignored first;
        // `leave` and the settings live for the whole program, and `tcgetattr` wrote these.
        unsafe {
            signal(SIGTTOU, IGNORE);
            write(STDOUT, leave.as_ptr().cast(), leave.len());
            if let Some(settings) = &before.settings {
                tcsetattr(STDIN, NOW, settings.0.as_ptr().cast());
            }
        }
    }

    /// A free slot.
    const FREE: i32 = 0;
    /// A slot taken for a process that is not spawned yet; never a group to kill.
    const RESERVED: i32 = -1;

    /// The process groups of the live sessions, for the signal handler, which may neither
    /// allocate nor lock.
    pub(super) struct Groups<const N: usize>([AtomicI32; N]);

    pub(super) static GROUPS: Groups<64> = Groups::new();

    /// One place in a table, free again when dropped. It is dropped right before the group's
    /// leader is reaped, so the handler never signals a group id that may be reused.
    pub(super) struct Slot(&'static AtomicI32);

    impl Slot {
        /// Names the group: `pid` leads it.
        pub(super) fn fill(&self, pid: u32) {
            // Linux and macOS process ids fit; one that does not would be no group to kill.
            let pid = i32::try_from(pid).unwrap_or(RESERVED);
            self.0.store(pid, Ordering::SeqCst);
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.store(FREE, Ordering::SeqCst);
        }
    }

    impl<const N: usize> Groups<N> {
        pub(super) const fn new() -> Self {
            Groups([const { AtomicI32::new(FREE) }; N])
        }

        /// Takes a slot, before the spawn (D130).
        pub(super) fn reserve(&'static self) -> io::Result<Slot> {
            self.0
                .iter()
                .find(|slot| {
                    slot.compare_exchange(FREE, RESERVED, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                })
                .map(Slot)
                .ok_or_else(|| {
                    io::Error::other(format!("ordo already runs {N} processes, its maximum"))
                })
        }

        /// Kills every group in the table. Only async-signal-safe calls (atomics and `kill`), so
        /// the signal handler may call it.
        pub(super) fn kill_all(&self) {
            for slot in &self.0 {
                let pid = slot.load(Ordering::SeqCst);
                if pid > 0 {
                    // SAFETY: `kill` takes plain integers; the slot is freed before its leader
                    // is reaped, so the group id is still the session's.
                    unsafe { kill(-pid, SIGKILL) };
                }
            }
        }
    }

    /// Kills every registered group, gives the terminal back, then ends planrun the way `signum`
    /// would. Only async-signal-safe calls: atomics, `kill`, `signal`, `raise` and those of
    /// [`give_back`].
    extern "C" fn on_signal(signum: i32) {
        if signum == SIGINT && IGNORE_INTERRUPT.load(Ordering::SeqCst) {
            super::INTERRUPTED.store(true, Ordering::SeqCst);
            return;
        }
        GROUPS.kill_all();
        give_back();
        // SAFETY: restoring the default action and raising the signal again ends the process
        // as the signal would have; both calls are async-signal-safe.
        unsafe {
            signal(signum, DEFAULT);
            raise(signum);
        }
    }

    pub(super) fn install() {
        let handler = on_signal as extern "C" fn(i32) as usize;
        for signum in [SIGINT, SIGTERM, SIGHUP] {
            // SAFETY: `handler` is an `extern "C" fn(i32)` that lives for the whole program and
            // does only async-signal-safe work.
            unsafe { signal(signum, handler) };
        }
    }

    pub(super) fn setsid_on_exec(command: &mut Command) {
        let parent = std::process::id();
        // SAFETY: the closure runs in the forked child before exec. It only calls `setsid`,
        // `prctl` and `getppid`, which are async-signal-safe, and builds an `io::Error` from
        // errno, which allocates nothing; it touches no lock or memory shared with the parent.
        unsafe {
            command.pre_exec(move || {
                // SAFETY: `setsid` takes no arguments and only changes the calling process.
                if setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                linux::die_with_parent(parent)?;
                #[cfg(not(target_os = "linux"))]
                let _ = parent;
                Ok(())
            });
        }
    }

    /// Kills the process group led by `pid`. The caller guarantees `pid` was not waited on yet,
    /// so the group id is still this tree's (a zombie leader keeps it reserved).
    pub(super) fn kill_group(pid: u32) -> io::Result<()> {
        let Ok(pid) = i32::try_from(pid) else {
            return Err(io::Error::other("process id out of range"));
        };
        // SAFETY: `kill` takes plain integers; a negative pid names the process group, which
        // `setsid` made equal to the session's pid.
        if unsafe { kill(-pid, SIGKILL) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(ESRCH) {
            return Ok(());
        }
        Err(e)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn exited(pid: u32) -> io::Result<bool> {
        linux::exited(pid)
    }

    /// Whether the process group `pgid` has only zombies left, after waiting a moment for it.
    pub(super) fn settle(pgid: u32) -> bool {
        #[cfg(target_os = "linux")]
        let gone = super::settled(|| linux::group_is_dead(pgid));
        #[cfg(not(target_os = "linux"))]
        let gone = super::settled(|| Err(io::Error::other(format!("no way to list {pgid}"))));
        gone
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use std::io;

        const PR_SET_PDEATHSIG: i32 = 1;
        const P_PID: i32 = 1;
        const WNOHANG: i32 = 1;
        const WEXITED: i32 = 4;
        const WNOWAIT: i32 = 0x0100_0000;

        /// `siginfo_t` is 128 bytes; only `si_signo`, its first field, is read.
        #[repr(C, align(8))]
        struct SigInfo {
            signo: i32,
            rest: [i32; 31],
        }

        unsafe extern "C" {
            fn prctl(option: i32, ...) -> i32;
            fn getppid() -> i32;
            fn waitid(idtype: i32, id: u32, info: *mut SigInfo, options: i32) -> i32;
        }

        /// In the forked child: SIGKILL when the parent dies, and refuse to start when it
        /// already has (the parent then is no longer `parent`). The signal follows the thread
        /// that spawned the child, not the process, so that thread must live until the child is
        /// reaped: a run's thread spawns and waits for its own steps (D102).
        pub(super) fn die_with_parent(parent: u32) -> io::Result<()> {
            // SAFETY: `prctl(PR_SET_PDEATHSIG, sig)` takes the signal as an unsigned long and
            // changes only the calling process.
            if unsafe { prctl(PR_SET_PDEATHSIG, super::SIGKILL as u64) } == -1 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `getppid` takes no arguments and cannot fail.
            let now = unsafe { getppid() };
            if u32::try_from(now).ok() != Some(parent) {
                return Err(io::Error::from_raw_os_error(super::ESRCH));
            }
            Ok(())
        }

        /// Whether `pid` has exited, leaving it a zombie (`WNOWAIT`): the kernel sets
        /// `si_signo` to SIGCHLD when it has and to 0 when it has not.
        pub(super) fn exited(pid: u32) -> io::Result<bool> {
            let mut info = SigInfo {
                signo: 0,
                rest: [0; 31],
            };
            // SAFETY: `info` is a writable, 8-aligned, 128-byte `siginfo_t`; the flags make the
            // call return at once and leave the child unreaped.
            let r = unsafe { waitid(P_PID, pid, &raw mut info, WEXITED | WNOHANG | WNOWAIT) };
            if r == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(info.signo != 0)
        }

        /// Whether no process of group `pgid` lives, from `/proc/<pid>/stat`: the fields after the
        /// name, which is in parentheses and may hold any character, are the state, the parent
        /// and the group.
        pub(super) fn group_is_dead(pgid: u32) -> io::Result<bool> {
            for entry in std::fs::read_dir("/proc")? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
                    continue;
                }
                // A process that ended since the listing has no file, or none that can be read.
                let Ok(stat) = std::fs::read(entry.path().join("stat")) else {
                    continue;
                };
                if lives_in(&String::from_utf8_lossy(&stat), pgid) {
                    return Ok(false);
                }
            }
            Ok(true)
        }

        fn lives_in(stat: &str, pgid: u32) -> bool {
            let Some((_, rest)) = stat.rsplit_once(')') else {
                return false;
            };
            let mut fields = rest.split_ascii_whitespace();
            let (state, group) = (fields.next(), fields.nth(1));
            let dead = matches!(state, Some("Z" | "X" | "x"));
            !dead && group.and_then(|g| g.parse().ok()) == Some(pgid)
        }

        #[cfg(test)]
        mod tests {
            #[test]
            fn a_stat_line_is_read_after_the_last_parenthesis() {
                let lives = |stat: &str| super::lives_in(stat, 42);
                assert!(lives("7 (a) S 1 42) S 1 42 42 0"));
                assert!(!lives("7 (sh) Z 1 42 42 0"));
                assert!(!lives("7 (sh) R 42 41 42 0"));
                assert!(!lives("broken"));
            }

            #[test]
            fn siginfo_is_128_bytes() {
                assert_eq!(size_of::<super::SigInfo>(), 128);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::{AsRawHandle, RawHandle};
    use std::process::Child;
    use std::sync::atomic::Ordering;
    use std::sync::{Mutex, PoisonError};

    use super::IGNORE_INTERRUPT;

    type Handle = *mut c_void;

    const BASIC_ACCOUNTING_INFORMATION: i32 = 1;
    const BASIC_PROCESS_ID_LIST: i32 = 3;
    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const ERROR_MORE_DATA: i32 = 234;
    pub(super) const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_FAILED: u32 = 0xFFFF_FFFF;
    const CTRL_C_EVENT: u32 = 0;
    /// `PROCESS_TERMINATE | PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE`.
    const ADOPT_ACCESS: u32 = 0x0001 | 0x0100 | 0x1000 | 0x0010_0000;
    const CTRL_BREAK_EVENT: u32 = 1;
    /// `CREATE_NO_WINDOW`: a console of the child's own.
    pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// `CREATE_SUSPENDED`: the primary thread waits for `ResumeThread`.
    pub(super) const CREATE_SUSPENDED: u32 = 0x0000_0004;
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const RESUME_FAILED: u32 = 0xFFFF_FFFF;

    /// `THREADENTRY32`, laid out by hand; the size is tested.
    #[repr(C)]
    #[derive(Default)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        thread_id: u32,
        owner_process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, laid out by hand; the size is tested.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct ExtendedLimitInformation {
        basic: BasicLimitInformation,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    /// `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION`, laid out by hand; the size is tested.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct AccountingInformation {
        times: [i64; 4],
        page_faults: u32,
        total_processes: u32,
        active_processes: u32,
        terminated_processes: u32,
    }

    /// `JOBOBJECT_BASIC_PROCESS_ID_LIST` with room for 1024 ids.
    #[repr(C)]
    struct ProcessIds {
        assigned: u32,
        listed: u32,
        ids: [usize; 1024],
    }

    impl Default for ProcessIds {
        fn default() -> ProcessIds {
            ProcessIds {
                assigned: 0,
                listed: 0,
                ids: [0; 1024],
            }
        }
    }

    type CtrlHandler = unsafe extern "system" fn(u32) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(
            job: Handle,
            class: i32,
            info: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn SetConsoleCtrlHandler(handler: Option<CtrlHandler>, add: i32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
        fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
        fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
        fn OpenThread(access: u32, inherit: i32, thread_id: u32) -> Handle;
        fn ResumeThread(thread: Handle) -> u32;
        fn GetCurrentProcess() -> Handle;
        fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
    }

    /// A handle closed on drop.
    struct Owned(Handle);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by this module and is closed only here, once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// The thread ids of process `pid`, from a Toolhelp snapshot.
    fn threads_of(pid: u32) -> io::Result<Vec<u32>> {
        // SAFETY: plain integer arguments; an invalid result is checked.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = Owned(snapshot);
        let mut entry = ThreadEntry {
            size: size_of::<ThreadEntry>() as u32,
            ..ThreadEntry::default()
        };
        let mut ids = Vec::new();
        // SAFETY: `entry` is a writable `THREADENTRY32` with `dwSize` set; the snapshot is live.
        let mut more = unsafe { Thread32First(snapshot.0, &raw mut entry) } != 0;
        while more {
            if entry.owner_process_id == pid {
                ids.push(entry.thread_id);
            }
            // SAFETY: as above.
            more = unsafe { Thread32Next(snapshot.0, &raw mut entry) } != 0;
        }
        Ok(ids)
    }

    /// Resumes process `pid`, created with [`CREATE_SUSPENDED`]: its one thread is resumed.
    pub(super) fn resume(pid: u32) -> io::Result<()> {
        let threads = threads_of(pid)?;
        if threads.is_empty() {
            return Err(io::Error::other("the suspended process has no thread"));
        }
        for id in threads {
            // SAFETY: plain integer arguments; a null result is checked.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, id) };
            if thread.is_null() {
                return Err(io::Error::last_os_error());
            }
            let thread = Owned(thread);
            // SAFETY: `thread.0` is a live thread handle with THREAD_SUSPEND_RESUME access.
            if unsafe { ResumeThread(thread.0) } == RESUME_FAILED {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// The operator client's own job, kept open (never closed) until the process ends.
    static OUTER: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

    /// See [`super::contain_self`].
    pub(super) fn contain_self() -> io::Result<()> {
        if OUTER.get().is_some() {
            return Ok(());
        }
        let job = Job::new()?;
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that needs no closing; the job
        // handle is live.
        if unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // The handle stays open for the life of the process; closing it would kill ordo.
        let handle = job.0 as usize;
        std::mem::forget(job);
        let _ = OUTER.set(handle);
        Ok(())
    }

    /// See [`super::outer_job`].
    pub(super) fn outer_job() -> Option<RawHandle> {
        OUTER.get().map(|job| *job as RawHandle)
    }

    /// Whether the process behind `process` is in the operator client's own job.
    #[cfg(test)]
    pub(super) fn in_outer_job(process: Handle) -> io::Result<bool> {
        let Some(job) = OUTER.get() else {
            return Ok(false);
        };
        in_job(process, *job as Handle)
    }

    /// Whether the process behind the live handle `process` is in `job`, a live job handle.
    fn in_job(process: Handle, job: Handle) -> io::Result<bool> {
        let mut result = 0i32;
        // SAFETY: both handles are live; `result` is a valid out pointer.
        if unsafe { IsProcessInJob(process, job, &raw mut result) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(result != 0)
    }

    /// A job object that kills its processes when its last handle closes, and the processes it
    /// was told to kill: the job counts one as gone about a millisecond before it is.
    pub(super) struct Job(Handle, Mutex<Vec<Process>>);

    // SAFETY: a job object handle is a kernel handle; any thread may use or close it.
    unsafe impl Send for Job {}

    impl Job {
        /// A new anonymous job with `KILL_ON_JOB_CLOSE`, read back to check it is set.
        pub(super) fn new() -> io::Result<Job> {
            // SAFETY: both arguments may be null (default security, no name).
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(handle, Mutex::default());
            let mut info = ExtendedLimitInformation::default();
            info.basic.limit_flags = KILL_ON_JOB_CLOSE;
            let len = size_of::<ExtendedLimitInformation>() as u32;
            // SAFETY: `info` is a live, correctly sized `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`
            // for the class passed, and `job.0` is the handle created above.
            let set = unsafe {
                SetInformationJobObject(
                    job.0,
                    EXTENDED_LIMIT_INFORMATION,
                    (&raw const info).cast(),
                    len,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            if job.limit_flags()? & KILL_ON_JOB_CLOSE == 0 {
                return Err(io::Error::other(
                    "the job object did not keep KILL_ON_JOB_CLOSE",
                ));
            }
            Ok(job)
        }

        /// The handle, live as long as the job.
        pub(super) fn handle(&self) -> RawHandle {
            self.0.cast()
        }

        /// The job's limit flags, as Windows reports them.
        pub(super) fn limit_flags(&self) -> io::Result<u32> {
            let mut info = ExtendedLimitInformation::default();
            let mut returned = 0u32;
            let len = size_of::<ExtendedLimitInformation>() as u32;
            // SAFETY: `info` is writable and `len` bytes long; `returned` is a valid out
            // pointer; `self.0` is a live job handle.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.0,
                    EXTENDED_LIMIT_INFORMATION,
                    (&raw mut info).cast(),
                    len,
                    &raw mut returned,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if returned != len {
                return Err(io::Error::other(
                    "the job's limit information has another size",
                ));
            }
            Ok(info.basic.limit_flags)
        }

        /// Kills what is left in the job and says whether it is empty, after waiting a moment.
        pub(super) fn settle(&self) -> bool {
            let _ = self.terminate();
            super::settled(|| {
                let killed = self.1.lock().unwrap_or_else(PoisonError::into_inner);
                for process in killed.iter() {
                    if !process.exited()? {
                        return Ok(false);
                    }
                }
                Ok(self.active()? == 0)
            })
        }

        /// The processes of the job that can be opened now, at most as many as [`ProcessIds`]
        /// holds.
        pub(super) fn processes(&self) -> io::Result<Vec<Process>> {
            let mut list = ProcessIds::default();
            let len = size_of::<ProcessIds>() as u32;
            // SAFETY: `list` is writable and `len` bytes long, laid out as the class asked for;
            // the returned length may be null; `self.0` is a live job handle.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.0,
                    BASIC_PROCESS_ID_LIST,
                    (&raw mut list).cast(),
                    len,
                    std::ptr::null_mut(),
                )
            };
            // With more processes than fit, the list is filled all the same.
            if ok == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(ERROR_MORE_DATA) {
                    return Err(e);
                }
            }
            let ids = list.ids.iter().take(list.listed as usize);
            Ok(ids
                .filter_map(|id| Process::open(u32::try_from(*id).ok()?).ok())
                // The id may be another process's by now.
                .filter(|p| in_job(p.0, self.0).unwrap_or(false))
                .collect())
        }

        /// How many processes of the job live.
        pub(super) fn active(&self) -> io::Result<u32> {
            let mut info = AccountingInformation::default();
            let mut returned = 0u32;
            let len = size_of::<AccountingInformation>() as u32;
            // SAFETY: `info` is writable and `len` bytes long, the size of the class asked for;
            // `returned` is a valid out pointer; `self.0` is a live job handle.
            let ok = unsafe {
                QueryInformationJobObject(
                    self.0,
                    BASIC_ACCOUNTING_INFORMATION,
                    (&raw mut info).cast(),
                    len,
                    &raw mut returned,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(info.active_processes)
        }

        /// Puts `child` in the job. The session is assigned right after its spawn and before
        /// planrun writes its first line; a shell starts no child before it reads a block, so
        /// no descendant can escape between the two.
        pub(super) fn assign(&self, child: &Child) -> io::Result<()> {
            let process = child.as_raw_handle();
            // SAFETY: `self.0` is a live job handle and `process` the live handle `Child`
            // owns; the call keeps neither.
            if unsafe { AssignProcessToJobObject(self.0, process.cast()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Puts the process behind `process` in the job.
        pub(super) fn assign_handle(&self, process: &Process) -> io::Result<()> {
            // SAFETY: `self.0` is a live job handle and `process.0` a live process handle;
            // the call keeps neither.
            if unsafe { AssignProcessToJobObject(self.0, process.0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Kills every process in the job, and keeps a handle to each for [`Job::settle`].
        pub(super) fn terminate(&self) -> io::Result<()> {
            let dying = self.processes().unwrap_or_default();
            let mut killed = self.1.lock().unwrap_or_else(PoisonError::into_inner);
            killed.extend(dying);
            drop(killed);
            // SAFETY: `self.0` is a live job handle.
            if unsafe { TerminateJobObject(self.0, 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle was created by `new` and is closed only here, once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// A process handle ordo opened, closed on drop.
    pub(super) struct Process(Handle);

    // SAFETY: a process handle is a kernel handle; any thread may use or close it.
    unsafe impl Send for Process {}

    impl Process {
        /// Opens process `pid` for assignment, termination and waiting.
        pub(super) fn open(pid: u32) -> io::Result<Process> {
            // SAFETY: plain integer arguments; a null result is checked.
            let handle = unsafe { OpenProcess(ADOPT_ACCESS, 0, pid) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Process(handle))
        }

        /// Whether the process has exited: a zero-timeout wait on the handle.
        pub(super) fn exited(&self) -> io::Result<bool> {
            // SAFETY: `self.0` is live until drop; a zero timeout never blocks.
            match unsafe { WaitForSingleObject(self.0, 0) } {
                WAIT_OBJECT_0 => Ok(true),
                WAIT_FAILED => Err(io::Error::last_os_error()),
                _ => Ok(false),
            }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by `open` and is closed only here, once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Whether `child` has exited: a zero-timeout wait on the process handle `Child` owns.
    pub(super) fn exited(child: &Child) -> io::Result<bool> {
        // SAFETY: the handle is live for as long as `child`; a zero timeout never blocks.
        match unsafe { WaitForSingleObject(child.as_raw_handle().cast(), 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Ok(false),
        }
    }

    /// Swallows Ctrl-C and Ctrl-Break while the `[o]` shell runs; otherwise passes them on to
    /// the default handler, which ends planrun. A handler routine, not `SetConsoleCtrlHandler`
    /// with a null routine: that flag is inherited by child processes, so the shell and its
    /// commands would ignore Ctrl-C too.
    unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
        let interrupt = kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT;
        let swallow = interrupt && IGNORE_INTERRUPT.load(Ordering::SeqCst);
        if swallow {
            super::INTERRUPTED.store(true, Ordering::SeqCst);
        }
        i32::from(swallow)
    }

    pub(super) fn install() {
        // SAFETY: `on_ctrl` is a `system` function that lives for the whole program and only
        // reads an atomic.
        unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[cfg(target_pointer_width = "64")]
        #[test]
        fn the_limit_information_has_windows_size() {
            assert_eq!(size_of::<ExtendedLimitInformation>(), 144);
        }

        #[test]
        fn the_thread_entry_has_windows_size() {
            assert_eq!(size_of::<ThreadEntry>(), 28);
        }

        #[cfg(target_pointer_width = "64")]
        #[test]
        fn the_accounting_information_has_windows_size() {
            assert_eq!(size_of::<AccountingInformation>(), 48);
        }

        #[test]
        fn a_new_job_kills_on_close() {
            let job = Job::new().unwrap_or_else(|e| panic!("{e}"));
            let flags = job.limit_flags().unwrap_or_else(|e| panic!("{e}"));
            assert_ne!(flags & KILL_ON_JOB_CLOSE, 0, "limit flags {flags:#x}");
        }

        #[test]
        fn the_control_handler_swallows_ctrl_c_only_while_ignoring() {
            super::super::ignore_interrupts(true);
            // SAFETY: calling the handler directly only reads the atomic.
            let (c, close) = unsafe { (on_ctrl(CTRL_C_EVENT), on_ctrl(2)) };
            super::super::ignore_interrupts(false);
            // SAFETY: as above.
            let after = unsafe { on_ctrl(CTRL_C_EVENT) };
            assert_eq!((c, close, after), (1, 0, 0));
        }
    }
}

/// Whether process `pid` still runs. Windows: the process can be opened and has not exited.
/// Linux: `/proc/<pid>/stat` exists and the process is not a zombie.
pub(crate) fn alive(pid: u32) -> bool {
    #[cfg(windows)]
    let alive = windows::Process::open(pid)
        .and_then(|p| p.exited())
        .is_ok_and(|exited| !exited);
    #[cfg(unix)]
    let alive = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| s.rsplit_once(") ").map(|(_, rest)| !rest.starts_with('Z')))
        .unwrap_or(false);
    alive
}

/// Waits up to 10 s for process `pid` to end (tests).
#[cfg(test)]
pub(crate) fn gone(pid: u32) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive(pid) {
        if std::time::Instant::now() > until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    true
}

/// A script for the dialect `sh` that starts a busy grandchild, prints `gc=<pid>` (the Windows
/// pid under MSYS2, from `/proc/<pid>/winpid`) and waits for it; only shell builtins, so the
/// environment allowlist's `PATH` does not matter (tests).
#[cfg(test)]
pub(crate) const GRANDCHILD: &str = "( while :; do :; done ) &\nif [ -r /proc/$!/winpid ]; then read w < /proc/$!/winpid; else w=$!; fi\necho \"gc=$w\"\nwait\n";

/// The grandchild of a [`GRANDCHILD`] script: that it is gone says nothing unless it lived.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Grandchild {
    pid: Option<u32>,
    lived: bool,
}

#[cfg(test)]
impl Grandchild {
    /// Whether `output` has the pid. The first time it does, this looks 500 ms later whether the
    /// process still runs.
    pub(crate) fn seen(&mut self, output: &[u8]) -> bool {
        if self.pid.is_some() {
            return true;
        }
        let text = String::from_utf8_lossy(output);
        let rest = text.split_once("gc=").map_or("", |(_, rest)| rest);
        // Digits at the very end may be half of the pid.
        let end = rest.find(|c: char| !c.is_ascii_digit());
        self.pid = end.and_then(|end| rest[..end].parse().ok());
        let Some(pid) = self.pid else {
            return false;
        };
        std::thread::sleep(std::time::Duration::from_millis(500));
        self.lived = alive(pid);
        true
    }

    /// The pid of a grandchild that lived 500 ms after it was seen; `output` is what the step said.
    pub(crate) fn lived(&self, output: &[u8]) -> u32 {
        let said = String::from_utf8_lossy(output);
        assert!(self.lived, "no living grandchild {:?}: {said:?}", self.pid);
        self.pid.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::Tree;
    use crate::shells::{self, Shell};

    /// D130, on tables of the tests' own: the other tests use the real one.
    #[cfg(unix)]
    #[test]
    fn a_full_table_fails_the_spawn_before_anything_runs() {
        static TABLE: super::unix::Groups<1> = super::unix::Groups::new();
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let marker = std::env::temp_dir().join(format!("ordo-slots-{}", std::process::id()));
        let run = || {
            let slot = TABLE.reserve()?;
            let mut command = Command::new(&sh);
            command.args(["-c", ": > \"$0\""]).arg(&marker);
            let (mut tree, pipes) = Tree::spawn_in(slot, &mut command, false)?;
            drop(pipes);
            tree.wait()
        };
        let taken = TABLE.reserve().unwrap_or_else(|e| panic!("{e}"));
        let full = run().err().map(|e| e.to_string());
        assert_eq!(
            full.as_deref(),
            Some("ordo already runs 1 processes, its maximum")
        );
        assert!(!marker.exists(), "the command ran without a slot");
        drop(taken);
        assert!(run().unwrap_or_else(|e| panic!("{e}")).success());
        let ran = std::fs::remove_file(&marker);
        assert!(ran.is_ok(), "{ran:?}");
        assert!(TABLE.reserve().is_ok(), "the reaped tree kept its slot");
    }

    #[cfg(unix)]
    #[test]
    fn the_handler_kills_filled_slots_and_skips_reserved_ones() {
        static TABLE: super::unix::Groups<2> = super::unix::Groups::new();
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let reserved = TABLE.reserve().unwrap_or_else(|e| panic!("{e}"));
        let slot = TABLE.reserve().unwrap_or_else(|e| panic!("{e}"));
        let mut command = Command::new(sh);
        command.args(["-c", "read x"]);
        let (mut tree, pipes) =
            Tree::spawn_in(slot, &mut command, true).unwrap_or_else(|e| panic!("{e}"));
        TABLE.kill_all();
        let status = tree.wait().unwrap_or_else(|e| panic!("{e}"));
        assert!(!status.success(), "{status}");
        drop((pipes, reserved));
    }

    #[cfg(windows)]
    #[test]
    fn a_contained_client_s_children_start_in_its_job() {
        use std::os::windows::io::AsRawHandle;
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        super::contain_self().unwrap_or_else(|e| panic!("{e}"));
        super::contain_self().unwrap_or_else(|e| panic!("{e}"));
        let mut command = Command::new(sh);
        command.args(["-c", "read x"]);
        let (mut tree, pipes) = Tree::spawn(&mut command, true).unwrap_or_else(|e| panic!("{e}"));
        let inside = super::windows::in_outer_job(tree.child.as_raw_handle().cast());
        tree.kill().unwrap_or_else(|e| panic!("{e}"));
        let _ = tree.wait();
        drop(pipes);
        assert!(inside.unwrap_or_else(|e| panic!("{e}")));
    }

    /// What the drop relies on: a live tree is not reported as dead, a killed one is.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_live_tree_is_not_confirmed_dead_and_a_dropped_one_is_d128() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        let mut command = Command::new(sh);
        command.args(["-c", "read x"]);
        let (tree, pipes) = Tree::spawn(&mut command, true).unwrap_or_else(|e| panic!("{e}"));
        let pid = tree.child.id();
        #[cfg(windows)]
        {
            assert!(tree.job.active().unwrap_or_else(|e| panic!("{e}")) > 0);
            assert!(!tree.job.processes().unwrap_or_default().is_empty());
        }
        #[cfg(unix)]
        assert!(!super::unix::settle(pid));
        drop(tree);
        assert!(!super::tree_left_behind());
        assert!(!super::alive(pid));
        drop(pipes);
    }

    #[test]
    fn a_killed_tree_ends_and_kill_after_wait_does_nothing() {
        let Some(sh) = shells::for_test(Shell::Sh) else {
            return;
        };
        // `read` waits on stdin, which the tree keeps open.
        let mut command = Command::new(sh);
        command.args(["-c", "read x"]);
        let (mut tree, pipes) = Tree::spawn(&mut command, true).unwrap_or_else(|e| panic!("{e}"));
        let started = Instant::now();
        assert!(!tree.exited().unwrap_or_else(|e| panic!("{e}")));
        tree.kill().unwrap_or_else(|e| panic!("{e}"));
        let until = Instant::now() + Duration::from_secs(10);
        while !tree.exited().unwrap_or_else(|e| panic!("{e}")) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if cfg!(any(windows, target_os = "linux")) {
            assert!(tree.exited().unwrap_or_else(|e| panic!("{e}")));
        }
        let status = tree.wait().unwrap_or_else(|e| panic!("{e}"));
        assert!(!status.success(), "{status}");
        assert!(started.elapsed() < Duration::from_secs(10));
        tree.kill().unwrap_or_else(|e| panic!("{e}"));
        drop(pipes);
    }
}
