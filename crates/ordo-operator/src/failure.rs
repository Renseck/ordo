//! A flow that fails in a client that lives on (D128; spec 11.6). The run it made is repaired
//! alone, without a sweep over the others: its tree is confirmed dead, its sensitive files are
//! deleted, `interrupted` and `ended` are journaled, the record is written. When the tree is
//! not confirmed dead, or a write fails, nothing more is deleted or claimed; the client keeps
//! showing the run and the next start repairs it.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use ordo_store::ProjectStore;

use crate::exit::{CmdResult, Exit, Fail};
use crate::human::{Human, Phase};
use crate::locks::tree_left_behind;
use crate::out::note;
use crate::runs::{self, INTERNAL_ERROR};
use crate::session::Session;

/// What a client does about a flow that fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnFailure {
    /// It ends with it (line mode): the next start recovers the run.
    End,
    /// It lives on (the console): the run is repaired now.
    Repair,
}

/// A run a failed flow left without an end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unrepaired {
    /// The run.
    pub run: String,
    /// Why it could not be repaired.
    pub why: String,
}

impl Session {
    /// The runs whose repair failed in this session, oldest first: the next start repairs them.
    pub fn unrepaired(&self) -> Vec<Unrepaired> {
        let list = self.unrepaired.lock();
        list.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Runs one flow: a take, a start or a recovery offer. `f` gets the store to use, which
    /// notes the runs the flow makes.
    pub(crate) fn flow<H: Human>(
        &self,
        human: &mut H,
        f: impl FnOnce(&ProjectStore, &mut H) -> CmdResult,
    ) -> CmdResult {
        self.flow_in(&self.store.noting(), human, f)
    }

    /// The same with the store to use: one that notes its runs, which the caller watches.
    pub(crate) fn flow_in<H: Human>(
        &self,
        store: &ProjectStore,
        human: &mut H,
        f: impl FnOnce(&ProjectStore, &mut H) -> CmdResult,
    ) -> CmdResult {
        self.flows.store(true, Ordering::SeqCst);
        if self.on_failure == OnFailure::End {
            return f(&self.store, human);
        }
        let mut result = match caught(|| f(store, human)) {
            Ok(exit) => return Ok(exit),
            Err(fail) => fail,
        };
        for run in store.noted() {
            result = self.mended(&run, result, human);
        }
        Err(result)
    }

    /// Runs one run of a refresh. In a client that lives on, a failure of it ends that run alone, and
    /// the refresh goes on (D157); else the client ends with it.
    pub(crate) fn contained<H: Human>(
        &self,
        human: &mut H,
        run: &str,
        f: impl FnOnce(&mut H) -> CmdResult,
    ) -> CmdResult {
        if self.on_failure == OnFailure::End {
            return f(human);
        }
        let fail = match caught(|| f(human)) {
            Ok(exit) => return Ok(exit),
            Err(fail) => fail,
        };
        let fail = self.mended(run, fail, human);
        note!(human, "ordo: {}", fail.message);
        Ok(fail.exit)
    }

    /// Repairs `run` after `fail`, unless it has its end. The failure to go on with.
    fn mended<H: Human>(&self, run: &str, fail: Fail, human: &mut H) -> Fail {
        let events = self.store.events(run);
        if events.is_ok_and(|e| runs::ended(&e).is_some()) {
            return fail;
        }
        // Told before `ended` is written: the run may be offered for recovery from then on.
        human.phase(Phase::Repair);
        let what = match repair(&self.store, &self.project().config.id, run) {
            Ok(lines) => {
                for line in lines {
                    note!(human, "ordo: {line}");
                }
                format!("interrupted ({INTERNAL_ERROR})")
            }
            Err(why) => {
                let what = format!("not repaired ({why}); the next start tries again");
                let list = self.unrepaired.lock();
                list.unwrap_or_else(PoisonError::into_inner)
                    .push(Unrepaired {
                        run: run.to_owned(),
                        why,
                    });
                what
            }
        };
        let why = format!("{run}: {what}: {}", fail.message);
        Fail::new(Exit::Interrupted, why)
    }
}

/// Runs `f`; a panic is a failure like another.
fn caught(f: impl FnOnce() -> CmdResult) -> CmdResult {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let why = format!("panic: {}", message(&*panic));
        Err(Fail::new(Exit::Internal, why))
    })
}

