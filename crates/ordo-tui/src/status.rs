//! 5 Status (spec 16.8, 17.3): the results of the probes, the obligations, and a detail of the
//! entry that is selected in the list that had the focus last. The rows are those of
//! `ordo status --probes`, from the same code; the human also sees what was not released.

use std::sync::Arc;

use ordo_exec::visible::field;
use ordo_model::record::GateResult;
use ordo_model::refresh::{
    HistoryError, Listed, ProbeAttempt, ProbeFacts, ProbeState, ResultFacts,
};
use ordo_operator::facts::{Reminders, RunList};
use ordo_operator::refresh::NOT_VERIFIED;
use ordo_operator::refresh::page::{Pages, age_text, ago_text};
use ordo_operator::view::Clock;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use serde_json::Value;

use crate::board::{Act, Board, Lines, Look, Tabbed};
use crate::choice::Choice;
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::obligations::ObligationList;
use crate::pane::{below, beside, row};
use crate::pipelines::told;
use crate::read::Probes;
use crate::theme::Theme;
use crate::token::{Mark, Token};

pub(crate) const PROBES: &str = "probes";
pub(crate) const OBLIGATIONS: &str = "obligations";
const DETAIL: &str = "detail";
const CHOICE: &str = "choice of probes";

/// From this width on the detail is next to the lists.
const WIDE: u16 = 140;

/// The least height of the detail below the lists, with its title.
const DETAIL_ROWS: u16 = 7;

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct StatusTab {
    items: Items,
    /// The run of each entry, by the entry's id.
    runs: Vec<(String, String)>,
    seen: Option<Arc<Probes>>,
    clock: Clock,
    pub(crate) obligations: ObligationList,
    /// The list that has the focus, or had it before the detail.
    last: Last,
    /// The choice of probes for a refresh, in the place of the detail.
    choice: Option<Choice>,
    /// What a choice is to open with, once the probes are read.
    wants: Option<Vec<String>>,
    /// Why it did not open.
    refused: Option<String>,
    /// Who or what held up a run of a refresh, by run.
    held: Vec<(String, String)>,
}

/// Which list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Last {
    /// The human chose none yet: the probes, or the obligations when there is no probe.
    #[default]
    Unset,
    Probes,
    Obligations,
}

const STATE: Column = Column {
    title: "state",
    width: Some(16),
};
const NAME: Column = Column {
    title: "probe value",
    width: Some(16),
};
const AGE: Column = Column {
    title: "age",
    width: Some(9),
};
const FRESH: &str = "fresh, or stale and why";

const BESIDE: [Column; 4] = [
    STATE,
    NAME,
    AGE,
    Column {
        title: FRESH,
        width: None,
    },
];

const STACKED: [Column; 5] = [
    STATE,
    NAME,
    AGE,
    Column {
        title: FRESH,
        width: Some(29),
    },
    Column {
        title: "gates",
        width: None,
    },
];

impl StatusTab {
    pub(crate) fn update(
        &mut self,
        probes: Option<&Arc<Probes>>,
        reminders: Option<&Reminders>,
        runs: &RunList,
        clock: &Clock,
    ) {
        self.obligations.update(reminders, runs, clock);
        self.clock = clock.clone();
        let Some(probes) = probes else {
            self.items.unread();
            return;
        };
        self.seen = Some(Arc::clone(probes));
        let none = matches!(&probes.read, Ok(p) if p.human.probes.is_empty());
        if self.last == Last::Unset {
            self.last = match none {
                true => Last::Obligations,
                false => Last::Probes,
            };
        }
        let held = runs.runs.iter().filter(|r| r.not_waited.is_some());
        let held = held.filter_map(|r| Some((r.run.clone(), clock.text(&r.why()?))));
        self.held = held.collect();
        self.fill(true);
        self.open_choice();
    }

    /// Opens the choice of probes, `names` or all of them, as soon as the probes are read.
    pub(crate) fn choose(&mut self, names: Vec<String>) {
        self.wants = Some(names);
        self.open_choice();
    }

