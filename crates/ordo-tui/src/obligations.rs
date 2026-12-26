//! The obligations of 5 Status (spec 17.3): the open ones, those that were dismissed, and what runs
//! warned of. They never run anything (spec 11.7).

use ordo_operator::facts::{Obligation, Opener, Reminders, RunList};
use ordo_operator::refresh::page::ago_text;
use ordo_operator::view::Clock;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Lines, Look};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// Their list as the human left it.
#[derive(Default)]
pub(crate) struct ObligationList {
    pub(crate) items: Items,
    /// The run that each entry is about, by the entry's id.
    runs: Vec<(String, String)>,
    /// How many are open; `None` when they cannot be read.
    open: Option<usize>,
    dismissed: usize,
    warnings: usize,
    read: bool,
}

const COLUMNS: [Column; 3] = [
    Column {
        title: "state",
        width: Some(16),
    },
    Column {
        title: "obligation",
        width: Some(26),
    },
    Column {
        title: "since, or the note",
        width: None,
    },
];

const OPEN: &str = "open ";

impl ObligationList {
    pub(crate) fn update(&mut self, seen: Option<&Reminders>, runs: &RunList, clock: &Clock) {
        let Some(seen) = seen else {
            self.items.unread();
            return;
        };
        self.read = true;
        self.runs.clear();
        let mut all = Vec::new();
        match &seen.open {
            Ok(open) => {
                self.open = Some(open.len());
                all.extend(open.iter().map(|o| self.open_one(o, clock)));
            }
            Err(why) => {
                self.open = None;
                all.push(unreadable("the open obligations", why));
            }
        }
        for why in &seen.errors {
            all.push(unreadable("dismissed.jsonl", why));
        }
        self.warnings = 0;
        for run in &runs.runs {
            for (n, w) in run.obligations.iter().enumerate() {
                self.warnings += 1;
                let mark = Mark {
                    token: Token::Obligation,
                    word: "warning",
                };
                let mut out = Lines::default();
                out.add("warning", &w.code);
                out.add("obligation", &w.detail);
                out.add("run", &format!("{}  {}", run.run, run.title));
                out.0.push_str(explained(&w.code));
                let id = format!("warning of {} {}", run.run, n + 1);
                self.runs.push((id.clone(), run.run.clone()));
                all.push(Item {
                    id,
                    part: "",
                    cells: cells(mark, &w.detail, &w.code),
                    text: out.0,
                });
            }
        }
        self.dismissed = seen.dismissed.len();
        for (n, d) in seen.dismissed.iter().enumerate().rev() {
            let mark = Mark {
                token: Token::Rejected,
                word: "dismissed",
            };
            let mut out = Lines::default();
            out.add("dismissed", &format!("{} by {}", clock.time(&d.at), d.by));
            out.add("note", &d.note);
            openers(&mut out, &d.was, clock);
            let id = format!("dismissed {} {}", n + 1, d.was.name);
            self.runs.push((id.clone(), d.was.opener.run.clone()));
            all.push(Item {
                id,
                part: "",
                cells: cells(mark, &d.was.name, &d.note),
                text: out.0,
            });
        }
        self.items.set(all);
    }

    fn open_one(&mut self, o: &Obligation, clock: &Clock) -> Item {
        let mark = Mark {
            token: Token::Obligation,
            word: "open",
        };
        let mut out = Lines::default();
        openers(&mut out, o, clock);
        out.0
            .push_str("A step that closes it, or d with a note, ends it. It holds up nothing.\n");
        let id = format!("{OPEN}{}", o.name);
        self.runs.push((id.clone(), o.opener.run.clone()));
        let ago = ago_text(&o.opener.at).map(|ago| format!(" ({ago})"));
        let since = clock.time(&o.opener.at) + &ago.unwrap_or_default();
        Item {
            id,
            part: "",
            cells: cells(mark, &o.name, &since),
            text: out.0,
        }
    }

    /// What was typed and is not open.
    pub(crate) fn missing(&mut self) -> Option<String> {
        let id = self.items.missing()?;
        Some(id.strip_prefix(OPEN).unwrap_or(&id).to_owned())
    }
}

fn cells(mark: Mark, name: &str, rest: &str) -> Vec<Cell> {
    let text = [name, rest].map(|t| Cell::Text(t.to_owned()));
    std::iter::once(Cell::Mark(mark)).chain(text).collect()
}

fn unreadable(what: &str, why: &str) -> Item {
    let mark = Mark {
        token: Token::Integrity,
        word: "unreadable",
    };
    let mut out = Lines::default();
    out.add("unreadable", &format!("{what}: {why}"));
    Item {
        id: format!("unreadable {what} {why}"),
        part: "",
        cells: cells(mark, what, why),
        text: out.0,
    }
}

fn openers(out: &mut Lines, o: &Obligation, clock: &Clock) {
    let one = |o: &Opener| format!("run {} step {} at {}", o.run, o.step, clock.time(&o.at));
    out.add("opened by", &one(&o.opener));
    for earlier in o.previous.iter().rev() {
        out.add("before that", &one(earlier));
    }
}

fn explained(code: &str) -> &'static str {
    match code {
        "obligation-reopened" => "It was open already; the run is its opener now.\n",
        "obligation-not-open" => "The step closes it, and it was not open.\n",
        _ => "",
    }
}

impl ObligationList {
    pub(crate) fn len(&self) -> usize {
        self.items.board.list.len()
    }

    pub(crate) fn select(&mut self, id: &str) -> bool {
        self.items.select(&format!("{OPEN}{id}"))
    }

    pub(crate) fn key(&self, key: char) -> Option<Option<Act>> {
        let id = self.items.selected().map(|i| i.id.clone());
        match key {
            'd' => Some(id.map(|id| match id.strip_prefix(OPEN) {
                Some(name) => Act::Dismiss(name.to_owned()),
                None => Act::Say("only an open obligation can be dismissed".to_owned()),
            })),
            'g' => {
                let run = id.and_then(|id| self.runs.iter().find(|(i, _)| *i == id));
                Some(run.map(|(_, run)| Act::Run(run.clone())))
            }
            _ => None,
        }
    }

    /// Draws the list; its detail has a place of its own.
    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, focused: bool, theme: Theme) {
        let dot = theme.dot();
        let open = match self.open {
            Some(n) => format!("open {n}"),
            None if self.read => "open CANNOT BE READ".to_owned(),
            None => "being read".to_owned(),
        };
        let (warnings, dismissed) = (self.warnings, self.dismissed);
        let look = Look {
            title: format!(
                "Obligations: {open} {dot} warnings of runs {warnings} {dot} dismissed {dismissed}"
            ),
            columns: &COLUMNS,
            empty: match self.open {
                Some(_) => "none is open, and none was dismissed",
                None => "they are being read",
            },
            entry: "",
        };
        self.items.board.draw_list(f, area, look, focused, theme);
    }
}
