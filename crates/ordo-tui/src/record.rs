//! The record view (spec 17.3): every field of a run's record in one of its tabs, as the human
//! or as the agent may see it, the stored output of its steps, and its journal.

use std::sync::Arc;

use ordo_exec::visible::field;
use ordo_operator::Event;
use ordo_operator::facts::Stream;
use ordo_operator::view::{Clock, LogStream, View};
use ordo_operator::watched::{RecordRead, Watch, Watched};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use serde_json::Value;

use crate::list::Move;
use crate::pane::pane;
use crate::read::Snapshot;
use crate::text::Text;
use crate::theme::Theme;
use crate::token::Token;

/// A tab of the record view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordTab {
    /// What the run is, and what it ran with.
    Summary,
    /// The steps, one of them in full.
    Steps,
    /// A step's stored output.
    Output,
    /// The approvals.
    Approvals,
    /// The artifacts, with what the journal says of them.
    Artifacts,
    /// The choices commands.
    Choices,
    /// `events.jsonl`.
    Journal,
    /// The JSON of `ordo show --json`.
    Json,
}

impl RecordTab {
    /// All of them, in the order of the keys.
    pub const ALL: [RecordTab; 8] = [
        RecordTab::Summary,
        RecordTab::Steps,
        RecordTab::Output,
        RecordTab::Approvals,
        RecordTab::Artifacts,
        RecordTab::Choices,
        RecordTab::Journal,
        RecordTab::Json,
    ];

    /// Its title, as `docs/console.md` writes it.
    pub fn title(self) -> &'static str {
        match self {
            RecordTab::Summary => "Summary",
            RecordTab::Steps => "Steps and gates",
            RecordTab::Output => "Output",
            RecordTab::Approvals => "Approvals",
            RecordTab::Artifacts => "Artifacts",
            RecordTab::Choices => "Choices",
            RecordTab::Journal => "Journal",
            RecordTab::Json => "JSON",
        }
    }
}

/// The tab of each part of a record; the longest name that fits counts, and what has none is
/// in Summary. A finally step has the fields of a step.
const TAB_OF: [(&str, RecordTab); 5] = [
    ("steps", RecordTab::Steps),
    ("steps.output", RecordTab::Output),
    ("steps.artifacts", RecordTab::Artifacts),
    ("approvals", RecordTab::Approvals),
    ("choices", RecordTab::Choices),
];

/// Whether `field` is `of` or inside it.
fn within(field: &str, of: &str) -> bool {
    let rest = field.strip_prefix(of);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The tab that shows the field `field` of a record, written as `steps.gates.name`.
pub fn tab_of(field: &str) -> RecordTab {
    let finally = within(field, "finally").then(|| field.replacen("finally", "steps", 1));
    let field = finally.as_deref().unwrap_or(field);
    let fits = TAB_OF.iter().filter(|(of, _)| within(field, of));
    let longest = fits.max_by_key(|(of, _)| of.len());
    longest.map_or(RecordTab::Summary, |(_, tab)| *tab)
}

/// Whether `tab` shows `field` or something inside it.
fn shows(tab: RecordTab, field: &str) -> bool {
    tab_of(field) == tab || TAB_OF.iter().any(|(of, t)| *t == tab && within(of, field))
}

/// The fields that come first, in this order; the others follow by name.
const FIRST: [&str; 34] = [
    "run",
    "n",
    "name",
    "id",
    "kind",
    "title",
    "stage",
    "type",
    "state",
    "outcome",
    "reason",
    "rc",
    "rc_expected",
    "created",
    "started",
    "ended",
    "duration_ms",
    "released",
    "release_mismatch",
    "release_required",
    "release",
    "recovered_by",
    "what",
    "input",
    "executor",
    "declared",
    "actual",
    "result",
    "cancel",
    "inputs",
    "definition",
    "trees",
    "executors",
    "gates",
];

/// Writes the fields of a tab.
struct Fields<'a> {
    out: String,
    tab: RecordTab,
    /// What stands before a field that is withheld from the agent.
    withheld: &'a str,
    clock: &'a Clock,
}

/// The fields that hold a time of ordo's own. Another text that is a time is a value, and stays as
/// it is.
const TIMES: [&str; 7] = [
    "created",
    "steps.started",
    "steps.ended",
    "steps.gates.waiver.at",
    "approvals.at",
    "release.at",
    "cancel.at",
];

