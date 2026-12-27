//! 6 Project (spec 17.3): the executors with this console's checks, the policy, the locks with
//! who holds and who waits, and the blackout windows.

use std::sync::Arc;

use ordo_exec::visible::field;
use ordo_model::facts::{ExecutorFacts, TreeKind};
use ordo_model::project::{DirtyMode, LintSeverity, ReleaseMode, TreePolicy};
use ordo_model::record::CheckState;
use ordo_operator::facts::RunList;
use ordo_operator::supervisor::{Checked, HeldLock};
use ordo_operator::view::Clock;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, Lines, Look, Tabbed};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::pipelines::{or_none, told};
use crate::read::{Defined, Definitions, InUse};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct ProjectTab {
    items: Items,
    defined: Option<Arc<Defined>>,
    /// Why there are no definitions.
    error: Option<String>,
    /// The run that a lock's entry is about, by the entry's id.
    runs: Vec<(String, String)>,
    /// What the checks printed, by executor.
    outputs: Vec<(String, String)>,
}

const COLUMNS: [Column; 4] = [
    Column {
        title: "part",
        width: Some(18),
    },
    Column {
        title: "name",
        width: Some(34),
    },
    Column {
        title: "state",
        width: Some(24),
    },
    Column {
        title: "detail",
        width: None,
    },
];

const EXECUTORS: &str = "executors";
const POLICY: &str = "policy";
const LOCKS: &str = "locks";
const WINDOWS: &str = "blackout windows";

impl ProjectTab {
    pub(crate) fn update(
        &mut self,
        defined: Option<&Arc<Defined>>,
        in_use: Option<&InUse>,
        runs: &RunList,
        clock: &Clock,
    ) {
        let (Some(defined), Some(in_use)) = (defined, in_use) else {
            self.items.unread();
            return;
        };
        self.defined = Some(Arc::clone(defined));
        self.error = defined.read.as_ref().err().map(told);
        let output = |(name, c): &(String, Checked)| match c {
            Checked::Done(r) => Some((name.clone(), r.output.clone()?)),
            _ => None,
        };
        self.outputs = in_use.checks.iter().filter_map(output).collect();
        let mut all = Vec::new();
        if let Ok(d) = &defined.read {
            executors(&mut all, d, in_use);
            policy(&mut all, d);
        }
        // Who holds a lock does not depend on whether the definitions can be read.
        self.runs.clear();
        self.locks(&mut all, &in_use.locks, runs, clock);
        if let Ok(d) = &defined.read {
            allowed(&mut all, d);
            windows(&mut all, d, clock);
        }
        self.items.set(all);
    }

    fn locks(&mut self, all: &mut Vec<Item>, held: &[HeldLock], runs: &RunList, clock: &Clock) {
        for lock in held {
            let mut out = Lines::default();
            out.add("lock", &lock.name);
            out.add("held by", &lock.run);
            for w in &lock.waiting {
                out.add("waits for it", w);
            }
            let detail = match lock.waiting.len() {
                0 => String::new(),
                n => format!("{n} waiting to start"),
            };
            let id = format!("lock {}", lock.name);
            self.runs.push((id.clone(), lock.run.clone()));
            let state = Cell::Mark(Mark {
                token: Token::Running,
                word: "held",
            });
            let detail = format!("by {} {detail}", lock.run);
            all.push(item(LOCKS, id, &lock.name, state, detail, out.0));
        }
        let blocked = runs.runs.iter().filter(|r| !r.ended);
        for run in blocked {
            let Some(by) = run.blocked.as_ref().map(|by| clock.text(by)) else {
                continue;
            };
            let mut out = Lines::default();
            out.add("run", &format!("{}  {}", run.run, run.title));
            out.add("waits for", &by);
            let id = format!("waiting {}", run.run);
            self.runs.push((id.clone(), run.run.clone()));
            let state = Cell::Mark(Token::Blocked.into());
            all.push(item(LOCKS, id, &run.run, state, by, out.0));
        }
    }
}

fn item(
    part: &'static str,
    id: String,
    name: &str,
    state: Cell,
    detail: String,
    text: String,
) -> Item {
    let name = Cell::Text(name.to_owned());
    Item {
        id,
        part,
        cells: vec![Cell::Text(part.to_owned()), name, state, Cell::Text(detail)],
        text,
    }
}

fn executors(all: &mut Vec<Item>, d: &Definitions, in_use: &InUse) {
    for e in &d.executors.executors {
        let checked = in_use.checks.iter().find(|(n, _)| *n == e.name);
        let checked = checked.map_or(&Checked::Not, |(_, c)| c);
        let ready = d.readiness.iter().find(|r| r.name == e.name);
        let why_not = ready.and_then(|r| r.why_not.as_deref());
        let (token, word) = match checked {
            Checked::Running => (Token::Running, "check runs"),
            Checked::Not if why_not.is_some() => (Token::Withheld, "unverified"),
            Checked::Not => (Token::Queued, "not checked"),
            Checked::Done(r) => match r.state {
                CheckState::Passed => (Token::Succeeded, "verified"),
                CheckState::Failed => (Token::Failed, "CHECK FAILED"),
                CheckState::None => (Token::Withheld, "unverified"),
            },
        };
        let text = executor(d, e, checked, why_not);
        let state = Cell::Mark(Mark { token, word });
        let id = format!("executor {}", e.name);
        all.push(item(EXECUTORS, id, &e.name, state, summary(e), text));
    }
}

