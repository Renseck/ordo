//! Every key of the console, once (spec 17.4): the footer shows those of the pane that has the
//! focus, `?` shows them all, and the parity tests look keys up here.

use crate::area::Area;
use crate::frame::Tab;
use crate::theme::Theme;

/// A key and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    /// The key, or keys separated by a space.
    pub keys: &'static str,
    /// What it does.
    pub does: &'static str,
}

const fn key(keys: &'static str, does: &'static str) -> Hint {
    Hint { keys, does }
}

/// The keys of one pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pane {
    /// Where it is.
    pub area: Area,
    /// Which one, in a part with several that take other keys.
    pub name: &'static str,
    /// Its keys.
    pub keys: &'static [Hint],
    /// Whether text is typed there, so that the global keys are letters.
    pub typing: bool,
}

/// The keys of every pane where nothing is typed.
pub const GLOBAL: [Hint; 12] = [
    key("1-9", "tabs"),
    key("Tab Shift-Tab", "next, previous pane"),
    key("↑↓ PgUp PgDn Home End", "move"),
    key("Enter", "open"),
    key("/", "filter the list"),
    key("Esc", "close a view, clear a filter"),
    key(":", "command"),
    key("?", "keys"),
    key("A", "Agent view on a record or a queue entry"),
    key("J", "the JSON of the pane"),
    key("q", "quit"),
    key(
        "Ctrl-C",
        "cancel the focused run (asks); leave an approval view (asks); elsewhere as q",
    ),
];

/// The global keys that are always in the footer; `?` leads to the others.
const IN_FOOTER: [&str; 4] = ["1-9", ":", "?", "q"];

const fn pane(area: Area, name: &'static str, keys: &'static [Hint]) -> Pane {
    Pane {
        area,
        name,
        keys,
        typing: false,
    }
}

const fn typing(area: Area, name: &'static str, keys: &'static [Hint]) -> Pane {
    Pane {
        area,
        name,
        keys,
        typing: true,
    }
}

const SELECT: Hint = key("↑↓", "select");
const SCROLL: Hint = key("↑↓", "scroll");
const TO_VIEW: Hint = key("Tab", "keys to the view");
const CANCEL: Hint = key("c Ctrl-C", "cancel");
const REFRESH: Hint = key("r", "refresh");
const NEXT_PANE: Hint = key("Tab", "next pane");
const FILTER: Hint = key("/", "filter");
const GO_RUN: Hint = key("g", "go to the run");
const JSON: Hint = key("J", "JSON");
const STEP: Hint = key("n p", "next, previous step");
const STREAM: Hint = key("o", "out, err, merged");
const RAW: Hint = key("R", "text or raw");