impl Fields<'_> {
    fn line(&mut self, deep: usize, name: &str, value: &str) {
        let name = format!("{}{}", "  ".repeat(deep), field(name));
        self.out.push_str(&format!("{name:<22} {value}\n"));
    }

    /// The fields of `all`; in the Agent view those that `agent` lacks are marked.
    fn object(&mut self, at: &str, all: &Value, agent: Option<&Value>, deep: usize) {
        let Some(map) = all.as_object() else {
            return;
        };
        let first = |k: &str| FIRST.iter().position(|f| *f == k).unwrap_or(FIRST.len());
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort_by_key(|k| (first(k), k.as_str()));
        for key in keys {
            let path = match at {
                "" => key.clone(),
                at => format!("{at}.{key}"),
            };
            if !shows(self.tab, &path) {
                continue;
            }
            let theirs = agent.map(|a| a.get(key));
            if theirs == Some(None) {
                let mark = self.withheld.to_owned();
                self.line(deep, key, &mark);
                continue;
            }
            self.value(&path, key, &map[key], theirs.flatten(), deep);
        }
    }

    fn value(&mut self, at: &str, name: &str, all: &Value, agent: Option<&Value>, deep: usize) {
        match all {
            Value::Null => self.line(deep, name, "-"),
            Value::String(s) if s.contains('\n') => {
                self.line(deep, name, "");
                for l in s.lines() {
                    self.out.push_str(&format!("{}| {l}\n", "  ".repeat(deep)));
                }
            }
            Value::String(s) if TIMES.contains(&at) => {
                let time = self.clock.time(s);
                self.line(deep, name, &field(&time));
            }
            Value::String(s) => self.line(deep, name, &field(s)),
            Value::Array(list) if list.is_empty() => self.line(deep, name, "none"),
            Value::Array(list) => {
                for (i, item) in list.iter().enumerate() {
                    let name = format!("{name} {}", i + 1);
                    let agent = agent.and_then(|a| a.get(i));
                    self.value(at, &name, item, agent, deep);
                }
            }
            Value::Object(map) if map.is_empty() => self.line(deep, name, "none"),
            Value::Object(_) => {
                self.line(deep, name, "");
                self.object(at, all, agent, deep + 1);
            }
            other => self.line(deep, name, &other.to_string()),
        }
    }
}

/// The record, and the output of a step when it is shown.
type Drawn = (Option<Arc<RecordRead>>, Option<Arc<String>>);

/// The view as the human left it.
pub(crate) struct RecordView {
    pub(crate) run: String,
    tab: RecordTab,
    /// Shows what the agent sees.
    agent: bool,
    /// Which of the steps, main ones first.
    step: usize,
    stream: Stream,
    raw: bool,
    seen: Arc<Snapshot>,
    clock: Clock,
    text: Text,
    /// What `text` is of; another tab, step or view begins at its first line.
    of: Option<(RecordTab, bool, usize, Stream, bool)>,
    /// What was read when it was written.
    from: Option<Drawn>,
}

impl RecordView {
    pub(crate) fn new(run: String, agent: Option<bool>, view: &View) -> RecordView {
        RecordView {
            run,
            tab: RecordTab::Summary,
            agent: agent.unwrap_or(view.agent_view),
            step: 0,
            stream: opens(view),
            raw: view.log_raw,
            clock: Clock::new(view.utc),
            seen: Arc::default(),
            text: Text::default(),
            of: None,
            from: None,
        }
    }

    pub(crate) fn update(&mut self, seen: &Arc<Snapshot>, theme: Theme) {
        self.seen = Arc::clone(seen);
        let of = Some((self.tab, self.agent, self.step, self.stream, self.raw));
        let watched = seen.watched.as_ref().map(|w| Arc::clone(&w.output));
        let from = Some((seen.record.clone(), watched));
        if self.of == of && self.from == from {
            return;
        }
        if self.of != of {
            self.of = of;
            self.text = Text::default();
        }
        self.from = from;
        let text = match self.read() {
            Some(read) => self.describe(read, theme),
            None => "it is being read\n".to_owned(),
        };
        self.text.set(&text);
    }

    fn read(&self) -> Option<&RecordRead> {
        let read = self.seen.record.as_deref()?;
        (read.run == self.run).then_some(read)
    }

    /// The number of the chosen step.
    fn number(&self) -> Option<u32> {
        let steps = steps(&self.read()?.operator);
        u32::try_from(steps.get(self.step)?.1["n"].as_u64()?).ok()
    }

    /// The output that is to be read for it.
    pub(crate) fn watch(&self) -> Option<Watch> {
        let open = self.tab == RecordTab::Output;
        let step = open.then(|| self.number()).flatten();
        Some(Watch {
            id: self.run.clone(),
            step: Some(step?),
            stream: self.stream,
            raw: self.raw,
            tail: None,
        })
    }

    pub(crate) fn go(&mut self, to: Move) {
        self.text.go(to);
    }

