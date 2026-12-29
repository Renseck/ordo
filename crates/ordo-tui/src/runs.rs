//! 3 Runs (spec 17.3): every run and queue entry, what the agent sees of the selected one, its
//! steps, and the stored output of a step while it is written.

use std::collections::BTreeSet;
use std::sync::Arc;

use clap::ArgMatches;
use ordo_exec::visible::field;
use ordo_model::facts::{Runs, SCHEMA};
use ordo_model::record::RunState;
use ordo_operator::QueueState;
use ordo_operator::facts::{QueueEntry, RunSummary, Stream};
use ordo_operator::human::Phase;
use ordo_operator::supervisor::FlowView;
use ordo_operator::view::{Clock, View};
use ordo_operator::watched::{AgentSees, StepLine, Watch, Watched};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, LineFor, Lines, Tabbed};
use crate::list::{Cell, Column, Move, Row};
use crate::pane::{beside, pane, stacked};
use crate::read::Snapshot;
use crate::record;
use crate::text::Text;
use crate::theme::Theme;
use crate::token::{Mark, Token};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    List,
    Sees,
    Log,
}

/// The flow of this console that a run belongs to.
struct Flow {
    id: u64,
    live: bool,
    /// It waits for its turn in a refresh.
    waits: bool,
    /// It recorded the command of a refresh that the human did not answer yet.
    open: bool,
    phase: Phase,
}

/// The tab as the human left it.
pub(crate) struct RunsTab {
    board: Board,
    focus: Focus,
    want: Option<RunState>,
    limit: usize,
    seen: Arc<Snapshot>,
    flows: Vec<(String, Flow)>,
    /// How many runs the state filter lets through.
    fit: usize,
    clock: Clock,
    /// What is read of the selected run.
    step: Option<u32>,
    stream: Stream,
    raw: bool,
    tail: Option<usize>,
    /// Whether the first output that is shown stays at its end.
    follow: bool,
    log: Text,
    /// What `log` is of: another run, step, stream or form begins at its own place.
    log_of: Option<(Watch, Option<u32>)>,
    sees: Text,
    sees_of: Option<String>,
}

impl RunsTab {
    pub(crate) fn new(view: &View) -> RunsTab {
        RunsTab {
            board: Board::default(),
            focus: Focus::List,
            want: view.runs_state,
            limit: view.runs_limit,
            seen: Arc::default(),
            flows: Vec::new(),
            fit: 0,
            clock: Clock::default(),
            step: None,
            stream: record::opens(view),
            raw: view.log_raw,
            tail: Some(view.log_tail),
            follow: view.log_follow,
            log: Text::default(),
            log_of: None,
            sees: Text::default(),
            sees_of: None,
        }
    }

    /// Takes over what the human changed in the settings, and nothing else: the keys of the tab
    /// may have changed the rest.
    pub(crate) fn changed(&mut self, was: &View, now: &View) {
        if was.runs_state != now.runs_state {
            self.want = now.runs_state;
        }
        if was.runs_limit != now.runs_limit {
            self.limit = now.runs_limit;
        }
        if was.log_stream != now.log_stream {
            self.stream = record::opens(now);
        }
        if was.log_raw != now.log_raw {
            self.raw = now.log_raw;
        }
        if was.log_tail != now.log_tail {
            self.tail = Some(now.log_tail);
        }
        if was.log_follow != now.log_follow {
            self.follow = now.log_follow;
            self.log.follow(now.log_follow);
        }
    }
}

const COLUMNS: [Column; 6] = [
    Column {
        title: "state",
        width: Some(16),
    },
    Column {
        title: "run or entry",
        width: Some(27),
    },
    Column {
        title: "title",
        width: None,
    },
    Column {
        title: "step, next or reason",
        width: Some(34),
    },
    Column {
        title: "exit",
        width: Some(5),
    },
    Column {
        title: "agent sees",
        width: Some(11),
    },
];

/// The part of an id that says when it was made; a run and an entry compare by it.
fn made(id: &str) -> &str {
    id.get(2..).unwrap_or(id)
}