/// Every pane with its keys.
pub const PANES: [Pane; 33] = [
    pane(
        Area::Tab(Tab::NeedsYou),
        "",
        &[
            SELECT,
            key("Enter", "full view"),
            key("a", "answer"),
            key("r", "release"),
            key("f", "give the terminal"),
            GO_RUN,
            key("m", "messages of the console"),
            key("Tab", "to the item"),
            FILTER,
        ],
    ),
    pane(
        Area::Tab(Tab::Queue),
        "",
        &[
            SELECT,
            key("Enter", "take"),
            key("w", "withdrawn entries"),
            key("A", "agent view"),
            key("J", "its file"),
            key("Tab", "to the submission"),
            FILTER,
        ],
    ),
    pane(
        Area::Tab(Tab::Runs),
        "",
        &[
            SELECT,
            key("Enter", "record"),
            CANCEL,
            key("f", "give the terminal"),
            key("m", "messages"),
            key("s", "state"),
            key("l", "limit"),
            key("A", "agent view"),
            JSON,
            NEXT_PANE,
            FILTER,
        ],
    ),
    pane(
        Area::Tab(Tab::Runs),
        "agent sees",
        &[SCROLL, JSON, CANCEL, NEXT_PANE],
    ),
    pane(
        Area::Tab(Tab::Runs),
        "log pane",
        &[
            SCROLL,
            STEP,
            STREAM,
            RAW,
            key("F", "follow"),
            key("t", "tail"),
            CANCEL,
            NEXT_PANE,
        ],
    ),
    pane(
        Area::Record,
        "",
        &[
            key("←→", "tabs"),
            SCROLL,
            STEP,
            STREAM,
            RAW,
            key("r", "release"),
            key("A", "agent view"),
            JSON,
            key("Esc", "back"),
        ],
    ),
    pane(
        Area::Tab(Tab::Pipelines),
        "",
        &[SELECT, key("Enter", "start"), JSON, FILTER],
    ),
    typing(
        Area::InputForm,
        "",
        &[
            key("Enter", "give the answer"),
            key("Esc Ctrl-C", "quit the form"),
            SCROLL,
            TO_VIEW,
        ],
    ),
    typing(
        Area::Approval,
        "",
        &[
            key("↑↓ PgUp PgDn Home End", "read"),
            key("Enter", "answer"),
            key("Esc q Ctrl-C", "leave (asks)"),
            TO_VIEW,
        ],
    ),
    typing(
        Area::Approval,
        "recovery offer",
        &[
            key("↑↓ PgUp PgDn Home End", "read"),
            key("Enter", "answer"),
            key("Esc q", "leave the offer open"),
            key("Ctrl-C", "leave (asks)"),
            TO_VIEW,
        ],
    ),
    pane(
        Area::Approval,
        "reading",
        &[
            SCROLL,
            key("a Tab", "answer its question"),
            key("c Ctrl-C", "cancel"),
            key("Esc", "close; a take or a start asks first"),
        ],
    ),
    typing(
        Area::PromptLine,
        "a line of the console",
        &[key("Enter", "give it"), key("Esc Ctrl-C", "drop it")],
    ),
    typing(
        Area::PromptLine,
        "yes or no",
        &[key("Enter", "answer"), key("Esc Ctrl-C", "no"), SCROLL],
    ),
    typing(
        Area::PromptLine,
        "finally offer",
        &[
            key("Enter", "answer"),
            key("Esc", "skip it"),
            key("Ctrl-C", "skip it and every later one"),
            SCROLL,
            TO_VIEW,
        ],
    ),
    typing(
        Area::PromptLine,
        "note",
        &[
            key("Enter", "give the note"),
            key("Esc", "no note"),
            key("Ctrl-C", "cancel the run; dismiss nothing"),
            SCROLL,
            TO_VIEW,
        ],
    ),
    typing(
        Area::PromptLine,
        "approve step",
        &[
            key("↑↓ PgUp PgDn Home End", "read"),
            key("Enter", "answer"),
            key("Esc", "close the view; the question stays"),
            key("Ctrl-C", "cancel the run"),
            TO_VIEW,
        ],
    ),
    typing(
        Area::PromptLine,
        "blackout wait",
        &[
            key("Enter", "answer"),
            key("Esc", "keep waiting"),
            key("Ctrl-C", "cancel the run"),
            SCROLL,
            TO_VIEW,
        ],
    ),
    pane(
        Area::Tab(Tab::Status),
        "probes",
        &[
            SELECT,
            key("Enter", "record"),
            REFRESH,
            JSON,
            NEXT_PANE,
            FILTER,
        ],
    ),
    pane(
        Area::Tab(Tab::Status),
        "choice of probes",
        &[
            SELECT,
            key("Space", "mark"),
            key("a", "all or none"),
            key("Enter", "prepare the refresh"),
            key("Esc", "leave"),
            FILTER,
        ],
    ),
    typing(
        Area::Tab(Tab::Status),
        "command of a refresh",
        &[
            key("Enter", "answer"),
            key("Esc", "leave this probe out"),
            key("Ctrl-C", "decline the refresh"),
            SCROLL,
            TO_VIEW,
        ],
    ),
    typing(
        Area::Tab(Tab::Status),
        "refresh document",
        &[
            key("↑↓ PgUp PgDn Home End", "read"),
            key("Enter", "answer"),
            key("Esc q", "back from a run in full; leave (asks)"),
            key("Ctrl-C", "leave (asks)"),
            TO_VIEW,
        ],
    ),
    pane(
        Area::Tab(Tab::Status),
        "running refresh",
        &[
            SELECT,
            key("PgUp PgDn Home End", "scroll"),
            key("Enter", "record"),
            CANCEL,
            key("m", "messages or output"),
            key("Tab", "answer its question"),
            key("Esc", "close; it goes on"),
        ],
    ),
    pane(
        Area::Tab(Tab::Status),
        "obligations",
        &[
            SELECT,
            key("d", "dismiss with a note"),
            key("g", "go to the opening run"),
            REFRESH,
            NEXT_PANE,
            FILTER,
        ],
    ),
    pane(
        Area::Tab(Tab::Status),
        "detail",
        &[SCROLL, REFRESH, NEXT_PANE],
    ),
    pane(
        Area::Tab(Tab::Project),
        "",
        &[
            SELECT,
            key("Enter", "check output and snapshot"),
            key("c", "run the checks again"),
            key("g", "go to the holding run"),
            JSON,
        ],
    ),
    pane(
        Area::Tab(Tab::Health),
        "",
        &[
            SELECT,
            key("Enter", "details"),
            key("x", "retry the deletion"),
            key("p", "prune"),
            GO_RUN,
            JSON,
        ],
    ),
    pane(
        Area::Tab(Tab::Tools),
        "",
        &[
            SELECT,
            key("Enter", "view a schema or a command's help"),
            key("v", "validate a path"),
            key("p", "validate typed text"),
            key("k", "kind"),
        ],
    ),
    typing(
        Area::Tab(Tab::Tools),
        "text to validate",
        &[key("F2", "validate it"), key("Esc", "drop it")],
    ),
    pane(
        Area::Tab(Tab::Settings),
        "",
        &[
            SELECT,
            key("Enter", "edit or switch"),
            key("S", "save"),
            key("u", "undo"),
            key("D", "show the defaults"),
            key("r", "look at the known projects again"),
        ],
    ),
    typing(
        Area::StartUp,
        "",
        &[
            key("Enter", "continue to the console"),
            SCROLL,
            key("Ctrl-C", "quit"),
        ],
    ),
    typing(
        Area::Passthrough,
        "",
        &[key("Ctrl-]", "cancel the run (asks)")],
    ),
    typing(
        Area::Palette,
        "",
        &[SELECT, key("Enter", "go"), key("Esc", "close")],
    ),
    pane(Area::Palette, "help", &[SCROLL, key("Esc", "close")]),
];