pub(crate) fn message(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no message")
}

/// Repairs `run`, which has no end. The lines say what was done.
fn repair(store: &ProjectStore, project: &str, run: &str) -> Result<Vec<String>, String> {
    let events = store.events(run).map_err(|e| format!("journal: {e}"))?;
    if tree_left_behind() {
        return Err("a process of it may still run".into());
    }
    let (mut lines, recorded) =
        runs::interrupt(store, project, run, &events, INTERNAL_ERROR).map_err(|e| e.to_string())?;
    // The run stands for its queue entry from here on.
    let created = events.first().filter(|e| e.ev == "created");
    if let Some(sub) = created.and_then(|e| e.str_field("submission")) {
        let _ = store.finish_take(sub);
    }
    lines.push(format!("{run}: marked interrupted"));
    if let Err(e) = recorded {
        lines.push(format!("{run}: its record could not be written: {e}"));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use ordo_store::locks::acquire_all;
    use serde_json::json;

    use super::*;
    use crate::desk::Point;
    use crate::driver::internal;
    use crate::locks::tests::LEFT;
    use crate::requests::Attended;
    use crate::rrun::Offer;
    use crate::supervisor::{Cause, Chore, Refused, Supervisor};
    use crate::testing::{Agrees, Fixture, lock_is_free};

    const PIPELINE: &str = r#"schema = 1
id = "fails"
kind = "pipeline"
title = "fails"
locks = ["host:run"]
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  locks = ["host:step"]
  script = '''
echo secret > "$ORDO_ARTIFACT_KEY"
exec 3>&1
( while :; do :; done ) &
if [ -r /proc/$!/winpid ]; then read w < /proc/$!/winpid; else w=$!; fi
echo "gc=$w running"
wait
'''
  no_gates = "demo"
  produces = [{ name = "key", path = "key.txt", sensitive = true }]
[[finally]]
id = "tidy"
type = "run"
when = "always"
executor = "sh"
script = "echo tidied"
no_gates = "cleanup"
"#;

    /// A run with a journal and no end.
    fn create(store: &ProjectStore, run: &str) -> Result<(), Fail> {
        store.create_run(run).map_err(internal("run"))?;
        let created = runs::event("created", Instant::now(), json!({ "kind": "pipeline" }));
        store
            .append_event(run, &created)
            .map_err(internal("journal"))
    }

    /// The pid between `gc=` and ` running`.
    fn grandchild(seen: &str) -> Option<u32> {
        let (_, rest) = seen.split_once("gc=")?;
        rest.split_once(" running")?.0.parse().ok()
    }

    /// Whether some run has `name` in its folder under `root`.
    fn of_a_run(root: &std::path::Path, name: &str) -> bool {
        let runs = std::fs::read_dir(root).into_iter().flatten();
        runs.flatten().any(|run| run.path().join(name).exists())
    }

    /// Starts `fails` with a client that panics once the step runs, after `before`. What must be
    /// gone afterwards was there: the grandchild 500 ms after it was seen, the artifact, the
    /// script and the locks.
    fn fail(f: &Fixture, s: &Session, before: impl FnMut() + Send + 'static) -> (Fail, String) {
        let mut before = before;
        let mut seen = String::new();
        let (tell, told) = std::sync::mpsc::channel();
        let (art, handoff) = (f.root.join("art"), f.root.join("handoff"));
        let store = f.store();
        let busy = move |lock: &str| acquire_all(store.dir(), &[lock.to_owned()]).is_err();
        let client = Agrees {
            live: Box::new(move |text| {
                seen.push_str(text);
                let Some(pid) = grandchild(&seen) else {
                    return;
                };
                std::thread::sleep(std::time::Duration::from_millis(500));
                let files = of_a_run(&art, "key.txt") && of_a_run(&handoff, "step-1.sh");
                let held = [busy("host:run"), busy("host:step")];
                let _ = tell.send((pid, ordo_exec::alive(pid), files, held));
                before();
                panic!("on purpose");
            }),
            ..Agrees::default()
        };
        let mut human = Attended::new(client, s.store.clone());
        let end = s.flow(&mut human, |store, human| {
            crate::approve::start_run(s, store, "fails", &[], human)
        });
        let (pid, alive, files, held) = told.try_recv().unwrap_or_else(|e| panic!("{e}"));
        assert!(alive && files, "grandchild {pid}: {alive}, files: {files}");
        assert_eq!(held, [true, true], "locks");
        assert!(!ordo_exec::alive(pid), "grandchild {pid} survived");
        let run = s.store.runs().unwrap_or_default().pop();
        let run = run.unwrap_or_else(|| panic!("no run"));
        match end {
            Ok(exit) => panic!("{exit:?}"),
            Err(f) => (f, run),
        }
    }

    #[test]
    fn a_run_whose_thread_panics_is_repaired_alone_and_offered_again_d128() {
        let Some(f) = Fixture::new("panics") else {
            return;
        };
        f.put("pipelines/fails.toml", PIPELINE);
        let s = f.session();
        let other = "r-20200101T000000Z-0000";
        create(&s.store, other).unwrap_or_else(|f| panic!("{}", f.message));
        let (end, run) = fail(&f, &s, || {});
        assert_eq!(end.exit, Exit::Interrupted, "{}", end.message);
        assert!(end.message.contains("panic: on purpose"), "{}", end.message);
        let events = f.events(&run);
        let at = |ev: &str| events.iter().position(|e| e == ev).unwrap_or(usize::MAX);
        assert!(at("artifact-deleted") < at("interrupted"), "{events:?}");
        assert_eq!(events.last().map(String::as_str), Some("ended"));
        assert!(!f.root.join("art").join(&run).join("key.txt").exists());
        assert!(!f.root.join("handoff").join(&run).exists());
        let record = s.store.read_record(&run).ok().flatten();
        let reason = record.and_then(|r| r.reason);
        assert_eq!(reason.as_deref(), Some(INTERNAL_ERROR));
        assert!(f.free("host:run") && f.free("host:step"));
        assert!(s.unrepaired().is_empty());
        assert_eq!(f.events(other), ["created"], "another run was touched");
        assert!(s.recover().is_err(), "no sweep once a run was started");

        // Offered in the same session, and run there.
        let candidates = s.candidates();
        let found: Vec<_> = candidates.found.iter().map(|c| c.run.as_str()).collect();
        assert_eq!(found, [run.as_str()]);
        let Offer::Ready(offer) = s.prepare_offer(&candidates.found[0]) else {
            panic!("no offer");
        };
        let mut human = Attended::new(Agrees::default(), s.store.clone());
        let end = s.answer_offer(&offer, &mut human);
        assert_eq!(end.map_err(|f| f.message), Ok(Exit::Ok));
        assert!(s.candidates().found.is_empty());
    }

    /// What an append that was cut short leaves at the end of the only run's journal.
    fn tear(store: &ProjectStore) {
        let run = store.runs().unwrap_or_default().pop().unwrap_or_default();
        let path = store.run_dir(&run).join("events.jsonl");
        let mut text = std::fs::read(&path).unwrap_or_else(|e| panic!("{e}"));
        text.extend_from_slice(b"{\"t\":\"20");
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    }

    fn ended_and_offered(f: &Fixture, s: &Session, run: &str) {
        let events = f.events(run);
        let end = &events[events.len() - 2..];
        assert_eq!(end, ["interrupted", "ended"], "{events:?}");
        let candidates = s.candidates();
        assert_eq!(candidates.errors, Vec::<String>::new());
        let found: Vec<_> = candidates.found.iter().map(|c| c.run.as_str()).collect();
        assert_eq!(found, [run]);
        let offer = s.prepare_offer(&candidates.found[0]);
        assert!(matches!(offer, Offer::Ready(_)));
    }

    #[test]
    fn a_torn_journal_line_stops_neither_the_repair_nor_crash_recovery_d138() {
        let Some(f) = Fixture::new("torn") else {
            return;
        };
        f.put("pipelines/fails.toml", PIPELINE);
        let s = f.session();
        let store = f.store();
        let (end, run) = fail(&f, &s, move || tear(&store));
        assert_eq!(end.exit, Exit::Interrupted);
        assert!(s.unrepaired().is_empty(), "{}", end.message);
        ended_and_offered(&f, &s, &run);
        drop(s);

        // The same without a repair, as a client that died leaves it.
        let _ = std::fs::remove_dir_all(f.store().dir());
        let s = f.session();
        let (_, run) = fail(&f, &s, || LEFT.set(true));
        LEFT.set(false);
        drop(s);
        tear(&f.store());
        let s = f.session();
        let lines = s.recover().unwrap_or_else(|f| panic!("{}", f.message));
        let marked = format!("{run}: marked interrupted");
        assert!(lines.contains(&marked), "{lines:?}");
        ended_and_offered(&f, &s, &run);
    }

    #[test]
    fn why_a_tty_step_did_not_start_reaches_record_and_screen_redacted_d139() {
        let Some(f) = Fixture::new("unspawned") else {
            return;
        };
        let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh);
        let sh = f.slashes(&sh.unwrap_or_default());
        f.edit(&format!("'{sh}'"), "'/absent/tok-abc/sh'");
        f.edit("[\"{script}\"]", "[\"--key=tok-def\", \"{script}\"]");
        let redact = "[[policy.redact]]\nname = \"token\"\npattern = \"tok-abc\"\n";
        f.edit("[policy.approval]", &format!("{redact}[policy.approval]"));
        let s = f.session();
        let block = json!({ "schema": 1, "kind": "block", "title": "t", "executor": "sh",
            "script": "true", "no_gates": "demo", "tty": true });
        let queued = s.store.enqueue("s-1", block.to_string().as_bytes());
        queued.unwrap_or_else(|e| panic!("{e}"));
        let mut human = Attended::new(Agrees::default(), s.store.clone());
        let end = s.flow(&mut human, |store, human| {
            crate::approve::take(&s, store, "s-1", human)
        });
        assert_eq!(end.map_err(|f| f.message), Ok(Exit::Failed));
        let run = s.store.runs().unwrap_or_default().pop().unwrap_or_default();
        let record = s.store.read_record(&run).ok().flatten();
        let record = record.unwrap_or_else(|| panic!("no record"));
        let warning = &record.steps[0].warnings[0];
        assert_eq!(warning.code, "spawn");
        let why = &warning.detail;
        assert!(why.starts_with("/absent/[REDACTED:token]/sh: "), "{why}");
        // The argument is in no rule: it is left out, not redacted.
        assert!(!why.contains("tok-def"), "{why}");
        let shown = human.client().shown;
        assert!(shown.contains(&format!("ordo: {why}\n")), "{shown}");
    }

    #[test]
    fn with_a_tree_left_behind_nothing_is_deleted_claimed_or_released_d128() {
        let Some(f) = Fixture::new("left") else {
            return;
        };
        f.put("pipelines/fails.toml", PIPELINE);
        let s = f.session();
        let (end, run) = fail(&f, &s, || LEFT.set(true));
        LEFT.set(false);
        assert!(end.message.contains("not repaired"), "{}", end.message);
        let events = f.events(&run);
        assert_eq!(events.last().map(String::as_str), Some("step-started"));
        assert!(f.root.join("art").join(&run).join("key.txt").exists());
        assert!(!f.free("host:run") && !f.free("host:step"));
        assert_eq!(s.table.holder("host:run"), Some(run.clone()));
        let left = s.unrepaired();
        assert!(matches!(left.as_slice(), [u] if u.run == run), "{left:?}");
        assert!(s.candidates().found.is_empty());
    }

    /// A project, another one, and a declared clone of the first.
    fn with_places_to_go(tag: &str) -> Option<Fixture> {
        let f = Fixture::new(tag)?;
        f.put("pipelines/fails.toml", PIPELINE);
        let clone = std::path::absolute(f.root.join("repo-example"));
        let clone = clone.unwrap_or_else(|e| panic!("{e}"));
        let clones = format!("[[clones]]\npath = '{}'\n[resources]\n", clone.display());
        f.edit("[resources]\n", &clones);
        f.other("example", &[]);
        f.other("second", &[]);
        Some(f)
    }

    fn causes(switched: Result<Supervisor, Refused>) -> Vec<Cause> {
        match switched {
            Ok(_) => panic!("it switched"),
            Err(Refused::NotOpened(f)) => panic!("{}", f.message),
            Err(Refused::Busy(causes)) => causes,
        }
    }

    #[test]
    fn a_tree_left_behind_refuses_a_switch_and_not_a_close_d128() {
        let Some(f) = with_places_to_go("left-switch") else {
            return;
        };
        let session = Arc::new(f.session());
        let (_, run) = fail(&f, &session, || LEFT.set(true));
        LEFT.set(false);
        let s = Supervisor::new(session);
        let before = f.events(&run);
        for to in ["repo-second", "repo-example"] {
            let refused = causes(s.switch(&f.root.join(to)));
            assert_eq!(refused, [Cause::Unrepaired(run.clone())], "{to}");
            let why = refused[0].to_string();
            assert!(
                why.contains(&run) && why.contains("closing the console ends"),
                "{why}"
            );
            assert!(f.root.join("art").join(&run).join("key.txt").exists());
            assert_eq!(f.events(&run), before);
            assert!(
                !lock_is_free(f.store().dir()),
                "{to}: the old lock is given up"
            );
            assert!(lock_is_free(f.store_of("second").dir()));
        }
        assert!(s.busy(Chore::Check).is_ok(), "nothing was closed");
        assert_eq!(s.close(), Ok(()));
    }

    #[test]
    fn a_run_that_fails_while_the_switch_begins_refuses_it_and_the_console_goes_on_d128() {
        let Some(f) = with_places_to_go("late-switch") else {
            return;
        };
        let session = Arc::new(f.session());
        let s = Supervisor::new(Arc::clone(&session));
        s.when_reached(move |point| {
            assert_eq!(point, Point::Repaired);
            let mut list = session.unrepaired.lock().unwrap_or_else(|e| panic!("{e}"));
            list.push(Unrepaired {
                run: "r-late".into(),
                why: "a process of it may still run".into(),
            });
        });
        let refused = causes(s.switch(&f.root.join("repo-second")));
        assert_eq!(refused, [Cause::Unrepaired("r-late".into())]);
        assert!(!lock_is_free(f.store().dir()) && lock_is_free(f.store_of("second").dir()));
        assert!(s.busy(Chore::Check).is_ok(), "it was not opened again");
    }

    #[test]
    fn a_run_whose_end_cannot_be_written_stays_unrepaired_d128() {
        let Some(f) = Fixture::new("readonly") else {
            return;
        };
        f.put("pipelines/fails.toml", PIPELINE);
        let s = f.session();
        let runs = s.store.dir().join("runs");
        let journal = move || {
            let run = std::fs::read_dir(&runs).ok()?.next()?.ok()?;
            Some(run.path().join("events.jsonl"))
        };
        let read_only = |path: Option<std::path::PathBuf>, on: bool| {
            let path = path.unwrap_or_else(|| panic!("no journal"));
            let meta = std::fs::metadata(&path).unwrap_or_else(|e| panic!("{e}"));
            let mut p = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(on);
            std::fs::set_permissions(&path, p).unwrap_or_else(|e| panic!("{e}"));
        };
        let find = journal.clone();
        let (end, run) = fail(&f, &s, move || read_only(find(), true));
        read_only(journal(), false);
        assert!(end.message.contains("not repaired"), "{}", end.message);
        assert_eq!(s.unrepaired().len(), 1);
        assert!(!f.events(&run).contains(&"ended".to_owned()));
        assert!(s.store.read_record(&run).ok().flatten().is_none());
        assert!(f.free("host:run"), "its tree is dead");
    }

    #[test]
    fn an_error_that_leaves_a_run_open_is_repaired_and_a_refusal_is_not_touched_d128() {
        let Some(f) = Fixture::new("errors") else {
            return;
        };
        let s = f.session();
        let mut human = Agrees::default();
        let end = s.flow(&mut human, |store, _| {
            create(store, "r-1")?;
            Err(Fail::new(Exit::Internal, "the disk is full"))
        });
        let end = end.err().unwrap_or_else(|| panic!("no error"));
        assert_eq!(end.exit, Exit::Interrupted);
        assert_eq!(
            end.message,
            "r-1: interrupted (internal-error): the disk is full"
        );
        let end = s.flow(&mut human, |_, _| Err(Fail::new(Exit::NotFound, "gone")));
        let end = end.err().map(|f| (f.exit, f.message));
        assert_eq!(end, Some((Exit::NotFound, "gone".to_owned())));
    }
}