    fn open_choice(&mut self) {
        let Some(read) = self.seen.as_ref().map(|s| s.read.as_ref()) else {
            return;
        };
        let Some(names) = self.wants.take() else {
            return;
        };
        let pages = match read {
            Ok(pages) => pages,
            Err(why) => return self.refused = Some(told(why)),
        };
        let mut choice = match Choice::new(pages, &names) {
            Ok(choice) => choice,
            Err(why) => return self.refused = Some(why),
        };
        let on = self.items.selected().filter(|_| names.is_empty());
        let of = |p: &&ProbeFacts| {
            let rest = on.and_then(|i| i.id.strip_prefix(&p.id));
            rest.is_some_and(|r| r.is_empty() || r.starts_with([' ', ':']))
        };
        let first = pages.human.probes.iter().find(of).map(|p| &p.id);
        if let Some(id) = first.or(names.first()) {
            choice.board.select(id);
        }
        self.choice = Some(choice);
    }

    /// Why the choice that was asked for did not open.
    pub(crate) fn refused(&mut self) -> Option<String> {
        self.refused.take()
    }

    /// The refresh of what was chosen began.
    pub(crate) fn chosen_runs(&mut self) {
        self.choice = None;
    }

    /// The rows and their details as they are now: an age grows between two readings.
    fn fill(&mut self, wide: bool) {
        let Some(seen) = self.seen.clone() else {
            return;
        };
        let Ok(pages) = &seen.read else {
            self.runs.clear();
            self.items.set(Vec::new());
            return;
        };
        let since = i64::try_from(seen.at.elapsed().as_secs()).unwrap_or(i64::MAX);
        let mut all = Vec::new();
        self.runs.clear();
        for p in &pages.human.probes {
            if let Some(why) = &p.values_error {
                all.push(no_values(p, why, wide));
            }
            for r in &p.results {
                let about = About {
                    pages,
                    probe: p,
                    result: r,
                    age: r.age_seconds.map(|s| s.saturating_add(since)),
                    clock: &self.clock,
                    held: &self.held,
                    wide,
                };
                let id = about.id();
                if let Some(run) = &r.newest.run {
                    self.runs.push((id.clone(), run.clone()));
                }
                all.push(Item {
                    id,
                    part: PROBES,
                    cells: about.cells(),
                    text: about.text(),
                });
            }
        }
        self.items.set(all);
        if let Some(choice) = &mut self.choice {
            choice.update(pages, since);
        }
    }

    fn on_probes(&self) -> bool {
        self.last != Last::Obligations
    }

    fn chosen(&mut self) -> &mut Items {
        match self.on_probes() {
            true => &mut self.items,
            false => &mut self.obligations.items,
        }
    }

    fn reads(&self) -> bool {
        match self.on_probes() {
            true => self.items.board.reads(),
            false => self.obligations.items.board.reads(),
        }
    }

    /// Gives the list `last` the focus, or its detail.
    fn focus(&mut self, last: Last, detail: bool) {
        if self.reads() {
            self.chosen().board.next_pane();
        }
        self.last = last;
        if detail {
            self.chosen().board.next_pane();
        }
    }

    fn title(&self, theme: Theme) -> String {
        let Some(seen) = &self.seen else {
            return "Probes: being read".to_owned();
        };
        let Ok(pages) = &seen.read else {
            return "Probes: CANNOT BE READ".to_owned();
        };
        let page = &pages.human;
        if page.probes.is_empty() {
            return "Probes: no probe is defined".to_owned();
        }
        let results = || page.probes.iter().flat_map(|p| &p.results);
        let mut parts = vec![format!("Probes: {}", page.probes.len())];
        match page.history_error {
            Some(_) => parts.push("ALL STALE".to_owned()),
            None => parts.push(format!("stale {}", results().filter(|r| r.stale).count())),
        }
        let failed = results().filter(|r| r.newest.state == Some(ProbeState::Failed));
        parts.push(format!("failed {}", failed.count()));
        let withheld = results().filter(|r| withheld(&r.newest));
        parts.push(format!("not released {}", withheld.count()));
        parts.join(&format!(" {} ", theme.dot()))
    }

