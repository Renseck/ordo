//! 7 Health (spec 17.3): what `ordo doctor` and `ordo status` say, labelled as theirs, next to
//! what this console knows itself; the sensitive files that are left, the start report, the runs
//! that cannot be read, the integrity warnings, and pruning.

use std::sync::Arc;

use ordo_model::claude::{ClaudeFacts, RuleState, Written};
use ordo_model::facts::{Leftover, Unreadable};
use ordo_operator::facts::{Integrity, RunList};
use ordo_operator::supervisor::Supervisor;
use ratatui::Frame;
use ratatui::layout::Rect;
use serde_json::Value;

use crate::board::{Act, Board, Lines, Look, Tabbed};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::pipelines::told;
use crate::read::{Diagnosis, Snapshot};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct HealthTab {
    items: Items,
    diagnosis: Option<Arc<Diagnosis>>,
    status: Value,
    /// The run that an entry is about, by the entry's id.
    runs: Vec<(String, String)>,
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
        width: Some(20),
    },
    Column {
        title: "detail",
        width: None,
    },
];

const THIS: &str = "this ordo";
const DOCTOR: &str = "doctor";
const STATUS: &str = "status";
const LEFT: &str = "sensitive files";
const START: &str = "start report";
const UNREADABLE: &str = "unreadable runs";
const HISTORY: &str = "refresh history";
const INTEGRITY: &str = "integrity";
const RETENTION: &str = "retention";

#[cfg(test)]
impl HealthTab {
    pub(crate) fn ids(&self) -> Vec<String> {
        self.items.ids()
    }
}

/// The entries as they are collected.
#[derive(Default)]
struct All {
    items: Vec<Item>,
    runs: Vec<(String, String)>,
}

impl All {
    fn add(&mut self, part: &'static str, name: &str, state: Cell, detail: &str, text: String) {
        let cell = |t: &str| Cell::Text(t.to_owned());
        self.items.push(Item {
            id: format!("{part} {name}"),
            part,
            cells: vec![cell(part), cell(name), state, cell(detail)],
            text,
        });
    }

    /// The entry added last is about `run`.
    fn of(&mut self, run: &str) {
        if let Some(i) = self.items.last() {
            self.runs.push((i.id.clone(), run.to_owned()));
        }
    }
}

fn mark(token: Token, word: &'static str) -> Cell {
    Cell::Mark(Mark { token, word })
}

fn fine() -> Cell {
    mark(Token::Succeeded, "fine")
}

fn line(name: &str, value: &str) -> String {
    let mut out = Lines::default();
    out.add(name, value);
    out.0
}

impl HealthTab {
    /// `version` is what `ordo --version` prints.
    pub(crate) fn update(&mut self, supervisor: &Supervisor, seen: &Snapshot, version: &str) {
        let (Some(diagnosis), Some(integrity), Some(status)) =
            (&seen.diagnosis, &seen.integrity, &seen.status)
        else {
            self.items.unread();
            return;
        };
        let mut all = All::default();
        // What may need the human comes first.
        for l in &status.sensitive_leftovers {
            left(&mut all, l);
        }
        for u in &status.unverified_recovery {
            let run = u.run.as_deref().unwrap_or("(runs directory)");
            let text = line("nothing deleted", &u.reason);
            let state = mark(Token::Integrity, "NOT DELETED");
            all.add(LEFT, run, state, &u.reason, text);
            all.of(run);
        }
        if status.sensitive_leftovers.is_empty() && status.unverified_recovery.is_empty() {
            let text = line("sensitive files", "none is known to be left");
            all.add(LEFT, "none left", fine(), "", text);
        }
        unreadable(&mut all, &seen.runs, &status.unreadable_runs);
        history(&mut all, seen);
        checked(&mut all, &seen.runs, integrity);
        retention(&mut all, seen);
        let notes = supervisor.notes();
        let lines = format!("{} lines; Enter shows them", notes.lines().count());
        all.add(
            START,
            "this console",
            Cell::Text(String::new()),
            &lines,
            notes,
        );
        this(&mut all, supervisor, version);
        doctor(&mut all, diagnosis);
        self.status = serde_json::to_value(status).unwrap_or_default();
        fields(&mut all, STATUS, "ordo status", &self.status);
        self.diagnosis = Some(Arc::clone(diagnosis));
        self.runs = all.runs;
        self.items.set(all.items);
    }
}