    /// A key of the view that changes only what it shows; whether it was one.
    pub(crate) fn key(&mut self, code: KeyCode) -> bool {
        let all = RecordTab::ALL;
        let at = all.iter().position(|t| *t == self.tab).unwrap_or(0);
        let steps = self.read().map_or(0, |r| steps(&r.operator).len());
        match code {
            KeyCode::Left => self.tab = all[at.saturating_sub(1)],
            KeyCode::Right => self.tab = all[(at + 1).min(all.len() - 1)],
            KeyCode::Char('n') => self.step = (self.step + 1).min(steps.saturating_sub(1)),
            KeyCode::Char('p') => self.step = self.step.saturating_sub(1),
            KeyCode::Char('o') => self.stream = next(self.stream),
            KeyCode::Char('R') => self.raw = !self.raw,
            KeyCode::Char('A') => self.agent = !self.agent,
            KeyCode::Char('J') => self.tab = RecordTab::Json,
            _ => return false,
        }
        true
    }

    /// Opens at this tab, for a command that asks for it.
    pub(crate) fn open(&mut self, tab: RecordTab) {
        self.tab = tab;
    }

    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let tab = |t: RecordTab| match t == self.tab {
            true => format!("[{}]", t.title()),
            false => format!(" {} ", t.title()),
        };
        let who = if self.agent {
            "AGENT VIEW"
        } else {
            "all of it"
        };
        let title = format!("{} {} {who}", self.run, theme.dot());
        let area = pane(f, area, &title, true, theme);
        let tabs: String = RecordTab::ALL.map(tab).concat();
        let area = pane(f, area, &tabs, false, theme);
        self.text.draw(f, area, theme);
    }

    fn describe(&self, read: &RecordRead, theme: Theme) -> String {
        let sign = theme.glyph(Token::Withheld);
        let mut out = String::new();
        for w in &read.warnings {
            out.push_str(&format!("{} {}\n", theme.glyph(Token::Integrity), field(w)));
        }
        if self.agent && read.withheld {
            out.push_str(&format!(
                "{sign} withheld until release; ordo show --output and ordo log exit 8\n"
            ));
        } else if self.agent {
            out.push_str("the agent sees all of it\n");
        }
        let shown = if self.agent {
            &read.agent
        } else {
            &read.operator
        };
        match self.tab {
            RecordTab::Json => {
                out.push_str(&serde_json::to_string_pretty(shown).unwrap_or_default())
            }
            RecordTab::Journal => {
                let line = |e| serde_json::to_string(e).unwrap_or_default() + "\n";
                out.extend(read.journal.iter().map(line));
            }
            _ => {
                let withheld = format!("{sign} withheld");
                self.fields(&mut out, read, &withheld);
            }
        }
        out
    }

    fn fields(&self, out: &mut String, read: &RecordRead, withheld: &str) {
        // `ordo wait` tells the agent which run recovers it.
        let of_wait = |record: &Value| {
            let mut record = record.clone();
            if let Some(o) = record.as_object_mut() {
                let by = read.recovered_by.clone();
                o.insert("recovered_by".into(), by.map_or(Value::Null, Value::String));
            }
            record
        };
        let (operator, agent) = (of_wait(&read.operator), of_wait(&read.agent));
        let agent = self.agent.then_some(&agent);
        let mut fields = Fields {
            out: String::new(),
            tab: self.tab,
            withheld,
            clock: &self.clock,
        };
        if self.tab == RecordTab::Summary {
            summary(out, read);
            fields.object("", &operator, agent, 0);
        }
        let steps = steps(&operator);
        let step = steps.get(self.step).map(|(list, step, i)| {
            let theirs = agent.and_then(|a| a[*list].get(*i));
            (*step, agent.map(|_| theirs.unwrap_or(&Value::Null)))
        });
        match self.tab {
            RecordTab::Approvals | RecordTab::Choices => {
                fields.object("", &operator, agent, 0);
            }
            RecordTab::Artifacts => {
                for (list, step, i) in &steps {
                    let theirs = agent.map(|a| &a[*list][*i]);
                    fields.out.push_str(&format!("-- {} --\n", name(step)));
                    fields.object("steps", step, theirs, 0);
                }
                fields.out.push_str("-- the journal --\n");
                let of = |e: &&Event| e.ev.starts_with("artifact");
                let line = |e| serde_json::to_string(e).unwrap_or_default() + "\n";
                fields.out.extend(read.journal.iter().filter(of).map(line));
            }
            RecordTab::Steps | RecordTab::Output => {
                for (i, (list, step, at)) in steps.iter().enumerate() {
                    let theirs = agent.map(|a| &a[*list][*at]);
                    let mark = if i == self.step { ">" } else { " " };
                    let line = status(step, *list == "finally", theirs, withheld);
                    fields.out.push_str(&format!("{mark} {line}"));
                }
                if let Some((step, theirs)) = step {
                    fields.out.push_str(&format!("-- {} --\n", name(step)));
                    fields.object("steps", step, theirs, 0);
                }
            }
            _ => {}
        }
        if steps.is_empty() && self.tab != RecordTab::Summary && operator["steps"].is_null() {
            fields
                .out
                .push_str("the record is written when the run ends\n");
        }
        out.push_str(&fields.out);
        if self.tab == RecordTab::Output {
            self.output(out, read, withheld);
        }
    }

    fn output(&self, out: &mut String, read: &RecordRead, withheld: &str) {
        let form = if self.raw { "raw" } else { "text" };
        out.push_str(&format!("-- {} {form} --\n", stream(self.stream)));
        if self.agent && read.withheld {
            out.push_str(&format!("{withheld}\n"));
            return;
        }
        let watched = self.seen.watched.as_deref();
        let is = |w: &&Watched| Some(&w.watch) == self.watch().as_ref();
        let Some(w) = watched.filter(is) else {
            out.push_str("it is being read\n");
            return;
        };
        for e in &w.errors {
            out.push_str(&format!("CANNOT BE READ: {}\n", field(e)));
        }
        for n in &w.notes {
            out.push_str(&format!("-- {} --\n", field(n)));
        }
        out.push_str(&w.output);
    }
}