    /// What holds for the whole page, above the panes.
    fn head(&self, f: &mut Frame, area: Rect, theme: Theme) -> Rect {
        let mut lines = vec![Line::styled(format!(" {NOT_VERIFIED}"), theme.dim())];
        let page = self.seen.as_ref().and_then(|s| s.read.as_ref().ok());
        let glyph = theme.glyph(Token::Integrity);
        if let Some(e) = page.and_then(|p| p.human.history_error.as_ref()) {
            let first = format!(" {glyph} REFRESH HISTORY UNREADABLE: {}", in_short(e));
            lines.push(Line::styled(first, theme.alarm()));
            let then = " Every result is stale until the file is moved aside and the probes are refreshed.";
            lines.push(Line::raw(then));
        }
        let unreadable = page.map_or(0, |p| p.human.unreadable_runs.len());
        if unreadable > 0 {
            let text = match unreadable {
                1 => "1 run cannot be read: 7 Health".to_owned(),
                n => format!("{n} runs cannot be read: 7 Health"),
            };
            lines.push(Line::styled(format!(" {glyph} {text}"), theme.alarm()));
        }
        let mut n = 0;
        for line in lines {
            f.render_widget(line, row(area, n));
            n += 1;
        }
        below(area, n)
    }

    fn draw_probes(&mut self, f: &mut Frame, area: Rect, wide: bool, theme: Theme) {
        let failed = self.seen.as_ref().and_then(|s| s.read.as_ref().err());
        let empty = match (&self.seen, failed) {
            (None, _) => "they are being read".to_owned(),
            (_, Some(why)) => told(why),
            _ => "A probe is a pipeline with kind = \"probe\" (docs/cli.md).".to_owned(),
        };
        let look = Look {
            title: self.title(theme),
            columns: if wide { &BESIDE } else { &STACKED },
            empty: &empty,
            entry: "",
        };
        let focused = self.on_probes() && !self.reads() && self.choice.is_none();
        self.items.board.draw_list(f, area, look, focused, theme);
    }
}

/// The file by its name, for the whole path is in 7 Health.
fn in_short(e: &HistoryError) -> String {
    let name = e.path.rsplit(['/', '\\']).next().unwrap_or(&e.path);
    let line = e.line.map(|n| format!(", line {n}")).unwrap_or_default();
    field(&format!("{name}{line}: {}", e.problem))
}

fn withheld(a: &ProbeAttempt) -> bool {
    !a.released && a.ended.is_some()
}

/// The state in the few words of a list; the detail has [`ProbeState::text`].
fn mark(state: Option<ProbeState>) -> Mark {
    let (token, word) = match state {
        Some(ProbeState::Succeeded) => (Token::Succeeded, "succeeded"),
        Some(ProbeState::Failed) => (Token::Failed, "failed"),
        Some(ProbeState::Cancelled) => (Token::Cancelled, "cancelled"),
        Some(ProbeState::Interrupted) => (Token::Interrupted, "interrupted"),
        Some(ProbeState::NotRun) => (Token::Rejected, "not run"),
        Some(ProbeState::Running) => (Token::Running, "running"),
        Some(ProbeState::Waiting) => (Token::Queued, "waiting"),
        Some(ProbeState::ClientDied) => (Token::Interrupted, "client died"),
        Some(ProbeState::ClientUnknown) => (Token::Interrupted, "client unknown"),
        Some(ProbeState::NotPrepared) => (Token::NeedsYou, "not prepared"),
        Some(ProbeState::NoRecord) => (Token::Integrity, "no record"),
        Some(ProbeState::Unreadable) => (Token::Integrity, "unreadable"),
        None => (Token::Rejected, "no attempt"),
    };
    Mark { token, word }
}

/// The row of a probe whose values cannot be found.
fn no_values(p: &ProbeFacts, why: &str, wide: bool) -> Item {
    let mark = Mark {
        token: Token::Integrity,
        word: "no values",
    };
    let mut detail = Detail::new(wide);
    detail.line(&[("probe", p.id.clone())]);
    detail.line(&[("values", format!("cannot be found: {why}"))]);
    let text = |t: &str| Cell::Text(t.to_owned());
    Item {
        id: format!("{}: its values", p.id),
        part: PROBES,
        cells: vec![
            Cell::Mark(mark),
            text(&p.id),
            text("-"),
            text("its values cannot be found"),
            text("-"),
        ],
        text: detail.0.0,
    }
}

