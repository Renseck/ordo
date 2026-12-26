//! 1 Needs you (spec 17.3): everything that waits for the human, and what else holds a run up.

use ordo_model::record::RunState;
use ordo_operator::facts::{RunList, RunSummary};
use ordo_operator::human::{Kind, Phase};
use ordo_operator::supervisor::{About, Asked, FlowKind, FlowView, Supervisor};
use ordo_operator::view::Clock;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, Lines, Look, Tabbed, outcome};
use crate::list::{Cell, Column, Row};
use crate::read::Snapshot;
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// Why an item is here, and so what its keys do.
enum What {
    /// A flow's question.
    Asks(u64),
    /// A flow before its first question, or while a choices command runs.
    Works(u64),
    /// A tty step that waits for the terminal.
    Terminal(u64),
    Offer,
    /// A recovery that could not be prepared.
    Refused,
    /// The interrupted runs could not all be read.
    Unread,
    /// A run that waits for locks, or for the end of a blackout window.
    Blocked {
        flow: Option<u64>,
        window: bool,
    },
    Unrepaired,
    Unreleased,
    /// The runs of probes that were not released, all in one line.
    Probes,
}

struct Item {
    id: String,
    mark: Mark,
    /// Its run or entry.
    name: String,
    title: String,
    detail: String,
    what: What,
}

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct NeedsTab {
    board: Board,
    /// The last one stands for `probes`, when there are any.
    items: Vec<Item>,
    /// The unreleased runs of probes, and whether they are listed under their line.
    probes: Vec<Item>,
    open: bool,
    /// How many of them wait for an answer.
    waiting: usize,
    /// What belongs to no run (D142), for `m`.
    messages: String,
}

const COLUMNS: [Column; 3] = [
    Column {
        title: "what",
        width: Some(26),
    },
    Column {
        title: "run or entry",
        width: Some(28),
    },
    Column {
        title: "title or reason",
        width: None,
    },
];