fn this(all: &mut All, supervisor: &Supervisor, version: &str) {
    let version = version.trim();
    let text = line("version", version);
    all.add(THIS, "version", Cell::Text(String::new()), version, text);
    let session = supervisor.session();
    let dir = session.store().dir().display().to_string();
    let how = "a file was written and removed there when this console opened the project";
    let mut out = Lines::default();
    out.add("state dir", &dir);
    out.add("write probe", how);
    all.add(THIS, "write probe", fine(), &dir, out.0);
    let (state, value) = match session.outer_job() {
        _ if !cfg!(windows) => (fine(), "not needed (process groups)".to_owned()),
        Ok(()) => (fine(), "this console is in its own".to_owned()),
        Err(why) => (
            mark(Token::Integrity, "unavailable"),
            format!("{why}: tty steps are refused (D27)"),
        ),
    };
    let text = line("outer job", &value);
    all.add(THIS, "outer job", state, &value, text);
}

fn doctor(all: &mut All, diagnosis: &Diagnosis) {
    match &diagnosis.read {
        Ok(d) => {
            let json = serde_json::to_value(d).unwrap_or_default();
            fields(all, DOCTOR, "ordo doctor", &json);
            claude(all, &d.claude, &d.version);
            if d.store.as_ref().is_some_and(|s| s.root_error.is_some()) {
                refused(all);
            }
        }
        Err(f) => {
            let why = told(f);
            let state = mark(Token::Integrity, "unreadable");
            all.add(DOCTOR, "ordo doctor", state, &why, line("error", &why));
        }
    }
}

/// Its field `root_error` when it has one: this console still runs, and nothing starts in it.
fn refused(all: &mut All) {
    let id = format!("{DOCTOR} root_error");
    if let Some(item) = all.items.iter_mut().find(|i| i.id == id) {
        item.cells[2] = mark(Token::Integrity, "REFUSED");
    }
}

/// Its field `claude` in doctor's own words, in place of the JSON.
fn claude(all: &mut All, facts: &ClaudeFacts, version: &str) {
    let id = format!("{DOCTOR} claude");
    let Some(item) = all.items.iter_mut().find(|i| i.id == id) else {
        return;
    };
    let (missing, not_known) = (
        facts.denies(RuleState::Missing),
        facts.denies(RuleState::NotKnown),
    );
    let (state, detail) = match (missing, not_known) {
        (0, 0) => (fine(), "every deny rule is there".to_owned()),
        (0, n) => (
            mark(Token::Withheld, "not known"),
            format!("whether {n} deny rules are there is not known"),
        ),
        (n, _) => (
            mark(Token::Integrity, "rules missing"),
            format!("{n} deny rules are missing; Enter shows them"),
        ),
    };
    item.cells[2] = state;
    item.cells[3] = Cell::Text(detail);
    item.text = facts.lines(version, Written::All).join("\n") + "\n";
}