/// Fields of the detail: one per line next to the lists, several below them.
struct Detail(Lines, bool);

impl Detail {
    fn new(wide: bool) -> Detail {
        Detail(Lines::default(), wide)
    }

    fn line(&mut self, fields: &[(&str, String)]) {
        if self.1 {
            for (name, value) in fields {
                self.0.add(name, value);
            }
            return;
        }
        let Some(((name, first), rest)) = fields.split_first() else {
            return;
        };
        let rest = rest.iter().map(|(n, v)| format!("   {} {v}", n.trim()));
        self.0
            .add(name, &(first.clone() + &rest.collect::<String>()));
    }
}

/// One result, and what its row and its detail need besides it.
struct About<'a> {
    pages: &'a Pages,
    probe: &'a ProbeFacts,
    result: &'a ResultFacts,
    age: Option<i64>,
    clock: &'a Clock,
    held: &'a [(String, String)],
    wide: bool,
}

impl About<'_> {
    fn id(&self) -> String {
        match &self.result.value {
            Some(value) => format!("{} {value}", self.probe.id),
            None => self.probe.id.clone(),
        }
    }

    fn wrong(&self, a: &ProbeAttempt) -> bool {
        let run = a.run.as_ref();
        run.is_some_and(|r| self.pages.mismatched.contains(r))
    }

    fn cells(&self) -> Vec<Cell> {
        let newest = &self.result.newest;
        let mut with = Vec::new();
        if withheld(newest) {
            with.push(Token::Withheld);
        }
        if self.wrong(newest) {
            with.push(Token::Integrity);
        }
        let stale = match self.result.stale {
            true => format!("STALE {}", self.why()),
            false => "fresh".to_owned(),
        };
        let age = self.age.map_or_else(|| "-".to_owned(), age_text);
        let text = [self.id(), age, stale, counted(newest)];
        let state = Cell::Marks(mark(newest.state), with);
        let text = text.into_iter().map(Cell::Text);
        std::iter::once(state).chain(text).collect()
    }

    fn why(&self) -> String {
        let why: Vec<_> = self.result.stale_because.iter().map(|w| w.text()).collect();
        why.join("; ")
    }

    fn text(&self) -> String {
        let (p, r) = (self.probe, self.result);
        let mut out = Detail::new(self.wide);
        let title = match &p.title {
            Some(title) => format!("{}: {title}", p.id),
            None => format!("{}: no longer defined", p.id),
        };
        let mut first = vec![("probe", title)];
        first.extend(p.stale_after.clone().map(|after| ("stale after", after)));
        out.line(&first);
        let listed = match r.listed {
            Listed::Yes => "yes",
            Listed::No => "no longer",
            Listed::Unknown => "only the command can tell",
        };
        let value = r.value.clone().unwrap_or_else(|| "-".to_owned());
        let mut found = vec![("value", value), ("listed", listed.to_owned())];
        let seen = r.last_seen.as_ref();
        found.extend(seen.map(|at| ("last seen", self.clock.time(at))));
        out.line(&found);
        self.attempt(&mut out, &r.newest, "");
        let stale = match r.stale {
            true => format!("yes: {}", self.why()),
            false => "no: fresh".to_owned(),
        };
        out.line(&[("stale", stale)]);
        self.values(&mut out, &r.newest, "");
        if let Some(previous) = &r.previous {
            out.0.0.push('\n');
            out.0.head("the attempt before it");
            self.attempt(&mut out, previous, "  ");
            self.values(&mut out, previous, "  ");
        }
        out.0.0
    }

    fn attempt(&self, out: &mut Detail, a: &ProbeAttempt, indent: &str) {
        let name = |n: &str| format!("{indent}{n}");
        let state = a.state.map_or("no attempt", ProbeState::text);
        let mut held = self.held.iter();
        let held = held.find(|(run, _)| Some(run) == a.run.as_ref());
        let reason = held.map(|(_, why)| why).or(a.reason.as_ref());
        let reason = reason.map(|r| format!(" ({r})"));
        let result = format!("{state}{}", reason.unwrap_or_default());
        let mut of = vec![(name("result"), result)];
        if a.ended.is_some() {
            let released = if a.released { "yes" } else { "no" };
            of.push((name("released"), released.to_owned()));
        }
        add(out, &of);
        let run = a.run.clone().map(|r| (name("run"), r));
        let refresh = a.refresh.clone().map(|r| (name("refresh"), r));
        add(out, &run.into_iter().chain(refresh).collect::<Vec<_>>());
        let started = a.started.as_ref().map(|at| {
            let ago = match indent {
                "" => self.age.map(age_text),
                _ => ago_text(at),
            };
            let ago = ago.map(|a| format!(" ({a} ago)")).unwrap_or_default();
            (name("started"), self.clock.time(at) + &ago)
        });
        let ended = a.ended.as_ref();
        let ended = ended.map(|at| (name("ended"), self.clock.time(at)));
        add(out, &started.into_iter().chain(ended).collect::<Vec<_>>());
    }

    fn values(&self, out: &mut Detail, a: &ProbeAttempt, indent: &str) {
        for g in &a.gates {
            let actual = match &g.actual {
                Some(Value::String(s)) => format!("actual {s}"),
                Some(v) => format!("actual {v}"),
                None => String::new(),
            };
            let of = format!("{}.{}", g.step, g.name);
            let text = format!("{of:<20} {:<7} {actual}", result(g.result));
            add(
                out,
                &[(format!("{indent}gate"), text.trim_end().to_owned())],
            );
        }
        for i in &a.infos {
            let text = format!("{}.{} = {}", i.step, i.name, i.value);
            add(out, &[(format!("{indent}info"), text)]);
        }
        if self.wrong(a) {
            let text = "a hash does not match what was released: see 7 Health";
            add(out, &[(format!("{indent}integrity"), text.to_owned())]);
        }
        if withheld(a) {
            let text = "not released: actual values and infos are withheld from the agent";
            add(out, &[(format!("{indent}withheld"), text.to_owned())]);
        }
    }
}

