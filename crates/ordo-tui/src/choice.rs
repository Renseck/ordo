//! The choice of probes for a refresh (spec 16.2, 17.3): in the place of 5 Status' detail, so the
//! results stay in sight. It starts nothing and approves nothing: what is chosen goes to a refresh,
//! which shows its document and asks for its hash.

use std::collections::BTreeMap;

use ordo_exec::visible::field;
use ordo_model::refresh::ProbeFacts;
use ordo_operator::refresh::page::{Pages, age_text};
use ordo_operator::refresh::results::Values;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use crate::board::Board;
use crate::fit;
use crate::list::{Cell, Column, Row};
use crate::pane::{below, pane, row};
use crate::theme::Theme;

const COLUMNS: [Column; 3] = [
    Column {
        title: "    probe",
        width: Some(20),
    },
    Column {
        title: "runs",
        width: Some(24),
    },
    Column {
        title: "last refresh",
        width: None,
    },
];

/// The rows of the list that notes never take.
const LEAST: u16 = 4;

/// The open choice.
pub(crate) struct Choice {
    pub(crate) board: Board,
    /// Every probe that is defined, by id, and whether it is chosen.
    probes: BTreeMap<String, bool>,
    notes: Vec<String>,
}

impl Choice {
    /// Over the probes of `pages`: `names` are chosen, or all when there is none. Refused for a name
    /// that is no probe, and when there is nothing to choose from.
    pub(crate) fn new(pages: &Pages, names: &[String]) -> Result<Choice, String> {
        let defined = || pages.human.probes.iter().filter(|p| p.defined);
        if let Some(name) = names.iter().find(|n| !defined().any(|p| p.id == **n)) {
            return Err(format!("probe {} is not defined (exit 12)", field(name)));
        }
        let chosen = |p: &ProbeFacts| names.is_empty() || names.contains(&p.id);
        let probes: BTreeMap<_, _> = defined().map(|p| (p.id.clone(), chosen(p))).collect();
        if probes.is_empty() {
            return Err("no probe is defined".to_owned());
        }
        let mut choice = Choice {
            board: Board::default(),
            probes,
            notes: Vec::new(),
        };
        choice.update(pages, 0);
        Ok(choice)
    }

    /// The probes as they were read now, `since` seconds ago. One that appears while the human chooses
    /// is not chosen.
    pub(crate) fn update(&mut self, pages: &Pages, since: i64) {
        let all = &pages.human.probes;
        let defined = || all.iter().filter(|p| p.defined);
        let known = std::mem::take(&mut self.probes);
        let marked = |id: &str| known.get(id).copied().unwrap_or(false);
        self.probes = defined().map(|p| (p.id.clone(), marked(&p.id))).collect();
        let row = |p: &ProbeFacts| {
            let mark = if marked(&p.id) { "[x]" } else { "[ ]" };
            let cells = [
                format!("{mark} {}", p.id),
                runs_of(pages.values.get(&p.id)),
                last(p, since),
            ];
            Row {
                id: p.id.clone(),
                cells: cells.map(Cell::Text).to_vec(),
            }
        };
        self.board.list.set(defined().map(row).collect());
        let gone = all.iter().filter(|p| !p.defined);
        let gone = gone.map(|p| {
            let id = field(&p.id);
            format!("{id} is no longer defined, so it cannot be refreshed.")
        });
        let asks = pages.values.values().any(|v| *v == Values::Command);
        let asks = asks.then(|| {
            "A command that gives the values asks its own y/N before the document; n leaves that probe out."
                .to_owned()
        });
        self.notes = asks.into_iter().chain(gone).collect();
    }

    /// Marks the selected probe, or takes its mark away.
    pub(crate) fn toggle(&mut self) {
        let of = self.board.list.selected();
        if let Some(chosen) = of.and_then(|id| self.probes.get_mut(id)) {
            *chosen = !*chosen;
        }
    }

    /// Chooses every probe, or none when all are chosen.
    pub(crate) fn all_or_none(&mut self) {
        let all = self.probes.values().all(|c| *c);
        self.probes.values_mut().for_each(|c| *c = !all);
    }

    /// The probes that are chosen, by name: a refresh without a name would be of every probe.
    pub(crate) fn chosen(&self) -> Vec<String> {
        let chosen = self.probes.iter().filter(|(_, c)| **c);
        chosen.map(|(id, _)| id.clone()).collect()
    }

    pub(crate) fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let title = format!(
            "Refresh: which probes? {} of {} chosen",
            self.chosen().len(),
            self.probes.len()
        );
        let filter = self.board.list.filtered();
        let title = match filter {
            "" => title,
            of => format!("{title} {} filter: {}", theme.dot(), field(of)),
        };
        let area = pane(f, area, &title, true, theme);
        let width = usize::from(area.width).max(1);
        let notes: Vec<String> = self
            .notes
            .iter()
            .flat_map(|n| fit::rows(n, width))
            .collect();
        let rows = u16::try_from(self.board.list.len() + 1).unwrap_or(u16::MAX);
        let room = area.height.saturating_sub(rows.clamp(1, LEAST));
        let under = u16::try_from(notes.len()).unwrap_or(u16::MAX).min(room);
        let height = area.height - under;
        let list = Rect { height, ..area };
        let none = "no probe is defined";
        self.board.list.draw(f, list, &COLUMNS, none, theme);
        for (n, note) in (0..under).zip(notes) {
            f.render_widget(Line::styled(note, theme.dim()), row(below(area, height), n));
        }
    }
}

fn runs_of(values: Option<&Values>) -> String {
    match values {
        Some(Values::One) => "one run".to_owned(),
        Some(Values::Listed(all)) if all.len() == 1 => "1 value, from a glob".to_owned(),
        Some(Values::Listed(all)) => format!("{} values, from a glob", all.len()),
        Some(Values::Command) => "values from a command".to_owned(),
        Some(Values::Failed(_)) | None => "values cannot be found".to_owned(),
    }
}

fn last(p: &ProbeFacts, since: i64) -> String {
    let ages = p.results.iter().filter_map(|r| r.age_seconds);
    let Some(age) = ages.min() else {
        return "never".to_owned();
    };
    let stale = p.results.iter().filter(|r| r.stale).count();
    let ago = age_text(age.saturating_add(since));
    match stale {
        0 => format!("{ago} ago"),
        n => format!("{ago} ago, {n} of {} stale", p.results.len()),
    }
}
