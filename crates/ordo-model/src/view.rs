//! `console.toml` (spec 17.6, D108): the console's view defaults. None of them changes a gate, a
//! prompt, an execution, a policy or what is recorded.

use std::num::NonZeroU32;

use serde::Deserialize;

use crate::record::RunState;

/// `%APPDATA%\ordo\console.toml` or `$XDG_CONFIG_HOME/ordo/console.toml`. An absent key has the
/// default of [`ViewDefaults`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewConfig {
    /// The file-format major; must be one of [`crate::SCHEMA_MAJORS`].
    pub schema: u32,
    /// The stream a step's output opens with.
    pub log_stream: Option<LogStream>,
    /// Its form.
    pub log_mode: Option<LogMode>,
    /// Whether it stays at its end while it grows.
    pub log_follow: Option<bool>,
    /// How many of its lines are shown.
    pub log_tail: Option<NonZeroU32>,
    /// The runs that are listed: `all`, or those in one state.
    pub runs_state: Option<RunsState>,
    /// How many runs are listed.
    pub runs_limit: Option<NonZeroU32>,
    /// The zone of the times.
    pub time: Option<TimeZoneOf>,
    /// Whether colours are used; never with `NO_COLOR`.
    pub colour: Option<Colour>,
    /// The glyphs.
    pub glyphs: Option<Glyphs>,
    /// Whether a record opens as the agent sees it.
    pub agent_view: Option<bool>,
    /// When a new entry of the queue plays a sound.
    pub queue_sound: Option<QueueSound>,
}

/// `queue_sound` (spec 17.8, D197).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum QueueSound {
    /// For every new entry.
    Every,
    /// Only when the queue was empty.
    First,
    /// Never.
    Off,
}

/// `log_stream`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogStream {
    /// stdout.
    Out,
    /// stderr.
    Err,
    /// Both, in the order they came.
    Merged,
}

/// `log_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogMode {
    /// Normalised text.
    Text,
    /// The stored bytes, escaped (D110).
    Raw,
}

/// `runs_state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunsState {
    /// Every run.
    All,
    /// Those in this state.
    Only(RunState),
}

impl<'de> Deserialize<'de> for RunsState {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        if text == "all" {
            return Ok(RunsState::All);
        }
        let state = RunState::ALL.into_iter().find(|s| s.as_str() == text);
        let known = || RunState::ALL.map(RunState::as_str).join(", ");
        let wrong = || serde::de::Error::custom(format!("{text:?}: all, {}", known()));
        state.map(RunsState::Only).ok_or_else(wrong)
    }
}

/// `time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimeZoneOf {
    /// The system's, with its offset.
    Local,
    /// UTC.
    Utc,
}

/// `colour`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Colour {
    /// Unless the terminal says that it has none (`TERM=dumb`).
    Auto,
    /// Always.
    Always,
    /// Never.
    Never,
}

/// `glyphs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Glyphs {
    /// Unicode.
    Unicode,
    /// ASCII only.
    Ascii,
}
