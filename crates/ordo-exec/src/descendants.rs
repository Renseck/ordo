//! The early descendants of a Windows PTY step (D125, D131; spec 9.1). portable-pty creates the
//! PTY child with flags ordo cannot change, so the child runs before it is in its run's job
//! (V29), and a process it starts in that time is in the operator client's own job only: it
//! would survive the run's cancel (V42). [`join`] puts those processes in the run's job.
//!
//! What stays outside is a process whose parent had already exited when the processes were
//! listed. It ends with the operator client.
//!
//! The `unsafe` calls (D20, D131) are the process list of a job, the process snapshot with
//! parent ids, a process's creation time and its assignment to a job, each declared by hand.

#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::RawHandle;

use crate::kill::{Adopted, outer_job};

type Handle = *mut c_void;

/// `JobObjectBasicProcessIdList`.
const PROCESS_ID_LIST: i32 = 3;
const ERROR_INVALID_PARAMETER: i32 = 87;
const ERROR_NO_MORE_FILES: i32 = 18;
const ERROR_MORE_DATA: i32 = 234;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
/// `PROCESS_TERMINATE | PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION`: what assigning a
/// process to a job and reading its times need.
const JOIN_ACCESS: u32 = 0x0001 | 0x0100 | 0x1000;
/// The words before the ids in `JOBOBJECT_BASIC_PROCESS_ID_LIST`: two 32-bit counts.
const LIST_HEADER: usize = 8 / size_of::<usize>();

/// `PROCESSENTRY32W`, laid out by hand; the size is tested.
#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    process_id: u32,
    default_heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_process_id: u32,
    base_priority: i32,
    flags: u32,
    exe_file: [u16; 260],
}

/// `FILETIME`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryInformationJobObject(
        job: Handle,
        class: i32,
        info: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
}

/// A handle closed on drop.
struct Owned(Handle);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed only here, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// A process: its id cannot be reused while its handle is open.
struct Opened {
    handle: Owned,
    created: u64,
}

/// What the search needs to know of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    pid: u32,
    parent: u32,
    /// When it was created; `None` when it could not be read.
    created: Option<u64>,
}

/// Puts every process that the tree's own process `pid` started before it was in its job into
/// that job. It repeats until a pass finds nothing outside the job: from then on every new
/// descendant starts inside. Without the operator client's own job there is nothing to list,
/// and tty steps are refused (D27).
pub(crate) fn join(tree: &Adopted, pid: u32) -> io::Result<()> {
    let Some(outer) = outer_job() else {
        return Ok(());
    };
    join_from(outer.cast(), tree.job_handle(), pid)
}

fn join_from(outer: Handle, job: RawHandle, root: u32) -> io::Result<()> {
    let job: Handle = job.cast();
    // Every descendant found, held open so that no id is reused while the search goes on.
    let mut held = BTreeMap::from([(root, open(root)?)]);
    loop {
        // Opened before the snapshot: an id in it is then still the process that was opened.
        let mut opened = BTreeMap::new();
        for id in members(outer)? {
            if held.contains_key(&id) {
                continue;
            }
            match open(id) {
                Ok(o) => {
                    opened.insert(id, Ok(o));
                }
                Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER) => {}
                Err(e) => {
                    opened.insert(id, Err(e));
                }
            }
        }
        let parents = parents()?;
        let seen: Vec<Seen> = opened
            .iter()
            .filter_map(|(id, o)| {
                Some(Seen {
                    pid: *id,
                    parent: *parents.get(id)?,
                    created: o.as_ref().ok().map(|o| o.created),
                })
            })
            .collect();
        let known = held.iter().map(|(id, o)| (*id, o.created)).collect();
        let mut added = false;
        for id in descendants(known, &seen) {
            let Some(found) = opened.remove(&id) else {
                continue;
            };
            let found = found?;
            added |= assign(job, &found.handle)?;
            held.insert(id, found);
        }
        if !added {
            return Ok(());
        }
    }
}