/// The line of `ordo executors`.
fn summary(e: &ExecutorFacts) -> String {
    let tree = match e.tree {
        TreeKind::Git => "git tree",
        TreeKind::None => "no tree",
    };
    let (dialect, os) = (e.dialect, e.os);
    let routed = if e.routed { ", routed" } else { "" };
    format!(
        "{dialect:?} on {os:?}, {:?}, {:?} hand-off, {tree}{routed}",
        e.target, e.handoff
    )
}

fn yes(is: bool) -> &'static str {
    if is { "yes" } else { "no" }
}

fn executor(
    d: &Definitions,
    e: &ExecutorFacts,
    checked: &Checked,
    why_not: Option<&str>,
) -> String {
    let mut out = Lines::default();
    out.add("executor", &format!("{}: {}", e.name, summary(e)));
    out.add("tty steps", yes(e.tty));
    out.add("routed", yes(e.routed));
    out.add("locks", &or_none(&e.locks));
    let resolves = e
        .program_resolves
        .map_or("unknown: it is of another OS", yes);
    out.add("program found", resolves);
    let snapshot = d.snapshots.iter().find(|s| s.executor == e.name);
    if let Some(s) = snapshot {
        out.add("snapshot", &format!("sha256 {}", s.sha256));
    }
    match why_not {
        Some(why) => out.add("verifiable", &format!("no: {why}")),
        None => out.add("verifiable", "yes"),
    }
    match checked {
        Checked::Running => out.add("check", "runs now"),
        Checked::Not => out.add("check", "this console has no result for this definition"),
        Checked::Done(r) => {
            out.add("check", r.state.as_str());
            if let Some(rc) = r.rc {
                out.add("check rc", &rc.to_string());
            }
            if let Some(why) = &r.detail {
                out.add("check detail", why);
            }
            let lines = r.output.as_deref().unwrap_or_default().lines().count();
            out.add("check output", &format!("{lines} lines; Enter shows them"));
        }
    }
    out.0
}

fn policy(all: &mut Vec<Item>, d: &Definitions) {
    let p = &d.config.policy;
    let mut add = |name: &str, value: String, text: String| {
        let id = format!("policy {name}");
        all.push(item(
            POLICY,
            id,
            name,
            Cell::Text(String::new()),
            value,
            text,
        ));
    };
    let text = |name: &str, value: &str| {
        let mut out = Lines::default();
        out.add(name, value);
        out.0
    };
    for (name, t) in [("definitions", &p.definitions), ("ad-hoc blocks", &p.adhoc)] {
        let (value, full) = tree(t);
        add(name, value, full);
    }
    let release = match p.release.default {
        ReleaseMode::Required => "required",
        ReleaseMode::None => "none",
    };
    let why = "whether you release a record before the agent reads its output";
    add("release", release.to_owned(), text(release, why));
    let lines = format!("{} lines", p.approval.max_lines);
    let why = "a longer script gets a warning at its approval";
    add("approval.max_lines", lines.clone(), text(&lines, why));
    let mut out = Lines::default();
    for l in &p.lint {
        let severity = match l.severity {
            LintSeverity::Info => "info",
            LintSeverity::Warn => "warn",
        };
        out.add(severity, &format!("{}   /{}/", l.message, l.pattern));
    }
    add("lint", count(p.lint.len(), "rule"), out.0);
    let mut out = Lines::default();
    for f in &p.forbid {
        out.add("forbidden", &format!("{}   /{}/", f.reason, f.pattern));
    }
    add("forbid", count(p.forbid.len(), "rule"), out.0);
    // The names only: a pattern can tell what it hides.
    let names: Vec<String> = p.redact.iter().map(|r| r.name.clone()).collect();
    let mut out = Lines::default();
    out.add("rules", &or_none(&names));
    out.0
        .push_str("Their names only; the patterns are in the project config.\n");
    add("redact", or_none(&names), out.0);
    let filters = or_none(&p.git.allowed_filters);
    add(
        "git.allowed_filters",
        filters.clone(),
        text("filters", &filters),
    );
}

fn count(n: usize, of: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {of}{s}")
}