impl RunsTab {
    pub(crate) fn update(
        &mut self,
        seen: &Arc<Snapshot>,
        flows: &[FlowView],
        clock: &Clock,
        theme: Theme,
    ) {
        self.clock = clock.clone();
        self.seen = Arc::clone(seen);
        let ended = |run: &str| seen.runs.runs.iter().any(|r| r.run == run && r.ended);
        let flow = |f: &FlowView, run: &String| {
            let (live, turn) = (f.ended.is_none(), f.run.as_ref() == Some(run));
            let later = live && !turn && !ended(run);
            let approved = f.runs.contains(run);
            let flow = Flow {
                id: f.id,
                live: live && turn,
                waits: later && approved,
                open: later && !approved,
                phase: f.phase.clone(),
            };
            (run.clone(), flow)
        };
        let of = |f: &FlowView| {
            let all: BTreeSet<_> = f.run.iter().chain(&f.runs).chain(&f.made).collect();
            let all = all.into_iter().map(|run| flow(f, run));
            all.collect::<Vec<_>>()
        };
        self.flows = flows.iter().flat_map(of).collect();
        let rows = self.rows();
        self.board.list.set(rows);
        self.show_sees(theme);
        self.show_log();
    }

    fn rows(&mut self) -> Vec<Row> {
        let seen = Arc::clone(&self.seen);
        let want = |state| self.want.is_none_or(|w| w == state);
        let fit: Vec<_> = seen.runs.runs.iter().filter(|r| want(r.state)).collect();
        self.fit = fit.len();
        let shown = &fit[..self.limit.min(fit.len())];
        // Entries that never became a run stand between the runs of their time.
        let oldest = shown.last().filter(|_| shown.len() < fit.len());
        let oldest = oldest.map_or("", |r| made(&r.run));
        let entries = seen.queue.iter().flatten();
        let entries = entries.filter(|e| e.run == Ok(None) && made(&e.id) >= oldest);
        let entries = entries.filter(|e| want(entry_state(e)));
        let mut rows: Vec<Row> = shown.iter().map(|r| self.run_row(r)).collect();
        rows.extend(entries.map(|e| entry_row(e)));
        rows.sort_by(|a, b| made(&b.id).cmp(made(&a.id)));
        let bad = seen.runs.unreadable.iter().filter(|_| self.want.is_none());
        let bad = bad.map(|u| {
            let id = u.run.clone().unwrap_or_else(|| "(runs directory)".into());
            row(
                Mark {
                    token: Token::Integrity,
                    word: "unreadable",
                },
                [&id, &u.detail, "", "", ""],
            )
        });
        rows.extend(bad);
        rows
    }

    fn run_row(&self, r: &RunSummary) -> Row {
        let flow = self.flow(&r.run).filter(|f| f.live);
        let step = flow.and_then(|f| match &f.phase {
            Phase::Step { id, .. } => Some(format!("step {id}")),
            Phase::Repair => Some("is repaired".to_owned()),
            _ => None,
        });
        let waits = self.flow(&r.run).filter(|f| f.waits);
        let step = step.or_else(|| waits.map(|_| "waits for its turn".to_owned()));
        let blocked = r.blocked.as_ref().map(|b| self.clock.text(b));
        let at = blocked.or_else(|| r.next.clone()).or(step);
        let at = at
            .or_else(|| r.why().map(|w| self.clock.text(&w)))
            .unwrap_or_default();
        let exit = r.exit.map(|e| e.code().to_string()).unwrap_or_default();
        let sees = match (r.release_mismatch, r.withheld, r.released) {
            (true, ..) => "MISMATCH",
            (_, true, _) => "withheld",
            (_, _, true) => "released",
            _ => "all",
        };
        row(Mark::from(r.state), [&r.run, &r.title, &at, &exit, sees])
    }

    fn flow(&self, run: &str) -> Option<&Flow> {
        let mut all = self.flows.iter().rev();
        all.find(|(r, _)| r == run).map(|(_, f)| f)
    }

    pub(crate) fn selected(&self) -> Option<String> {
        self.board.list.selected().map(str::to_owned)
    }

    /// What is to be read from disk for the selected run.
    pub(crate) fn watch(&self) -> Option<Watch> {
        Some(Watch {
            id: self.selected()?,
            step: self.step,
            stream: self.stream,
            raw: self.raw,
            tail: self.tail,
        })
    }

    /// The last reading, when it is of the selected run.
    fn watched(&self) -> Option<&Watched> {
        let watched = self.seen.watched.as_deref()?;
        (Some(watched.watch.id.as_str()) == self.board.list.selected()).then_some(watched)
    }

    fn show_sees(&mut self, theme: Theme) {
        let text = match self.watched() {
            Some(w) => describe(w, theme),
            None => String::new(),
        };
        let of = self.selected();
        if self.sees_of != of {
            self.sees = Text::default();
            self.sees_of = of;
            // The step was chosen for the run before.
            self.step = None;
        }
        self.sees.set(&text);
    }

