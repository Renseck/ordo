//! The console's view defaults (spec 17.6, D108): read at its start, shown with where each came
//! from, and written only by [`crate::supervisor::Supervisor::save_view`].

use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use ordo_model::record::RunState;
pub use ordo_model::view::{Colour, LogStream, QueueSound};
use ordo_model::view::{Glyphs, LogMode, RunsState, TimeZoneOf, ViewConfig};

use crate::ctx;
use crate::exit::{Exit, Fail};

/// A key of `console.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Its name in the file.
    pub name: &'static str,
    /// What it does.
    pub about: &'static str,
    /// Its default, as the file writes it.
    pub default: &'static str,
    /// What it can be, as the file writes it; empty for a number above 0.
    pub values: &'static [&'static str],
}

const BOTH: &[&str] = &["true", "false"];

/// Every key, in the order of the spec.
pub const KEYS: [Key; 11] = [
    Key {
        name: "log_stream",
        about: "the stream a step's output opens with",
        default: "\"merged\"",
        values: &["\"merged\"", "\"out\"", "\"err\""],
    },
    Key {
        name: "log_mode",
        about: "normalised text, or the stored bytes escaped",
        default: "\"text\"",
        values: &["\"text\"", "\"raw\""],
    },
    Key {
        name: "log_follow",
        about: "whether an output stays at its end while it grows",
        default: "true",
        values: BOTH,
    },
    Key {
        name: "log_tail",
        about: "how many lines of an output are shown",
        default: "200",
        values: &[],
    },
    Key {
        name: "runs_state",
        about: "the runs that 3 Runs lists",
        default: "\"all\"",
        values: &[
            "\"all\"",
            "\"queued\"",
            "\"awaiting_start\"",
            "\"waiting\"",
            "\"blocked\"",
            "\"running\"",
            "\"waiting_human\"",
            "\"succeeded\"",
            "\"failed\"",
            "\"cancelled\"",
            "\"interrupted\"",
            "\"rejected\"",
            "\"withdrawn\"",
        ],
    },
    Key {
        name: "runs_limit",
        about: "how many runs it lists",
        default: "50",
        values: &[],
    },
    Key {
        name: "time",
        about: "the zone of the times; records stay UTC",
        default: "\"local\"",
        values: &["\"local\"", "\"utc\""],
    },
    Key {
        name: "colour",
        about: "whether colours are used; never with NO_COLOR",
        default: "\"auto\"",
        values: &["\"auto\"", "\"always\"", "\"never\""],
    },
    Key {
        name: "glyphs",
        about: "Unicode or ASCII signs",
        default: "\"unicode\"",
        values: &["\"unicode\"", "\"ascii\""],
    },
    Key {
        name: "agent_view",
        about: "whether a record opens as the agent sees it",
        default: "false",
        values: BOTH,
    },
    Key {
        name: "queue_sound",
        about: "a sound for every new entry, for the first in an empty queue, or never",
        default: "\"every\"",
        values: &["\"every\"", "\"first\"", "\"off\""],
    },
];

/// The view defaults as they are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// The stream a step's output opens with.
    pub log_stream: LogStream,
    /// Whether it opens raw.
    pub log_raw: bool,
    /// Whether it stays at its end.
    pub log_follow: bool,
    /// How many of its lines are shown.
    pub log_tail: usize,
    /// The state of the runs that are listed; `None`: all.
    pub runs_state: Option<RunState>,
    /// How many are listed.
    pub runs_limit: usize,
    /// Whether times are shown in UTC.
    pub utc: bool,
    /// Whether colours are used.
    pub colour: Colour,
    /// Whether the glyphs are ASCII.
    pub ascii: bool,
    /// Whether a record opens as the agent sees it.
    pub agent_view: bool,
    /// When a new entry of the queue plays a sound.
    pub queue_sound: QueueSound,
}

impl From<&ViewConfig> for View {
    fn from(c: &ViewConfig) -> View {
        let count = |n: Option<std::num::NonZeroU32>, default| {
            n.and_then(|n| usize::try_from(n.get()).ok())
                .unwrap_or(default)
        };
        View {
            log_stream: c.log_stream.unwrap_or(LogStream::Merged),
            log_raw: c.log_mode == Some(LogMode::Raw),
            log_follow: c.log_follow.unwrap_or(true),
            log_tail: count(c.log_tail, 200),
            runs_state: match c.runs_state {
                Some(RunsState::Only(state)) => Some(state),
                _ => None,
            },
            runs_limit: count(c.runs_limit, 50),
            utc: c.time == Some(TimeZoneOf::Utc),
            colour: c.colour.unwrap_or(Colour::Auto),
            ascii: c.glyphs == Some(Glyphs::Ascii),
            agent_view: c.agent_view.unwrap_or(false),
            queue_sound: c.queue_sound.unwrap_or(QueueSound::Every),
        }
    }
}

