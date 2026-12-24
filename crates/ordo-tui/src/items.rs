//! What tabs 4 to 9 have in common (spec 17.3): entries in parts, each with a text of its own.

use crate::board::Board;
use crate::list::{Cell, Row};

/// An entry of such a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    /// The same entry has the same id in every version of the list.
    pub(crate) id: String,
    /// The part of the tab it belongs to, as `docs/console.md` names it.
    pub(crate) part: &'static str,
    pub(crate) cells: Vec<Cell>,
    /// What the pane below the list tells of it.
    pub(crate) text: String,
}

/// What a typed command wants selected before the entries are read.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Want {
    Id(String),
    Part(&'static str),
}

/// The entries, and the two panes as the human left them.
#[derive(Default)]
pub(crate) struct Items {
    pub(crate) board: Board,
    all: Vec<Item>,
    /// The entries are those of the last reading, and not from before the tab was opened.
    read: bool,
    want: Option<Want>,
    /// What was wanted and is not there.
    missing: Option<String>,
}

impl Items {
    /// The entries as they were just read.
    pub(crate) fn set(&mut self, all: Vec<Item>) {
        let row = |i: &Item| Row {
            id: i.id.clone(),
            cells: i.cells.clone(),
        };
        self.board.list.set(all.iter().map(row).collect());
        self.all = all;
        self.read = true;
        match self.want.take() {
            Some(Want::Id(id)) if !self.board.select(&id) => self.missing = Some(id),
            Some(Want::Part(part)) => self.show(part),
            _ => {}
        }
        self.describe();
    }

    /// The entries are not read any more; those of before stay until they are again.
    pub(crate) fn unread(&mut self) {
        self.read = false;
        self.describe();
    }

    /// Tells of the selected entry. The selection moves between two readings too.
    pub(crate) fn describe(&mut self) {
        let of = self.board.list.selected();
        let of = of.and_then(|id| self.all.iter().find(|i| i.id == id));
        match of {
            Some(i) => self.board.describe(Some(&i.id), &i.text),
            None => self.board.describe(None, ""),
        }
    }

    #[cfg(test)]
    pub(crate) fn ids(&self) -> Vec<String> {
        self.all.iter().map(|i| i.id.clone()).collect()
    }

    pub(crate) fn selected(&self) -> Option<&Item> {
        let id = self.board.list.selected()?;
        self.all.iter().find(|i| i.id == id)
    }

    /// The part the selected entry belongs to.
    pub(crate) fn part(&self) -> &'static str {
        self.selected().map(|i| i.part).unwrap_or_default()
    }

    /// Selects the entry `id`, at once or when the entries are read; whether it can be there.
    pub(crate) fn select(&mut self, id: &str) -> bool {
        if self.read {
            return self.board.select(id);
        }
        self.want = Some(Want::Id(id.to_owned()));
        true
    }

    /// Selects the first entry of `part`, unless one of its entries is selected already.
    pub(crate) fn show(&mut self, part: &'static str) {
        if !self.read {
            self.want.get_or_insert(Want::Part(part));
            return;
        }
        if self.part() == part {
            return;
        }
        let first = self.all.iter().find(|i| i.part == part);
        if let Some(id) = first.map(|i| i.id.clone()) {
            self.board.select(&id);
        }
    }

    /// What a command named and the entries do not have, once.
    pub(crate) fn missing(&mut self) -> Option<String> {
        self.missing.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, part: &'static str) -> Item {
        Item {
            id: id.to_owned(),
            part,
            cells: vec![Cell::Text(id.to_owned())],
            text: format!("of {id}"),
        }
    }

    #[test]
    fn what_a_command_names_is_selected_once_the_entries_are_read() {
        let mut items = Items::default();
        assert!(items.select("b"), "nobody knows yet");
        items.set(vec![item("a", "x"), item("b", "y")]);
        assert_eq!((items.part(), items.missing()), ("y", None));
        items.show("x");
        assert_eq!(items.selected().map(|i| i.id.as_str()), Some("a"));
        assert!(!items.select("c"));

        items.unread();
        assert!(items.select("c"));
        items.set(vec![item("a", "x")]);
        assert_eq!(items.missing().as_deref(), Some("c"));
        assert_eq!(items.missing(), None, "it is told once");
    }
}
