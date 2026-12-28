//! The log of the hooks (spec 15.2; the kit's contract/hook-io.md): one JSON line per run with
//! the kit's fields in their order. It never makes a hook fail, and has no text of the session.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Above this size the log becomes `.log.1`, and a new one begins.
const FULL: u64 = 1024 * 1024;
/// The longest wait for another hook that writes; then this one writes all the same.
const WAIT: Duration = Duration::from_millis(500);
const PAUSE: Duration = Duration::from_millis(5);

/// What a hook decided; ordo's never deny.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    None,
    Context,
    Error,
}

impl Decision {
    fn as_str(self) -> &'static str {
        match self {
            Decision::None => "none",
            Decision::Context => "context",
            Decision::Error => "error",
        }
    }
}

/// One line.
pub(crate) struct Line<'a> {
    pub(crate) hook: &'a str,
    pub(crate) payload: &'a Value,
    pub(crate) rule: Option<&'a str>,
    pub(crate) decision: Decision,
    pub(crate) started: Instant,
}

impl Line<'_> {
    fn text(&self, version: &str, now: &str) -> String {
        let of = |key: &str| self.payload[key].as_str().filter(|s| !s.is_empty());
        let or_empty = |key: &str| Value::from(of(key).unwrap_or_default());
        let ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let fields: [(&str, Value); 11] = [
            ("ts", now.into()),
            ("v", version.into()),
            ("hook", self.hook.into()),
            ("event", or_empty("hook_event_name")),
            ("tool", of("tool_name").into()),
            ("sid", or_empty("session_id")),
            ("rule", self.rule.into()),
            ("decision", self.decision.as_str().into()),
            ("arg", Value::Null),
            ("tu", of("tool_use_id").into()),
            ("ms", ms.into()),
        ];
        // By hand, because a JSON object of serde_json sorts its keys.
        let fields = fields.map(|(name, value)| format!("\"{name}\":{value}"));
        format!("{{{}}}\n", fields.join(","))
    }
}

/// `ORDO_HOOK_LOG`, else `~/.ordo/claude-hooks.log`; `None` without a home directory.
fn path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(log) = var("ORDO_HOOK_LOG") {
        return Some(PathBuf::from(log));
    }
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    Some(
        PathBuf::from(var(home)?)
            .join(".ordo")
            .join("claude-hooks.log"),
    )
}

/// Writes the line. What goes wrong is dropped: the log is for a look afterwards.
pub(crate) fn write(line: &Line<'_>) {
    let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S.%3fZ");
    let text = line.text(&super::version(), &now.to_string());
    if let Some(path) = path() {
        let _ = append(&path, &text);
    }
}

fn beside(path: &Path, more: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(more);
    PathBuf::from(name)
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = lock(&beside(path, ".lock"));
    if std::fs::metadata(path).is_ok_and(|m| m.len() > FULL)
        && std::fs::copy(path, beside(path, ".1")).is_ok()
    {
        File::create(path)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let done = file.write_all(text.as_bytes());
    if let Some(lock) = lock {
        let _ = lock.unlock();
    }
    done
}

/// The lock of the operating system on a file beside the log: a hook that dies frees it.
fn lock(path: &Path) -> Option<File> {
    // For writing: Windows locks no file that is open for appending only.
    let mut options = OpenOptions::new();
    let file = options.create(true).truncate(false).write(true).open(path);
    let file = file.ok()?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if began.elapsed() < WAIT => std::thread::sleep(PAUSE),
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ordo-hook-log-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_line_has_the_fields_of_the_kit_in_their_order() {
        let payload = serde_json::json!({"session_id": "s\"1", "hook_event_name": "PostToolUse",
            "tool_name": "Skill", "tool_use_id": "t1", "cwd": "C:\\not here"});
        let line = |payload| Line {
            hook: "skill-nudge",
            payload,
            rule: Some("a:b"),
            decision: Decision::Context,
            started: Instant::now(),
        };
        let text = line(&payload).text("1.2.3", "T");
        let want = r#"{"ts":"T","v":"1.2.3","hook":"skill-nudge","event":"PostToolUse","tool":"Skill","sid":"s\"1","rule":"a:b","decision":"context","arg":null,"tu":"t1","ms":"#;
        assert!(text.starts_with(want) && text.ends_with("}\n"), "{text}");
        assert!(!text.contains("not here"));
        let empty = line(&Value::Null).text("1", "T");
        assert!(
            empty.contains(r#""event":"","tool":null,"sid":"","#),
            "{empty}"
        );
    }

    #[test]
    fn a_full_log_moves_aside_before_the_line() {
        let dir = folder("full");
        let path = dir.join("hooks.log");
        assert!(append(&path, "a\n").is_ok());
        assert!(append(&path, "b\n").is_ok());
        assert_eq!(
            std::fs::read_to_string(&path).ok().as_deref(),
            Some("a\nb\n")
        );
        std::fs::write(&path, vec![b'x'; 1024 * 1024 + 1]).unwrap_or_else(|e| panic!("{e}"));
        assert!(append(&path, "c\n").is_ok());
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some("c\n"));
        let old = std::fs::metadata(dir.join("hooks.log.1")).map(|m| m.len());
        assert_eq!(old.ok(), Some(1024 * 1024 + 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_that_stays_taken_delays_a_line_and_does_not_lose_it() {
        let dir = folder("lock");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let path = dir.join("hooks.log");
        let held = lock(&beside(&path, ".lock"));
        assert!(held.is_some());
        let began = Instant::now();
        assert!(append(&path, "a\n").is_ok());
        assert!(began.elapsed() >= WAIT);
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some("a\n"));
        drop(held);
        let began = Instant::now();
        assert!(append(&path, "b\n").is_ok());
        assert!(began.elapsed() < WAIT, "a free lock costs no wait");
        assert!(lock(&beside(&path, ".lock")).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