/// The processes of `seen` that descend from `known` (id to creation time), by parent chain. A
/// parent counts only when it was created no later than its child: ids are reused. A child
/// whose creation time could not be read counts, so that it is reported and never skipped.
fn descendants(mut known: BTreeMap<u32, u64>, seen: &[Seen]) -> Vec<u32> {
    let mut found = Vec::new();
    loop {
        let next = seen.iter().find(|p| {
            let parent = known.get(&p.parent);
            let older = parent.is_some_and(|at| p.created.is_none_or(|c| *at <= c));
            older && !known.contains_key(&p.pid)
        });
        let Some(p) = next else {
            return found;
        };
        // Without a time nothing is known to descend from it; the caller fails on it anyway.
        known.insert(p.pid, p.created.unwrap_or(u64::MAX));
        found.push(p.pid);
    }
}

/// Puts a process in `job`; false when it is in it already, or has exited meanwhile.
fn assign(job: Handle, process: &Owned) -> io::Result<bool> {
    if in_job(job, process)? {
        return Ok(false);
    }
    // SAFETY: both handles are live; the call keeps neither.
    if unsafe { AssignProcessToJobObject(job, process.0) } != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if exited(process)? {
        return Ok(false);
    }
    Err(error)
}

fn in_job(job: Handle, process: &Owned) -> io::Result<bool> {
    let mut result = 0i32;
    // SAFETY: both handles are live; `result` is a valid out pointer.
    if unsafe { IsProcessInJob(process.0, job, &raw mut result) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result != 0)
}