/// `console.toml` as it was read, and what the human changed since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewFile {
    /// Where it is, or would be; `None` when the environment names no place.
    pub path: Option<PathBuf>,
    /// Its text; `None` while there is none.
    text: Option<String>,
    /// The values of this session, by key, as the file would write them.
    changed: Vec<(&'static str, String)>,
}

/// Where a value comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It is not set.
    Default,
    /// `console.toml`.
    File,
    /// Changed in this session, and not saved.
    Session,
}

impl Origin {
    /// Its name in 9 Settings.
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Default => "default",
            Origin::File => "console.toml",
            Origin::Session => "session",
        }
    }
}

impl ViewFile {
    /// Reads the one of this user (spec 17.6): one that cannot be read is exit 13, one that is
    /// not valid exit 10.
    pub fn load() -> Result<ViewFile, Fail> {
        let config = ordo_store::statedir::user_config_path(&|k| ctx::var(k));
        ViewFile::at(config.map(|p| p.with_file_name("console.toml")))
    }

    /// Reads the one at `path`.
    pub fn at(path: Option<PathBuf>) -> Result<ViewFile, Fail> {
        // A link stays one: what it names is read and written.
        let link = |p: &PathBuf| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
        let path = path.map(|p| match link(&p) {
            true => std::fs::canonicalize(&p).unwrap_or(p),
            false => p,
        });
        let text = match &path {
            Some(path) => read(path)?,
            None => None,
        };
        let file = ViewFile {
            path,
            text,
            changed: Vec::new(),
        };
        file.config(file.text())?;
        Ok(file)
    }

    fn text(&self) -> &str {
        self.text.as_deref().unwrap_or("schema = 1\n")
    }

    fn config(&self, text: &str) -> Result<ViewConfig, Fail> {
        let path = self.path.as_ref().map(|p| p.display().to_string());
        let path = path.unwrap_or_else(|| "console.toml".to_owned());
        ordo_config::view_config_from_toml(text)
            .map_err(|e| Fail::new(Exit::Invalid, format!("{path}: {e}")))
    }

    /// The values to use now.
    pub fn view(&self) -> View {
        let config = self.config(&self.wanted()).unwrap_or_default();
        View::from(&config)
    }

    /// A key's value as the file writes it, and where it comes from.
    pub fn value(&self, key: &Key) -> (String, Origin) {
        if let Some((_, value)) = self.changed.iter().find(|(name, _)| *name == key.name) {
            return (value.clone(), Origin::Session);
        }
        let line = self.text().lines().find_map(|l| set(l, key.name));
        match line {
            Some(value) => (value.to_owned(), Origin::File),
            None => (key.default.to_owned(), Origin::Default),
        }
    }

    /// Changes a value for this session, or says why it cannot be that.
    pub fn change(&mut self, key: &Key, value: &str) -> Result<(), String> {
        let mut next = self.clone();
        next.changed.retain(|(name, _)| *name != key.name);
        if next.value(key).0 != value {
            next.changed.push((key.name, value.to_owned()));
        }
        next.config(&next.wanted()).map_err(|f| f.message)?;
        *self = next;
        Ok(())
    }

    /// Whether something is not saved.
    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// Back to what the file says.
    pub fn undo(&mut self) {
        self.changed.clear();
    }

    /// The file with the changes: every other line stays as it is, comments too.
    fn wanted(&self) -> String {
        let mut lines: Vec<String> = self.text().lines().map(str::to_owned).collect();
        for (name, value) in &self.changed {
            let new = format!("{name} = {value}");
            match lines.iter_mut().find(|l| set(l, name).is_some()) {
                Some(line) => {
                    let old = set(line, name).unwrap_or_default().to_owned();
                    // What follows the value, a comment, stays.
                    let rest = line.split_once('=').map_or("", |(_, r)| r).trim_start();
                    let rest = rest.strip_prefix(old.as_str()).unwrap_or_default();
                    *line = format!("{new}{rest}");
                }
                None => lines.push(new),
            }
        }
        let end = if self.text().contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        lines.join(end) + end
    }