    fn show_log(&mut self) {
        let Some(w) = self.watched() else {
            if self.log_of.take().is_some() {
                self.follow = self.log.follows();
                self.log = Text::default();
            }
            return;
        };
        let of = Some((w.watch.clone(), w.step));
        let mut text = String::new();
        for e in &w.errors {
            text.push_str(&format!("CANNOT BE READ: {}\n", field(e)));
        }
        for n in &w.notes {
            text.push_str(&format!("-- {} --\n", field(n)));
        }
        if w.omitted > 0 {
            text.push_str(&format!("-- {} earlier lines omitted --\n", w.omitted));
        }
        text.push_str(&w.output);
        if self.log_of != of {
            let follow = match self.log_of {
                Some(_) => self.log.follows(),
                None => self.follow,
            };
            self.log = Text::default();
            self.log.follow(follow);
            self.log_of = of;
        }
        self.log.set(&text);
    }

    /// The next or the previous step in the log pane.
    fn go_step(&mut self, by: i64) {
        let Some(w) = self.watched() else {
            return;
        };
        let at = w.steps.iter().position(|s| Some(s.n) == w.step);
        let to = at.and_then(|at| usize::try_from(i64::try_from(at).ok()? + by).ok());
        if let Some(step) = to.and_then(|to| w.steps.get(to)) {
            self.step = Some(step.n);
        }
    }

    /// `ordo runs --json` with the filter and the limit of the list.
    fn json(&self) -> String {
        let runs = self.seen.runs.runs.iter();
        let runs = runs.filter(|r| self.want.is_none_or(|w| w == r.state));
        let facts = Runs {
            schema: SCHEMA,
            runs: runs.take(self.limit).map(|r| r.row()).collect(),
            unreadable: Vec::new(),
        };
        serde_json::to_string(&facts).unwrap_or_default()
    }

    /// The live flow of the selected run, or why there is none.
    fn live(&self) -> Option<Result<&Flow, String>> {
        let run = self.selected()?;
        Some(match self.flow(&run) {
            Some(f) if f.live => Ok(f),
            Some(f) if f.waits => Err(format!(
                "{run} waits for its turn in a refresh; m shows the refresh"
            )),
            Some(f) if f.open => Err(format!(
                "{run} is of a refresh that is not answered yet; m shows it"
            )),
            Some(_) => Err(format!("{run} has ended; there is nothing to cancel")),
            None if run.starts_with("s-") => Err(format!("{run} has no run yet")),
            None => Err(format!("{run} does not run in this console")),
        })
    }

    fn log_title(&self, theme: Theme) -> String {
        let dot = theme.dot();
        let stream = record::stream(self.stream);
        let form = if self.raw { "raw" } else { "text" };
        let tail = match self.tail {
            Some(n) => format!("last {n}"),
            None => "all lines".to_owned(),
        };
        let follow = if self.log.follows() {
            "follows"
        } else {
            "still"
        };
        let step = self.watched().and_then(|w| {
            let step = w.steps.iter().find(|s| Some(s.n) == w.step)?;
            Some(format!("step {} {}", step.n, step.id))
        });
        let step = step.unwrap_or_else(|| "no step".to_owned());
        format!("{step} {dot} {stream} {dot} {form} {dot} {tail} {dot} {follow}")
    }
}

impl Tabbed for RunsTab {
    fn board(&mut self) -> &mut Board {
        &mut self.board
    }