/// The keys of a pane; none for a name that is not in [`PANES`].
pub fn pane_of(area: Area, name: &str) -> Option<&'static Pane> {
    PANES.iter().find(|p| p.area == area && p.name == name)
}

/// The footer of a pane: every key of its own, then the global ones it lets through.
pub fn footer(pane: &Pane) -> Vec<Hint> {
    let known = |g: &&Hint| IN_FOOTER.contains(&g.keys) && !pane.typing;
    let global = GLOBAL.iter().filter(known);
    pane.keys.iter().chain(global).copied().collect()
}

/// Every key of the console, for `?`.
pub fn help(theme: Theme) -> String {
    let mut out = section("in every pane where nothing is typed", &GLOBAL, theme);
    for pane in &PANES {
        let mut title = pane.area.name().replace('·', theme.dot());
        if !pane.name.is_empty() {
            title.push_str(&format!(" {} {}", theme.dot(), pane.name));
        }
        out.push('\n');
        out.push_str(&section(&title, pane.keys, theme));
    }
    out
}

fn section(title: &str, keys: &[Hint], theme: Theme) -> String {
    let lines = keys
        .iter()
        .map(|k| format!("  {:<28} {}\n", theme.keys(k.keys), k.does));
    std::iter::once(format!("{title}\n")).chain(lines).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn each(pane: &Pane) -> Vec<&'static str> {
        pane.keys.iter().flat_map(|k| k.keys.split(' ')).collect()
    }

    #[test]
    fn a_pane_has_one_meaning_per_key_and_never_reuses_the_footers_global_ones() {
        for pane in &PANES {
            let mut keys = each(pane);
            for global in [":", "?", "q"].iter().filter(|_| !pane.typing) {
                assert!(!keys.contains(global), "{pane:?}");
            }
            let digit = |k: &&&str| k.len() == 1 && k.starts_with(|c: char| c.is_ascii_digit());
            assert_eq!(keys.iter().find(digit), None);
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all, "{pane:?}");
        }
    }

    #[test]
    fn where_text_is_typed_the_footer_has_no_letter_of_the_global_keys() {
        for pane in &PANES {
            let global = footer(pane).len() - pane.keys.len();
            assert_eq!(global, if pane.typing { 0 } else { 4 }, "{pane:?}");
        }
    }

    #[test]
    fn help_has_every_key_of_every_pane() {
        let text = help(Theme::new(false, true));
        assert!(text.is_ascii(), "{text}");
        let text = help(Theme::new(false, false));
        for hint in PANES.iter().flat_map(|p| p.keys).chain(&GLOBAL) {
            assert!(text.contains(hint.keys) && text.contains(hint.does));
        }
    }
}