    /// What saving would change, line by line: `-` goes, `+` comes.
    pub fn diff(&self) -> String {
        let (old, new) = (self.text.as_deref().unwrap_or_default(), self.wanted());
        let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
        let mut out = String::new();
        // A change replaces a line in its place or adds one at the end.
        for i in 0..old.len().max(new.len()) {
            match (old.get(i), new.get(i)) {
                (Some(a), Some(b)) if a == b => out.push_str(&format!("  {a}\n")),
                (a, b) => {
                    let line = |sign, l: Option<&&str>| l.map(|l| format!("{sign} {l}\n"));
                    out.push_str(&line('-', a).unwrap_or_default());
                    out.push_str(&line('+', b).unwrap_or_default());
                }
            }
        }
        out
    }

    /// Writes it, unless the file is no longer the one that was read; what is there then.
    pub(crate) fn save(&self) -> Result<ViewFile, Fail> {
        let Some(path) = &self.path else {
            return Err(Fail::new(Exit::State, "there is no place for console.toml"));
        };
        if read(path)? != self.text {
            return Err(Fail::new(
                Exit::State,
                format!(
                    "nothing was written: {} changed since it was read",
                    path.display()
                ),
            ));
        }
        let text = self.wanted();
        self.config(&text)?;
        let dir = path.parent().unwrap_or(Path::new("."));
        ordo_store::files::write_atomic(dir, path, text.as_bytes())
            .map_err(|e| Fail::new(Exit::State, format!("{}: {e}", path.display())))?;
        ViewFile::at(Some(path.clone()))
    }
}

fn read(path: &Path) -> Result<Option<String>, Fail> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Fail::new(Exit::State, format!("{}: {e}", path.display()))),
    }
}

/// The value that `line` gives `name`, as it is written there. The file has no tables, and none of
/// its values holds a `#`.
fn set<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (key, value) = line.split_once('=')?;
    let value = value.split('#').next().unwrap_or(value).trim();
    (key.trim() == name).then_some(value)
}

/// Shows the times of records and journals, which are UTC.
#[derive(Debug, Clone, Default)]
pub struct Clock(Option<TimeZone>);

impl Clock {
    /// In UTC, or in the system's zone; UTC when that cannot be read (V43).
    pub fn new(utc: bool) -> Clock {
        Clock(match utc {
            true => None,
            false => TimeZone::try_system().ok(),
        })
    }

    #[cfg(test)]
    fn of(zone: &str) -> Clock {
        Clock(TimeZone::get(zone).ok())
    }

    /// `text` when it is a time in UTC, with its offset or `UTC`; else as it is.
    pub fn time(&self, text: &str) -> String {
        let utc = text.strip_suffix('Z').is_some();
        let Some(at) = utc.then(|| text.parse::<Timestamp>().ok()).flatten() else {
            return text.to_owned();
        };
        match &self.0 {
            None => at.strftime("%Y-%m-%d %H:%M:%S UTC").to_string(),
            Some(zone) => {
                let at = at.to_zoned(zone.clone());
                at.strftime("%Y-%m-%d %H:%M:%S %:z").to_string()
            }
        }
    }

    /// The same for every time that is a word of `text`.
    pub fn text(&self, text: &str) -> String {
        let words = text.split(' ').map(|w| self.time(w));
        words.collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: Option<&str>) -> ViewFile {
        ViewFile {
            path: None,
            text: text.map(str::to_owned),
            changed: Vec::new(),
        }
    }