fn add(out: &mut Detail, fields: &[(String, String)]) {
    let fields: Vec<_> = fields
        .iter()
        .map(|(n, v)| (n.as_str(), v.clone()))
        .collect();
    out.line(&fields);
}

fn result(r: GateResult) -> &'static str {
    match r {
        GateResult::Pass => "pass",
        GateResult::Fail => "FAIL",
        GateResult::Waived => "waived",
    }
}

/// `1 FAIL 1 pass`.
fn counted(a: &ProbeAttempt) -> String {
    let all = [GateResult::Fail, GateResult::Waived, GateResult::Pass];
    let all = all.into_iter().filter_map(|r| {
        let n = a.gates.iter().filter(|g| g.result == r).count();
        (n > 0).then(|| format!("{n} {}", result(r)))
    });
    let all: Vec<_> = all.collect();
    match all.is_empty() {
        true => "-".to_owned(),
        false => all.join(" "),
    }
}

/// The heights of the two lists above the detail, each with its title: what its rows need, at
/// most a third, and less when the detail would have too little.
fn heights(height: u16, probes: usize, obligations: usize) -> (u16, u16) {
    let most = (height / 3).min(height.saturating_sub(DETAIL_ROWS) / 2);
    let need = |rows: usize| u16::try_from(rows + 2).unwrap_or(u16::MAX).max(3).min(most);
    (need(probes), need(obligations))
}

impl Tabbed for StatusTab {
    fn board(&mut self) -> &mut Board {
        let own = self.on_probes();
        match &mut self.choice {
            Some(choice) => &mut choice.board,
            None if own => &mut self.items.board,
            None => &mut self.obligations.items.board,
        }
    }