    fn pane(&self) -> &'static str {
        match self.focus {
            Focus::List => "",
            Focus::Sees => "agent sees",
            Focus::Log => "log pane",
        }
    }

    fn show_pane(&mut self, name: &str) {
        self.focus = match name {
            "agent sees" => Focus::Sees,
            "log pane" => Focus::Log,
            _ => Focus::List,
        };
    }

    fn go(&mut self, to: Move) {
        match self.focus {
            Focus::List => self.board.go(to),
            Focus::Sees => self.sees.go(to),
            Focus::Log => self.log.go(to),
        }
    }

    fn next_pane(&mut self, back: bool) {
        self.focus = match (self.focus, back) {
            (Focus::List, false) | (Focus::Log, true) => Focus::Sees,
            (Focus::Sees, false) | (Focus::List, true) => Focus::Log,
            (Focus::Log, false) | (Focus::Sees, true) => Focus::List,
        };
    }

    fn enter(&self) -> Option<Act> {
        let id = self.selected()?;
        Some(match id.starts_with("s-") {
            true => Act::Entry(id),
            false => Act::Record(id, None),
        })
    }

    fn cancel(&self) -> Option<Act> {
        let flow = self.live()?.ok()?;
        Some(match flow.phase {
            Phase::Blackout => Act::Window(flow.id),
            _ => Act::Cancel(flow.id),
        })
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        let log = self.focus == Focus::Log;
        let act = match key {
            'c' => match self.live()? {
                Ok(_) => self.cancel(),
                Err(why) => Some(Act::Say(why)),
            },
            'n' | 'p' if log => {
                self.go_step(if key == 'n' { 1 } else { -1 });
                None
            }
            'o' if log => {
                self.stream = record::next(self.stream);
                None
            }
            'R' if log => {
                self.raw = !self.raw;
                None
            }
            'F' if log => {
                self.log.follow(!self.log.follows());
                None
            }
            't' if log => Some(Act::Ask(LineFor::Tail)),
            'J' if self.focus == Focus::Sees => {
                let sees = self.watched()?.agent.as_ref().ok()?;
                let json = serde_json::to_string(&sees.facts).unwrap_or_default();
                Some(Act::Read("ordo wait --json".to_owned(), json))
            }
            _ if self.focus != Focus::List => return None,
            'J' => Some(Act::Read("ordo runs --json".to_owned(), self.json())),
            's' => Some(Act::Ask(LineFor::State)),
            'l' => Some(Act::Ask(LineFor::Limit)),
            'A' => self.selected().map(|id| match id.starts_with("s-") {
                true => Act::Entry(id),
                false => Act::Record(id, Some(true)),
            }),
            'f' => Some(match self.live()? {
                Ok(f) if matches!(f.phase, Phase::Terminal { .. }) => Act::Terminal(f.id),
                Ok(_) => Act::Say("no step of it waits for the terminal".to_owned()),
                Err(why) => Act::Say(why),
            }),
            'm' => self.selected().map(|run| match self.flow(&run) {
                Some(f) => Act::Watch(f.id, false),
                None => Act::Say(format!(
                    "{run} did not run in this console; the messages of a run are not kept"
                )),
            }),
            _ => return None,
        };
        Some(act)
    }

    fn select(&mut self, id: &str) -> bool {
        let runs = &self.seen.runs.runs;
        let known = |r: &Arc<RunSummary>| r.run == id || r.submission.as_deref() == Some(id);
        let at = runs.iter().position(known);
        let run = at.map(|at| runs[at].run.clone());
        // Neither the filter nor the limit hides what was asked for.
        self.want = None;
        self.limit = self.limit.max(at.map_or(0, |at| at + 1));
        let rows = self.rows();
        self.board.list.set(rows);
        self.focus = Focus::List;
        self.board.select(run.as_deref().unwrap_or(id))
    }

    fn typed(&mut self, what: LineFor, text: &str) -> Result<(), String> {
        let text = text.trim();
        let number = || {
            let n: Option<usize> = text.parse().ok();
            n.filter(|n| *n > 0)
                .ok_or_else(|| format!("{text:?} is not a number above 0"))
        };
        let all = text.is_empty() || text == "all";
        match what {
            LineFor::Filter => self.board.filter(text),
            LineFor::State if all => self.want = None,
            LineFor::State => {
                let state = RunState::ALL.into_iter().find(|s| s.as_str() == text);
                let names = || RunState::ALL.map(RunState::as_str).join(", ");
                let state = state.ok_or_else(|| format!("{text:?}: all, {}", names()))?;
                self.want = Some(state);
            }
            LineFor::Limit => self.limit = number()?,
            LineFor::Tail if all => self.tail = None,
            LineFor::Tail => self.tail = Some(number()?),
            LineFor::Path | LineFor::Number | LineFor::Project => {}
        }
        Ok(())
    }

    fn given(&mut self, args: &ArgMatches) -> Result<Option<Act>, String> {
        let text = |name: &str| args.try_get_one::<String>(name).ok().flatten().cloned();
        let count = |name: &str| args.try_get_one::<usize>(name).ok().flatten().copied();
        if let Some(state) = text("state") {
            self.typed(LineFor::State, &state)?;
        }
        if let Some(limit) = count("limit") {
            self.limit = limit;
        }
        if let Some(stream) = text("stream") {
            self.stream = match stream.as_str() {
                "out" => Stream::Out,
                "err" => Stream::Err,
                "merged" => Stream::Merged,
                other => return Err(format!("--stream {other}: out, err or merged")),
            };
            // `ordo log` shows all of it unless it is told how much.
            self.tail = count("tail");
            self.raw = args.try_get_one::<bool>("raw").ok().flatten() == Some(&true);
        }
        if let Some(step) = args.try_get_one::<u32>("step").ok().flatten() {
            self.step = Some(*step);
            self.sees_of = self.selected();
        }
        Ok(None)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let dot = theme.dot();
        let mut title = format!(
            "Runs: {} of {} {dot} state {} {dot} limit {}",
            self.limit.min(self.fit),
            self.fit,
            self.want.map_or("all", RunState::as_str),
            self.limit
        );
        let filter = self.board.list.filtered();
        if !filter.is_empty() {
            title.push_str(&format!(" {dot} filter: {}", field(filter)));
        }
        let (above, under) = stacked(area, self.board.list.len() + 2);
        let above = pane(f, above, &title, self.focus == Focus::List, theme);
        let empty = "there is no run in this state dir yet";
        self.board.list.draw(f, above, &COLUMNS, empty, theme);
        let (left, right) = beside(f, under, 42, theme);
        let sees = pane(f, left, "Agent sees", self.focus == Focus::Sees, theme);
        self.sees.draw(f, sees, theme);
        let title = self.log_title(theme);
        let log = pane(f, right, &title, self.focus == Focus::Log, theme);
        self.log.draw(f, log, theme);
    }
}