/// The creation and exit time of a process; the exit time is 0 while it runs.
fn times(process: &Owned) -> io::Result<(u64, u64)> {
    let mut times = [FileTime::default(); 4];
    let [creation, exit, kernel, user] = &mut times;
    // SAFETY: the handle is live and has query access; the four out pointers are valid.
    if unsafe { GetProcessTimes(process.0, creation, exit, kernel, user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let joined = |t: FileTime| u64::from(t.high) << 32 | u64::from(t.low);
    Ok((joined(times[0]), joined(times[1])))
}

fn exited(process: &Owned) -> io::Result<bool> {
    Ok(times(process)?.1 != 0)
}

fn open(pid: u32) -> io::Result<Opened> {
    // SAFETY: plain integer arguments; a null result is checked.
    let handle = unsafe { OpenProcess(JOIN_ACCESS, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = Owned(handle);
    let created = times(&handle)?.0;
    Ok(Opened { handle, created })
}

/// The ids of the processes in `job`, nested jobs included.
fn members(job: Handle) -> io::Result<Vec<u32>> {
    let mut room = 64;
    loop {
        let mut list = vec![0usize; LIST_HEADER + room];
        let len = u32::try_from(size_of_val(list.as_slice())).map_err(io::Error::other)?;
        // SAFETY: `list` is writable, aligned for the structure and `len` bytes long; the job
        // handle is live; the returned length may be null.
        let ok = unsafe {
            QueryInformationJobObject(
                job,
                PROCESS_ID_LIST,
                list.as_mut_ptr().cast(),
                len,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_MORE_DATA) {
                return Err(error);
            }
            room *= 2;
            continue;
        }
        // An unused place is 0, and 0 is no process of a job.
        return Ok(list[LIST_HEADER..]
            .iter()
            .filter(|id| **id != 0)
            .filter_map(|id| u32::try_from(*id).ok())
            .collect());
    }
}

/// Every process of the system with its parent's id, which may be of a process that is gone.
fn parents() -> io::Result<BTreeMap<u32, u32>> {
    // SAFETY: plain integer arguments; an invalid result is checked.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = Owned(snapshot);
    let mut entry = ProcessEntry {
        size: size_of::<ProcessEntry>() as u32,
        usage: 0,
        process_id: 0,
        default_heap_id: 0,
        module_id: 0,
        threads: 0,
        parent_process_id: 0,
        base_priority: 0,
        flags: 0,
        exe_file: [0; 260],
    };
    let mut all = BTreeMap::new();
    // SAFETY: `entry` is a writable `PROCESSENTRY32W` with `dwSize` set; the snapshot is live.
    let mut more = unsafe { Process32FirstW(snapshot.0, &raw mut entry) } != 0;
    while more {
        all.insert(entry.process_id, entry.parent_process_id);
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &raw mut entry) } != 0;
    }
    // The walk ends with "no more files"; anything else is a list that is not complete.
    let end = io::Error::last_os_error();
    if end.raw_os_error() != Some(ERROR_NO_MORE_FILES) {
        return Err(end);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::kill::{Reserved, alive, contain_self, gone};

    fn p(pid: u32, parent: u32, created: u64) -> Seen {
        Seen {
            pid,
            parent,
            created: Some(created),
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_process_entry_has_windows_size() {
        assert_eq!(size_of::<ProcessEntry>(), 568);
    }

    #[test]
    fn descendants_follow_the_parent_chain_in_any_order() {
        let seen = [p(4, 3, 30), p(3, 2, 20), p(2, 1, 10), p(9, 8, 5)];
        let found = descendants(BTreeMap::from([(1, 1)]), &seen);
        assert_eq!(found, [2, 3, 4]);
    }

    #[test]
    fn a_parent_younger_than_its_child_is_a_reused_id() {
        let seen = [p(2, 1, 5), p(3, 2, 50), p(4, 1, 10)];
        assert_eq!(descendants(BTreeMap::from([(1, 10)]), &seen), [4]);
    }

    #[test]
    fn a_child_whose_time_is_unknown_is_not_skipped() {
        let seen = [Seen {
            created: None,
            ..p(2, 1, 0)
        }];
        assert_eq!(descendants(BTreeMap::from([(1, 10)]), &seen), [2]);
    }

    /// A shell that started a shell that started a shell, which waits on stdin (kept open), and
    /// the id of the last. A console host is never the last: it starts no process.
    fn with_grandchild() -> (Child, u32) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|e| panic!("{e}"));
        let cmd = format!("{root}\\System32\\cmd.exe");
        let mut child = Command::new(&cmd)
            .args(["/d", "/c", &cmd, "/d", "/c", &cmd, "/d", "/k"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        let until = Instant::now() + Duration::from_secs(20);
        let born = open(child.id()).unwrap_or_else(|e| panic!("{e}")).created;
        // Ids are reused: an old process can still name the child's id as its parent's.
        let younger = |pid: u32| open(pid).is_ok_and(|p| p.created >= born);
        while Instant::now() < until {
            let all = parents().unwrap_or_else(|e| panic!("{e}"));
            let last = all.iter().find(|(pid, parent)| {
                all.get(*parent) == Some(&child.id()) && younger(**parent) && younger(**pid)
            });
            if let Some((pid, _)) = last {
                return (child, *pid);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("no grandchild");
    }

    fn inside(tree: &Adopted, pid: u32) -> bool {
        let process = open(pid).unwrap_or_else(|e| panic!("{e}"));
        in_job(tree.job_handle().cast(), &process.handle).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_grandchild_from_before_the_assignment_dies_with_its_run_only_d125() {
        contain_self().unwrap_or_else(|e| panic!("{e}"));
        let (mut one, early) = with_grandchild();
        let (mut other, others) = with_grandchild();
        let adopt = |pid| {
            Reserved::new()
                .and_then(|r| r.adopt(pid))
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let (tree, second) = (adopt(one.id()), adopt(other.id()));
        assert!(!inside(&tree, early), "the test needs a grandchild outside");
        join(&tree, one.id()).unwrap_or_else(|e| panic!("{e}"));
        join(&second, other.id()).unwrap_or_else(|e| panic!("{e}"));
        assert!(inside(&tree, early) && !inside(&tree, others));
        tree.kill().unwrap_or_else(|e| panic!("{e}"));
        assert!(gone(early), "grandchild {early} survived the cancel");
        assert!(alive(others), "the other run's grandchild died");
        assert!(matches!(other.try_wait(), Ok(None)));
        second.kill().unwrap_or_else(|e| panic!("{e}"));
        assert!(gone(others));
        let _ = one.wait();
        let _ = other.wait();
    }
}