impl NeedsTab {
    pub(crate) fn update(
        &mut self,
        supervisor: &Supervisor,
        flows: &[FlowView],
        asked: &[Asked],
        seen: &Snapshot,
        clock: &Clock,
    ) {
        (self.items, self.probes) = items(supervisor, flows, asked, &seen.runs);
        if !self.probes.is_empty() {
            self.items.push(of_probes(self.probes.len()));
        }
        for i in &mut self.items {
            if matches!(i.what, What::Blocked { .. }) {
                i.title = clock.text(&i.title);
                i.detail = i
                    .detail
                    .split('\n')
                    .map(|l| clock.text(l))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        self.waiting = seen.waiting(supervisor);
        self.messages = messages(supervisor, flows, seen);
        self.list();
    }

    /// Shows or hides the runs of probes.
    pub(crate) fn fold(&mut self) {
        self.open = !self.open;
        self.list();
    }

    fn shown(&self) -> impl Iterator<Item = &Item> {
        let probes = self.probes.iter().filter(|_| self.open);
        self.items.iter().chain(probes)
    }

    fn list(&mut self) {
        let row = |i: &Item| Row {
            id: i.id.clone(),
            cells: vec![
                Cell::Mark(i.mark),
                Cell::Text(i.name.clone()),
                Cell::Text(i.title.clone()),
            ],
        };
        let rows = self.shown().map(row).collect();
        self.board.list.set(rows);
        let (of, detail) = match self.selected() {
            Some(i) => (Some(i.id.clone()), i.detail.clone()),
            None => (None, String::new()),
        };
        self.board.describe(of.as_deref(), &detail);
    }

    fn selected(&self) -> Option<&Item> {
        let id = self.board.list.selected()?;
        self.shown().find(|i| i.id == id)
    }

    fn count(&self, is: impl Fn(&What) -> bool) -> usize {
        self.items.iter().filter(|i| is(&i.what)).count()
    }

    fn answer(&self) -> Option<Act> {
        let i = self.selected()?;
        Some(match i.what {
            What::Asks(flow) => Act::Watch(flow, true),
            What::Works(flow) => Act::Watch(flow, true),
            What::Terminal(flow) => Act::Terminal(flow),
            What::Offer | What::Refused => Act::Offer(i.name.clone()),
            What::Unread => Act::Look,
            What::Blocked {
                flow: Some(flow),
                window: true,
            } => Act::Window(flow),
            What::Blocked { .. } => Act::Say(format!(
                "{} waits for locks; there is nothing to answer",
                i.name
            )),
            What::Unrepaired => Act::Say(i.detail.clone()),
            What::Unreleased => Act::Release(i.name.clone()),
            What::Probes => Act::Probes,
        })
    }

    /// The run of the selected item, for the keys that want one.
    fn run(&self, want: impl Fn(String) -> Act) -> Option<Act> {
        let i = self.selected()?;
        if i.name.starts_with("r-") {
            return Some(want(i.name.clone()));
        }
        if matches!(i.what, What::Probes) {
            return Some(Act::Say(
                "these are several runs; Enter lists them".to_owned(),
            ));
        }
        Some(Act::Say(format!("{} has no run yet", i.name)))
    }
}

impl Tabbed for NeedsTab {
    fn board(&mut self) -> &mut Board {
        &mut self.board
    }

    fn enter(&self) -> Option<Act> {
        let i = self.selected()?;
        Some(match i.what {
            What::Asks(flow) | What::Works(flow) | What::Terminal(flow) => Act::Watch(flow, false),
            What::Blocked {
                flow: Some(flow), ..
            } => Act::Watch(flow, false),
            What::Blocked { .. } | What::Unrepaired => Act::Run(i.name.clone()),
            What::Unreleased => Act::Record(i.name.clone(), None),
            What::Offer | What::Refused | What::Unread | What::Probes => return self.answer(),
        })
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        Some(match key {
            'a' => self.answer(),
            'r' => self.run(Act::Release),
            'g' => self.run(Act::Run),
            'f' => self.selected().map(|i| match i.what {
                What::Terminal(flow) => Act::Terminal(flow),
                _ => Act::Say("no step of it waits for the terminal".to_owned()),
            }),
            'm' => {
                let title = "messages of this console".to_owned();
                Some(Act::Read(title, self.messages.clone()))
            }
            _ => return None,
        })
    }

    fn select(&mut self, run: &str) -> bool {
        let is = |i: &&Item| i.name == run;
        // Asked for by its id, a run of a probe is shown.
        if !self.open && self.probes.iter().any(|i| is(&i)) {
            self.fold();
        }
        let id = self.shown().find(is).map(|i| i.id.clone());
        id.is_some_and(|id| self.board.select(&id))
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let dot = theme.dot();
        let blocked = self.count(|w| matches!(w, What::Blocked { .. }));
        let release = self.count(|w| matches!(w, What::Unreleased)) + self.probes.len();
        let title = format!(
            "Needs you: to answer {} {dot} blocked {blocked} {dot} not released {release}",
            self.waiting
        );
        let look = Look {
            title,
            columns: &COLUMNS,
            empty: "nothing needs you; m shows the messages of this console",
            entry: "Item",
        };
        self.board.draw(f, area, look, theme);
    }
}

fn mark(token: Token, word: &'static str) -> Mark {
    Mark { token, word }
}

/// What a flow without a run yet is called.
fn name(flow: &FlowView) -> String {
    let own = match &flow.kind {
        FlowKind::Take(x)
        | FlowKind::Start(x)
        | FlowKind::Offer(x)
        | FlowKind::Release(x)
        | FlowKind::Dismiss(x) => x.as_str(),
        FlowKind::Refresh => "refresh",
        FlowKind::Prune => "prune",
        FlowKind::Check => "check",
        FlowKind::Leftovers => "deletion",
        FlowKind::Save => "console.toml",
    };
    flow.run.clone().unwrap_or_else(|| own.to_owned())
}

/// The items in the order they are listed: questions, oldest first, then offers, what holds
/// runs up, and the records that were not released. Then, apart, those of probes: there can be
/// many, and one line stands for them. A release that no longer matches is wrong, so it is no
/// part of that line.
fn items(
    supervisor: &Supervisor,
    flows: &[FlowView],
    asked: &[Asked],
    runs: &RunList,
) -> (Vec<Item>, Vec<Item>) {
    let mut out = Vec::new();
    let flow_of = |id: u64| flows.iter().find(|f| f.id == id);
    let own = asked.iter().filter(|a| a.about == About::Flow);
    out.extend(own.filter_map(|a| Some(asks(flow_of(a.flow)?, a, runs))));
    let live = || flows.iter().filter(|f| f.ended.is_none());
    let quiet = live().filter(|f| {
        !asked
            .iter()
            .any(|a| a.flow == f.id && a.about == About::Flow)
    });
    out.extend(quiet.filter_map(|f| at_work(f, runs)));

    let opened = |run: &str| live().any(|f| f.kind == FlowKind::Offer(run.to_owned()));
    let offers = supervisor.offers();
    out.extend(offers.iter().filter(|r| !opened(r)).map(|r| offer(r, runs)));
    let not = supervisor.not_offered();
    let refused = not.refused.iter().filter(|(r, _)| !opened(r));
    out.extend(refused.map(|(run, why)| refused_offer(run, why)));
    out.extend(not.errors.iter().enumerate().map(|(n, why)| unread(n, why)));

    let listed: Vec<String> = out.iter().map(|i| i.name.clone()).collect();
    let blocked = runs.runs.iter().rev();
    let blocked = blocked.filter(|r| r.state == RunState::Blocked && !listed.contains(&r.run));
    out.extend(blocked.map(|r| held_up(r, live().find(|f| f.run.as_ref() == Some(&r.run)))));
    out.extend(supervisor.session().unrepaired().iter().map(|u| Item {
        id: format!("u {}", u.run),
        mark: mark(Token::Integrity, "not repaired"),
        name: u.run.clone(),
        title: u.why.clone(),
        detail: format!(
            "{} failed and could not be repaired: {}\nthe next start of an operator client tries \
             again",
            u.run, u.why
        ),
        what: What::Unrepaired,
    }));
    let releasing = |run: &str| live().any(|f| f.kind == FlowKind::Release(run.to_owned()));
    let kept = runs.runs.iter().rev().filter(|r| r.ended && r.withheld);
    let kept = kept.filter(|r| !releasing(&r.run));
    let (probes, kept): (Vec<_>, Vec<_>) = kept.partition(|r| r.probe && !r.release_mismatch);
    out.extend(kept.into_iter().map(|r| unreleased(r)));
    (out, probes.into_iter().map(|r| unreleased(r)).collect())
}

/// The line that stands for the `n` unreleased runs of probes.
fn of_probes(n: usize) -> Item {
    let s = if n == 1 { "" } else { "s" };
    Item {
        id: "p".to_owned(),
        mark: mark(Token::Withheld, "not released"),
        name: format!("{n} run{s} of probes"),
        title: "Enter lists them, or hides them again".to_owned(),
        detail: "the agent does not see their output, gate values or infos\n\
                 Enter lists them; each is released on its own, with r\n"
            .to_owned(),
        what: What::Probes,
    }
}

fn title_of(run: &str, runs: &RunList) -> Option<String> {
    let known = runs.runs.iter().find(|r| r.run == run);
    known.map(|r| r.title.clone())
}

fn asks(flow: &FlowView, asked: &Asked, runs: &RunList) -> Item {
    let word = match (asked.question.kind, &flow.kind, &flow.phase) {
        (Kind::RunHash, FlowKind::Offer(_), _) => "recovery offered",
        (Kind::RunHash, ..) => "approve",
        (Kind::StepHash, ..) => "approve step",
        (Kind::Finally, ..) => "finally step offered",
        (Kind::Blackout, ..) => "blackout window",
        (Kind::Note, ..) => "note",
        (Kind::Input | Kind::Pick, ..) => "input form",
        (Kind::YesNo, _, Phase::Choices) => "choices command",
        (Kind::YesNo, FlowKind::Release(_), _) => "release",
        (Kind::YesNo, ..) => "yes or no",
        (Kind::Cancel, ..) => "cancel",
    };
    let name = name(flow);
    let mut detail = Lines::default();
    detail.add("for", &flow.kind.to_string());
    if let Some(run) = &flow.run {
        detail.add("run", run);
    }
    detail.add("asks", &asked.question.prompt);
    for hint in &asked.hints {
        detail.add("note", hint);
    }
    detail.0.push_str("a answers it; Enter shows all of it\n");
    Item {
        id: format!("f {}", flow.id),
        mark: mark(Token::NeedsYou, word),
        title: title_of(&name, runs).unwrap_or_else(|| flow.kind.to_string()),
        name,
        detail: detail.0,
        what: What::Asks(flow.id),
    }
}

/// A flow that asks nothing now, when it waits for the terminal or has no run to be found by.
fn at_work(flow: &FlowView, runs: &RunList) -> Option<Item> {
    let (mark, what, text) = match &flow.phase {
        Phase::Terminal { id } => (
            mark(Token::NeedsYou, "wants the terminal"),
            What::Terminal(flow.id),
            format!("step {id} waits for the terminal; f gives it"),
        ),
        Phase::Taken | Phase::Form | Phase::Approval => (
            mark(Token::Running, "being prepared"),
            What::Works(flow.id),
            "it is being prepared; Enter shows it".to_owned(),
        ),
        Phase::Choices => (
            mark(Token::Running, "choices command runs"),
            What::Works(flow.id),
            "a choices command of it runs; Enter shows it".to_owned(),
        ),
        _ => return None,
    };
    let name = name(flow);
    Some(Item {
        id: format!("f {}", flow.id),
        mark,
        title: title_of(&name, runs).unwrap_or_else(|| flow.kind.to_string()),
        detail: format!("{}\n{text}\n", flow.kind),
        name,
        what,
    })
}

fn offer(run: &str, runs: &RunList) -> Item {
    Item {
        id: format!("o {run}"),
        mark: mark(Token::NeedsYou, "recovery offered"),
        name: run.to_owned(),
        title: title_of(run, runs).unwrap_or_default(),
        detail: format!(
            "{run} was interrupted and its finally steps did not run\n\
             nothing is taken or started before this is answered; Enter shows the document\n"
        ),
        what: What::Offer,
    }
}

fn refused_offer(run: &str, why: &str) -> Item {
    Item {
        id: format!("o {run}"),
        mark: mark(Token::Interrupted, "recovery not offered"),
        name: run.to_owned(),
        title: why.to_owned(),
        detail: format!("{why}\nit refuses nothing; Enter tries again to prepare it\n"),
        what: What::Refused,
    }
}

fn unread(n: usize, why: &str) -> Item {
    Item {
        id: format!("e {n}"),
        mark: mark(Token::Integrity, "offers not read"),
        name: String::new(),
        title: why.to_owned(),
        detail: format!("{why}\nEnter looks for the interrupted runs again\n"),
        what: What::Unread,
    }
}

fn held_up(run: &RunSummary, flow: Option<&FlowView>) -> Item {
    let window = flow.is_some_and(|f| f.phase == Phase::Blackout);
    let why = run.blocked.clone().unwrap_or_default();
    let does = match window {
        true => "a asks whether to wait, to cancel or to override the window",
        false => "it goes on by itself; it needs no answer",
    };
    Item {
        id: format!("b {}", run.run),
        mark: mark(Token::Blocked, "blocked"),
        name: run.run.clone(),
        title: format!("{} ({why})", run.title),
        detail: format!("{}\nblocked: {why}\n{does}\n", run.title),
        what: What::Blocked {
            flow: flow.map(|f| f.id),
            window,
        },
    }
}

fn unreleased(run: &RunSummary) -> Item {
    let mut detail = Lines::default();
    detail.add("title", &run.title);
    detail.add("state", run.state.as_str());
    if let Some(why) = &run.reason {
        detail.add("reason", why);
    }
    let mismatch = run.release_mismatch;
    let why = match mismatch {
        true => "its release no longer matches the record: the agent reads it as not released",
        false => "the agent does not see its output, gate values or infos",
    };
    detail.0.push_str(&format!("{why}\nr releases it (asks)\n"));
    Item {
        id: format!("r {}", run.run),
        mark: match mismatch {
            true => mark(Token::Integrity, "release mismatch"),
            false => mark(Token::Withheld, "not released"),
        },
        name: run.run.clone(),
        title: format!("{} ({})", run.title, run.state.as_str()),
        detail: detail.0,
        what: What::Unreleased,
    }
}

/// What belongs to no run, or is wrong with the state dir (D142).
fn messages(supervisor: &Supervisor, flows: &[FlowView], seen: &Snapshot) -> String {
    let mut out = Lines::default();
    out.head("runs that could not be repaired");
    for u in supervisor.session().unrepaired() {
        let why = format!("{} (the next start tries again)", u.why);
        out.add(&u.run, &format!("  {why}"));
    }
    out.head("health");
    for line in seen.wrong() {
        out.0.push_str(&format!("{line}\n"));
    }
    out.head("how what was started here ended");
    for line in flows.iter().filter_map(outcome) {
        out.0.push_str(&format!("{line}\n"));
    }
    out.0.push_str(&supervisor.notes());
    out.0
}