    fn key(name: &str) -> &'static Key {
        let found = KEYS.iter().find(|k| k.name == name);
        found.unwrap_or_else(|| panic!("no key {name}"))
    }

    #[test]
    fn the_defaults_are_those_of_an_empty_file_and_every_value_is_valid() {
        let all = KEYS.map(|k| format!("{} = {}\n", k.name, k.default));
        let all = format!("schema = 1\n{}", all.concat());
        let written = ordo_config::view_config_from_toml(&all);
        let written = written.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(View::from(&written), file(None).view());
        for key in &KEYS {
            assert!(key.values.is_empty() || key.values.contains(&key.default));
            for value in key.values {
                assert_eq!(
                    file(None).change(key, value),
                    Ok(()),
                    "{} {value}",
                    key.name
                );
            }
        }
        assert_eq!(key("runs_state").values.len(), RunState::ALL.len() + 1);
    }

    #[test]
    fn a_change_keeps_every_other_line_and_the_diff_shows_it() {
        let text = "# mine\nschema = 1\nlog_tail = 20 # short\n\ntime = \"utc\"\n";
        let mut f = file(Some(text));
        assert_eq!(f.value(key("log_tail")), ("20".into(), Origin::File));
        assert_eq!(
            f.value(key("glyphs")),
            ("\"unicode\"".into(), Origin::Default)
        );
        assert_eq!(f.change(key("log_tail"), "30"), Ok(()));
        assert_eq!(f.change(key("glyphs"), "\"ascii\""), Ok(()));
        assert_eq!(f.value(key("log_tail")), ("30".into(), Origin::Session));
        assert_eq!(
            (f.view().log_tail, f.view().ascii, f.view().utc),
            (30, true, true)
        );
        let want = "  # mine\n  schema = 1\n- log_tail = 20 # short\n+ log_tail = 30 # short\n  \n  \
                    time = \"utc\"\n+ glyphs = \"ascii\"\n";
        assert_eq!(f.diff(), want);
        // The value of the file again is no change.
        assert_eq!(f.change(key("log_tail"), "20"), Ok(()));
        assert_eq!(f.changed.len(), 1);
        f.undo();
        assert!(!f.is_changed() && f.wanted() == text);
    }

    #[test]
    fn a_value_that_the_file_could_not_hold_is_refused() {
        let mut f = file(None);
        for (name, value) in [
            ("log_tail", "0"),
            ("runs_limit", "x"),
            ("runs_state", "\"no\""),
        ] {
            assert!(f.change(key(name), value).is_err(), "{name} = {value}");
        }
        assert!(!f.is_changed());
        for bad in [
            "schema = 1\nfollow = true\n",
            "schema = 2\n",
            "schema = 1\nlog_tail = 0\n",
            "x",
        ] {
            assert!(ordo_config::view_config_from_toml(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn it_is_saved_whole_and_never_over_another_ones_change() {
        let dir = std::env::temp_dir().join(format!("ordo-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("ordo").join("console.toml");
        let at = || ViewFile::at(Some(path.clone())).unwrap_or_else(|f| panic!("{}", f.message));
        let mut f = at();
        assert_eq!(f.change(key("log_mode"), "\"raw\""), Ok(()));
        assert_eq!(f.diff(), "+ schema = 1\n+ log_mode = \"raw\"\n");
        let saved = f.save().unwrap_or_else(|f| panic!("{}", f.message));
        assert_eq!(
            saved.value(key("log_mode")),
            ("\"raw\"".into(), Origin::File)
        );
        assert_eq!(at(), saved);
        // No temporary file is left next to it.
        assert_eq!(
            std::fs::read_dir(dir.join("ordo"))
                .map(Iterator::count)
                .ok(),
            Some(1)
        );

        let mut mine = at();
        assert_eq!(mine.change(key("glyphs"), "\"ascii\""), Ok(()));
        std::fs::write(&path, "schema = 1\n").unwrap_or_else(|e| panic!("{e}"));
        assert!(mine.save().is_err_and(|f| f.exit == Exit::State));
        assert_eq!(
            std::fs::read_to_string(&path).ok().as_deref(),
            Some("schema = 1\n")
        );

        std::fs::write(&path, "schema = 1\nnope = 1\n").unwrap_or_else(|e| panic!("{e}"));
        let bad = ViewFile::at(Some(path.clone()));
        assert!(bad.is_err_and(|f| f.exit == Exit::Invalid && f.message.contains("console.toml")));
        let _ = std::fs::remove_file(&path);
        std::fs::create_dir(&path).unwrap_or_else(|e| panic!("{e}"));
        assert!(ViewFile::at(Some(path)).is_err_and(|f| f.exit == Exit::State));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_time_is_shown_with_its_offset_and_anything_else_as_it_is() {
        let at = "2026-07-01T10:00:00Z";
        assert_eq!(Clock::new(true).time(at), "2026-07-01 10:00:00 UTC");
        let here = Clock::of("Europe/Amsterdam");
        assert_eq!(here.time(at), "2026-07-01 12:00:00 +02:00");
        for other in ["r-1", "2026-07-01T10:00:00+02:00", "Z", ""] {
            assert_eq!(here.time(other), other);
        }
        let text = format!("blackout until {at} (x)");
        assert_eq!(
            here.text(&text),
            "blackout until 2026-07-01 12:00:00 +02:00 (x)"
        );
    }
}