/// Every field of what `command` prints, under its own name.
fn fields(all: &mut All, part: &'static str, command: &str, json: &Value) {
    for (name, value) in json.as_object().into_iter().flatten() {
        let short = match value {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        let mut out = Lines::default();
        out.add("as", &format!("{command} --json has it now"));
        let whole = match value {
            Value::Array(_) | Value::Object(_) => {
                serde_json::to_string_pretty(value).unwrap_or_default()
            }
            _ => short.clone(),
        };
        out.0.push_str(&format!("{name}: {whole}\n"));
        let state = Cell::Text(String::new());
        all.add(part, name, state, &short, out.0);
    }
}

fn left(all: &mut All, l: &Leftover) {
    let why = l.detail.as_deref().unwrap_or("no reason is recorded");
    let mut out = Lines::default();
    out.add("run", &l.run);
    out.add("step", &l.n.to_string());
    out.add("file", &l.name);
    out.add("not deleted", why);
    out.0
        .push_str("x tries every one of these again, and so does the next start.\n");
    let name = format!("{} step {} {}", l.run, l.n, l.name);
    let state = mark(Token::Integrity, "NOT DELETED");
    all.add(LEFT, &name, state, why, out.0);
    all.of(&l.run);
}

fn unreadable(all: &mut All, runs: &RunList, also: &[Unreadable]) {
    // Both readings can name a run, each in its own words.
    let mut told: Vec<&Unreadable> = also.iter().collect();
    let new = |u: &&Unreadable| also.iter().all(|a| a.run != u.run);
    told.extend(runs.unreadable.iter().filter(new));
    for u in &told {
        let run = u.run.as_deref().unwrap_or("(runs directory)");
        let state = mark(Token::Integrity, "unreadable");
        let mut out = Lines::default();
        out.add("run", run);
        out.add("cannot be read", &u.detail);
        all.add(UNREADABLE, run, state, &u.detail, out.0);
    }
    if told.is_empty() {
        let text = line("unreadable runs", "none");
        all.add(UNREADABLE, "none", fine(), "", text);
    }
}

/// Without it every result of a probe is stale (spec 16.7).
fn history(all: &mut All, seen: &Snapshot) {
    let pages = seen.probes.as_ref().and_then(|p| p.read.as_ref().ok());
    let Some(why) = pages.and_then(|p| p.human.history_error.as_ref()) else {
        return;
    };
    let mut out = Lines::default();
    out.add("file", &why.path);
    out.add("cannot be read", &why.to_string());
    out.0.push_str(
        "Every result of a probe is stale until the file is moved aside and the probes are refreshed.\n",
    );
    let state = mark(Token::Integrity, "unreadable");
    all.add(HISTORY, "refreshes.jsonl", state, &why.problem, out.0);
}

/// The two warnings of the CLI (D54), and how far the hashing is.
fn checked(all: &mut All, runs: &RunList, integrity: &Integrity) {
    let mut wrong = 0;
    let released = runs.runs.iter().filter(|r| r.release_mismatch);
    let released = released.map(|r| (&r.run, format!("release hash mismatch for {}", r.run)));
    let output = integrity.checked.iter();
    let output = output.flat_map(|(run, all)| all.iter().map(move |w| (run, w.clone())));
    for (run, warning) in released.chain(output) {
        wrong += 1;
        let mut out = Lines::default();
        out.add("warning", &warning);
        out.0.push_str(
            "The record reads as not released; what it names is not what was released.\n",
        );
        all.add(
            INTEGRITY,
            &warning,
            mark(Token::Integrity, "MISMATCH"),
            run,
            out.0,
        );
        all.of(run);
    }
    let done = integrity.checked.len();
    let progress = match integrity.left {
        0 => format!("the output of {done} released runs was hashed"),
        n => format!("{done} released runs were hashed, {n} are still to do"),
    };
    let state = match (wrong, integrity.left) {
        (0, 0) => fine(),
        (0, _) => mark(Token::Running, "hashing"),
        _ => mark(Token::Integrity, "see above"),
    };
    let mut out = Lines::default();
    out.add("output hashes", &progress);
    out.0
        .push_str("Against the hashes in each record, once each time this tab is opened.\n");
    all.add(INTEGRITY, "output hashes", state, &progress, out.0);
}

fn retention(all: &mut All, seen: &Snapshot) {
    let read = seen.defined.as_ref().and_then(|d| d.read.as_ref().ok());
    let value = match read.map(|d| &d.config.retention) {
        None => "the definitions cannot be read".to_owned(),
        Some(None) => "no [retention]: nothing is offered for pruning".to_owned(),
        Some(Some(r)) => {
            let json = serde_json::to_value(r).unwrap_or_default();
            let fields = json.as_object().into_iter().flatten();
            let set = fields.filter(|(_, v)| !v.is_null());
            let set: Vec<String> = set.map(|(k, v)| format!("{k} = {v}")).collect();
            set.join(", ")
        }
    };
    let mut out = Lines::default();
    out.add("[retention]", &value);
    out.0
        .push_str("p lists the runs past it, and asks before it deletes them.\n");
    let state = Cell::Text(String::new());
    all.add(RETENTION, "ordo prune", state, &value, out.0);
}

impl Tabbed for HealthTab {
    fn board(&mut self) -> &mut Board {
        &mut self.items.board
    }

    fn show_pane(&mut self, name: &'static str) {
        self.items.show(name);
    }

    fn select(&mut self, id: &str) -> bool {
        self.items.select(id)
    }

    fn enter(&self) -> Option<Act> {
        let i = self.items.selected()?;
        Some(Act::Read(i.id.clone(), i.text.clone()))
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        Some(match key {
            'x' => Some(Act::Leftovers),
            'p' => Some(Act::Prune),
            'g' => {
                let id = self.items.selected().map(|i| &i.id);
                let run = self.runs.iter().find(|(i, _)| Some(i) == id);
                run.map(|(_, run)| Act::Run(run.clone()))
            }
            'J' if self.items.part() == DOCTOR => {
                let read = self.diagnosis.as_ref()?.read.as_ref().ok();
                let json = read.map(|d| serde_json::to_value(d).unwrap_or_default());
                json.map(|j| Act::Read("ordo doctor --json".to_owned(), j.to_string()))
            }
            'J' if self.items.part() == STATUS => Some(Act::Read(
                "ordo status --json".to_owned(),
                self.status.to_string(),
            )),
            'J' => Some(Act::Say(
                "select a line of doctor or of status: they have a JSON form".to_owned(),
            )),
            _ => return None,
        })
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let look = Look {
            title: "Health".to_owned(),
            columns: &COLUMNS,
            empty: "it is being read",
            entry: "",
        };
        self.items.board.draw(f, area, look, theme);
    }
}