fn tree(t: &TreePolicy) -> (String, String) {
    let dirty = match t.dirty {
        DirtyMode::Refuse => "refused",
        DirtyMode::Flag => "flagged at the approval",
        DirtyMode::Allow => "allowed, and recorded",
    };
    let mut out = Lines::default();
    let from = t.git_ref.as_deref();
    if let Some(name) = from {
        out.add("ref", name);
    }
    out.add("a dirty tree", dirty);
    out.add("ignored", &or_none(&t.dirty_ignore));
    let from = from.map(|r| format!("ref {r}, ")).unwrap_or_default();
    (format!("{from}a dirty tree is {dirty}"), out.0)
}

fn allowed(all: &mut Vec<Item>, d: &Definitions) {
    let resources = d.config.resources.as_ref();
    let allowed = resources.map(|r| r.allowed.as_slice()).unwrap_or_default();
    let mut out = Lines::default();
    out.add("allowed", &or_none(allowed));
    out.0
        .push_str("The patterns that a lock's name must match; * is [A-Za-z0-9._-]+.\n");
    let state = Cell::Text(count(allowed.len(), "pattern"));
    let id = "allowed lock names".to_owned();
    all.push(item(
        LOCKS,
        id,
        "allowed names",
        state,
        or_none(allowed),
        out.0,
    ));
}

fn windows(all: &mut Vec<Item>, d: &Definitions, clock: &Clock) {
    let version = &d.tzdb;
    for (n, w) in d.windows.iter().enumerate() {
        let b = &w.window;
        let days = [Some(b.weekdays.join(" ")), b.days.clone()];
        let days: Vec<String> = days
            .into_iter()
            .flatten()
            .filter(|d| !d.is_empty())
            .collect();
        let days = days.join(", days ");
        let when = format!("{days} {}-{} {}", b.from, b.to, b.tz);
        let mut out = Lines::default();
        out.add("locks", &b.resource);
        out.add("when", &when);
        out.add("margin", &format!("{} minutes before it", b.margin_minutes));
        let (word, token) = match w.now {
            true => ("in force", Token::Blocked),
            false => ("not now", Token::Queued),
        };
        match &w.next {
            Some((from, until)) => {
                let (from, until) = (clock.time(from), clock.time(until));
                out.add(word, &format!("from {from} until {until}"));
            }
            None => out.add(word, "no next time was found"),
        }
        out.add("time zones", version);
        let id = format!("window {} {}", n + 1, field(&b.resource));
        let state = Cell::Mark(Mark { token, word });
        all.push(item(WINDOWS, id, &b.resource, state, when, out.0));
    }
    if d.windows.is_empty() {
        let mut out = Lines::default();
        out.add("windows", "none is declared");
        out.add("time zones", version);
        let id = "no window".to_owned();
        let state = Cell::Text("none".to_owned());
        all.push(item(
            WINDOWS,
            id,
            "none declared",
            state,
            version.clone(),
            out.0,
        ));
    }
}

impl Tabbed for ProjectTab {
    fn board(&mut self) -> &mut Board {
        &mut self.items.board
    }

    fn show_pane(&mut self, name: &'static str) {
        self.items.show(name);
    }

    fn select(&mut self, id: &str) -> bool {
        self.items.select(id)
    }

    /// An executor's check output and snapshot.
    fn enter(&self) -> Option<Act> {
        let selected = self.items.selected()?;
        let name = selected.id.strip_prefix("executor ")?;
        let d = self.defined.as_ref()?.read.as_ref().ok()?;
        let s = d.snapshots.iter().find(|s| s.executor == name)?;
        let mut text = selected.text.clone();
        text.push_str("-- check output, redacted --\n");
        let output = self.outputs.iter().find(|(n, _)| n == name);
        text.push_str(output.map_or("none", |(_, out)| out));
        text.push_str(&format!("\n-- snapshot, redacted --\n{}\n", s.table));
        Some(Act::Read(format!("executor {name}"), text))
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        match key {
            'c' => Some(Some(Act::Checks)),
            'g' => {
                let id = self.items.selected().map(|i| &i.id);
                let run = self.runs.iter().find(|(i, _)| Some(i) == id);
                Some(run.map(|(_, run)| Act::Run(run.clone())))
            }
            'J' if self.items.part() == EXECUTORS => {
                let d = self.defined.as_ref()?.read.as_ref().ok()?;
                let json = serde_json::to_value(&d.executors).unwrap_or_default();
                let title = "ordo executors --json".to_owned();
                Some(Some(Act::Read(title, json.to_string())))
            }
            'J' => Some(Some(Act::Say(
                "only the executors have a JSON form (ordo executors --json)".to_owned(),
            ))),
            _ => None,
        }
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let title = match &self.error {
            Some(why) => format!("Project: the definitions CANNOT BE READ: {why}"),
            None => "Project".to_owned(),
        };
        let look = Look {
            title,
            columns: &COLUMNS,
            empty: self
                .error
                .as_deref()
                .unwrap_or("the definitions are being read"),
            entry: "",
        };
        self.items.board.draw(f, area, look, theme);
    }
}