    fn pane(&self) -> &'static str {
        match self.last {
            _ if self.choice.is_some() => CHOICE,
            _ if self.reads() => DETAIL,
            Last::Obligations => OBLIGATIONS,
            Last::Unset | Last::Probes => PROBES,
        }
    }

    fn show_pane(&mut self, name: &'static str) {
        self.choice = None;
        match name {
            PROBES => self.focus(Last::Probes, false),
            OBLIGATIONS => self.focus(Last::Obligations, false),
            _ => {}
        }
    }

    fn next_pane(&mut self, back: bool) {
        if self.choice.is_some() {
            return;
        }
        let (last, detail) = match (self.pane(), back) {
            (PROBES, false) => (Last::Obligations, false),
            (OBLIGATIONS, false) => (Last::Obligations, true),
            (PROBES, true) => (Last::Probes, true),
            (DETAIL, true) => (Last::Obligations, false),
            _ => (Last::Probes, false),
        };
        self.focus(last, detail);
    }

    fn leave(&mut self) -> bool {
        let Some(choice) = &mut self.choice else {
            return false;
        };
        match choice.board.list.filtered() {
            "" => self.choice = None,
            _ => choice.board.filter(""),
        }
        true
    }

    fn enter(&self) -> Option<Act> {
        if let Some(choice) = &self.choice {
            let chosen = choice.chosen();
            return Some(match chosen.is_empty() {
                true => Act::Say("no probe is chosen".to_owned()),
                false => Act::Refresh(chosen),
            });
        }
        if !self.on_probes() {
            return None;
        }
        let id = &self.items.selected()?.id;
        let run = self.runs.iter().find(|(i, _)| i == id);
        Some(run.map_or_else(
            || Act::Say("there is no run of it".to_owned()),
            |(_, run)| Act::Record(run.clone(), None),
        ))
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        if let Some(choice) = &mut self.choice {
            match key {
                ' ' => choice.toggle(),
                'a' => choice.all_or_none(),
                _ => return None,
            }
            return Some(None);
        }
        if key == 'r' {
            self.choose(Vec::new());
            return Some(self.refused().map(Act::Say));
        }
        if !self.on_probes() {
            return self.obligations.key(key);
        }
        if key != 'J' {
            return None;
        }
        let pages = self.seen.as_ref()?.read.as_ref().ok()?;
        let json = serde_json::to_value(&pages.agent).unwrap_or_default();
        let title = "ordo status --probes --json (what the agent sees)".to_owned();
        Some(Some(Act::Read(title, json.to_string())))
    }

    /// Only an obligation is named by a command.
    fn select(&mut self, id: &str) -> bool {
        self.choice = None;
        self.focus(Last::Obligations, false);
        self.obligations.select(id)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let wide = area.width >= WIDE;
        self.fill(wide);
        self.obligations.items.describe();
        let area = self.head(f, area, theme);
        let rows = (self.items.board.list.len(), self.obligations.len());
        let (lists, detail, first) = if wide {
            let (left, right) = beside(f, area, 56, theme);
            let under = u16::try_from(rows.1 + 2).unwrap_or(u16::MAX);
            let under = under.clamp(5, (left.height / 2).max(5));
            (left, right, left.height.saturating_sub(under))
        } else {
            let (probes, obligations) = heights(area.height, rows.0, rows.1);
            let lists = Rect {
                height: probes + obligations,
                ..area
            };
            (lists, below(area, probes + obligations), probes)
        };
        let above = Rect {
            height: first.min(lists.height),
            ..lists
        };
        self.draw_probes(f, above, wide, theme);
        let (own, reads) = (self.on_probes(), self.reads());
        let chooses = self.choice.is_some();
        self.obligations
            .draw(f, below(lists, first), !own && !reads && !chooses, theme);
        if let Some(choice) = &mut self.choice {
            choice.draw(f, detail, theme);
            return;
        }
        let entry = if own { "" } else { "Obligation:" };
        let board = &mut self.chosen().board;
        board.draw_detail(f, detail, entry, reads, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_detail_keeps_seven_rows_and_a_list_has_at_most_a_third() {
        for height in 21..60 {
            let (a, b) = heights(height, 50, 50);
            assert!(a <= height / 3 && b <= height / 3, "{height}: {a} {b}");
            assert!(height - a - b >= DETAIL_ROWS, "{height}: {a} {b}");
        }
        assert_eq!(heights(30, 2, 0), (4, 3), "no more than the rows need");
        assert_eq!(heights(8, 9, 9), (0, 0), "nothing below zero");
    }

    #[test]
    fn a_state_has_few_enough_letters_for_its_column() {
        let all = [
            ProbeState::ClientUnknown,
            ProbeState::NotPrepared,
            ProbeState::Unreadable,
        ];
        for state in all.map(Some).into_iter().chain([None]) {
            assert!(mark(state).word.len() + 2 <= 16, "{state:?}");
        }
    }
}