/// The stream that an output opens with.
pub(crate) fn opens(view: &View) -> Stream {
    match view.log_stream {
        LogStream::Out => Stream::Out,
        LogStream::Err => Stream::Err,
        LogStream::Merged => Stream::Merged,
    }
}

pub(crate) fn stream(s: Stream) -> &'static str {
    match s {
        Stream::Out => "out",
        Stream::Err => "err",
        Stream::Merged => "merged",
    }
}

pub(crate) fn next(s: Stream) -> Stream {
    match s {
        Stream::Out => Stream::Err,
        Stream::Err => Stream::Merged,
        Stream::Merged => Stream::Out,
    }
}

/// The steps, with the list each is in and its place there.
fn steps(record: &Value) -> Vec<(&'static str, &Value, usize)> {
    let of = |list: &'static str| {
        let steps = record[list].as_array().into_iter().flatten().enumerate();
        steps.map(move |(i, s)| (list, s, i))
    };
    of("steps").chain(of("finally")).collect()
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("-")
}

fn name(step: &Value) -> String {
    format!("step {} {}", step["n"], field(word(step, "id")))
}

/// The line and the gate table that `ordo show` prints for a step.
fn status(step: &Value, finally: bool, agent: Option<&Value>, withheld: &str) -> String {
    let stage = step["stage"].as_str();
    let place = match (stage, finally) {
        (_, true) => " (finally)".to_owned(),
        (Some(stage), _) => format!(" (stage {})", field(stage)),
        _ => String::new(),
    };
    let kind = match word(step, "type") {
        "approve" => "approve, ".to_owned(),
        _ => String::new(),
    };
    let rc = match &step["rc"] {
        Value::Null => "-".to_owned(),
        rc => rc.to_string(),
    };
    let mut out = format!(
        "{}{place}: {kind}{} rc {rc} (expected {})\n",
        name(step),
        word(step, "outcome"),
        step["rc_expected"]
    );
    for (i, g) in step["gates"].as_array().into_iter().flatten().enumerate() {
        let theirs = agent.map(|a| &a["gates"][i]);
        let hidden = theirs.is_some_and(|t| t.get("actual").is_none());
        let actual = match &g["actual"] {
            _ if hidden => withheld.to_owned(),
            Value::Null => "-".to_owned(),
            actual => field(&actual.to_string()),
        };
        out.push_str(&format!(
            "    {} | {} | {actual} | {}\n",
            field(word(g, "name")),
            field(&g["declared"].to_string()),
            word(g, "result")
        ));
    }
    out
}

/// What `ordo show` says first.
fn summary(out: &mut String, read: &RecordRead) {
    let r = &read.operator;
    let reason = r["reason"].as_str();
    let reason = reason.map(|why| format!(" ({})", field(why)));
    out.push_str(&format!(
        "{}: {} — {}{}\n",
        read.run,
        field(word(r, "title")),
        word(r, "state"),
        reason.unwrap_or_default()
    ));
    if let Some(note) = &read.declined {
        out.push_str(&format!("{}\n", field(note)));
    }
    if r.get("cancel").is_some_and(|c| !c["requester"].is_null()) {
        out.push_str("cancelled by a request from another terminal; its labels are not verified\n");
    }
    if r["steps"].is_null() {
        out.push_str("it has no record yet: that is written when the run ends\n");
    }
}