fn row(mark: Mark, text: [&str; 5]) -> Row {
    let mut cells = vec![Cell::Mark(mark)];
    cells.extend(text.map(|t| Cell::Text(t.to_owned())));
    Row {
        id: text[0].to_owned(),
        cells,
    }
}

/// The state `ordo wait` gives an entry without a run.
fn entry_state(e: &QueueEntry) -> RunState {
    match e.state {
        QueueState::Withdrawn => RunState::Withdrawn,
        QueueState::Taken => RunState::AwaitingStart,
        _ => RunState::Queued,
    }
}

fn entry_row(e: &QueueEntry) -> Row {
    let state = entry_state(e);
    let (next, exit) = match state {
        RunState::Withdrawn => ("", "5"),
        _ => ("start", ""),
    };
    let title = crate::queue::heading(e).1;
    row(Mark::from(state), [&e.id, &title, next, exit, ""])
}

fn describe(w: &Watched, theme: Theme) -> String {
    let mut out = Lines::default();
    for warning in &w.warnings {
        out.add("WARNING", warning);
    }
    match &w.agent {
        Ok(sees) => agent(&mut out, sees),
        Err(why) => out.add("CANNOT READ", why),
    }
    if !w.steps.is_empty() {
        out.head("steps");
    }
    for s in &w.steps {
        out.0.push_str(&step(s, w.step == Some(s.n), theme));
    }
    out.0
}

fn step(s: &StepLine, shown: bool, theme: Theme) -> String {
    let mark = s.outcome.map(Mark::from).unwrap_or(Mark {
        token: Token::Running,
        word: "running",
    });
    let rc = s.rc.map(|rc| format!(" rc {rc}")).unwrap_or_default();
    let why = s.reason.as_ref().map(|r| format!(" ({})", field(r)));
    format!(
        "{} {} {}{}: {} {}{rc}{}\n",
        if shown { ">" } else { " " },
        s.n,
        field(&s.id),
        if s.finally { " (finally)" } else { "" },
        theme.glyph(mark.token),
        mark.word,
        why.unwrap_or_default()
    )
}

/// Every field of the JSON, and the exit code.
fn agent(out: &mut Lines, sees: &AgentSees) {
    let o = &sees.facts;
    let none = |t: &Option<String>| t.clone().unwrap_or_else(|| "-".to_owned());
    let yes = |b: bool| if b { "yes" } else { "no" };
    out.add("id", &o.id);
    out.add("run", &none(&o.run));
    out.add("state", o.state.as_str());
    out.add("outcome", &none(&o.outcome));
    let failed = o.failed_gates.join(", ");
    out.add(
        "failed gates",
        if failed.is_empty() { "-" } else { &failed },
    );
    out.add("released", yes(o.released));
    out.add("next", &o.next);
    out.add("note", &none(&o.note));
    if let Some(r) = &o.of_run {
        out.add("reason", &none(&r.reason));
        out.add("mismatch", yes(r.release_mismatch));
        out.add("recovered by", &none(&r.recovered_by));
    }
    let exit = |e: Option<ordo_operator::Exit>| match e {
        Some(e) => format!("exits {} now", e.code()),
        None => "keeps waiting".to_owned(),
    };
    out.add("wait", &exit(sees.exit));
    out.add("wait released", &exit(sees.exit_released));
    out.0
        .push_str("a snapshot: wait --timeout (exit 6) does not apply\n");
}
