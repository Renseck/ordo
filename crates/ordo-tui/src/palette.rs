//! The command palette (`:`), the parity index (D115): every `ordo` command and flag with its
//! place in the console. `docs/console.md` has the same table and tests keep both in step with
//! the command line. The command line itself comes from clap, so a typed line means here what
//! it means in a shell.

use clap::error::ErrorKind;
use clap::parser::ValueSource;
use clap::{ArgMatches, Command};
use ordo_exec::visible::field;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use crate::area::Area;
use crate::fit;
use crate::frame::Tab;
use crate::list::{Cell, Column, List, Move, Row};
use crate::pane::{below, pane, row};
use crate::theme::Theme;

/// Who may run a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It belongs to every command.
    All,
    /// Agents too; the console shows what it shows.
    Safe,
    /// The agent's own: no key does it, its effect is shown.
    AgentOnly,
    /// The human only.
    Interactive,
}

impl Mode {
    /// Its name in `docs/console.md`.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::All => "all",
            Mode::Safe => "safe",
            Mode::AgentOnly => "agent only",
            Mode::Interactive => "interactive",
        }
    }
}

/// A place in the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    /// The part of the console.
    pub area: Area,
    /// Where in it.
    pub pane: &'static str,
    /// The keys that act, separated by a space.
    pub keys: &'static str,
}

/// Where the console does or shows what a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Here; the first is where the palette goes.
    At(&'static [At]),
    /// Nowhere, by this decision.
    None(&'static str),
}

/// A command, or one with one of its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// As `docs/console.md` writes it, without `ordo`.
    pub usage: &'static str,
    /// Who may run it.
    pub mode: Mode,
    /// Its place.
    pub place: Place,
}

impl Entry {
    /// Its place as `docs/console.md` writes it.
    pub fn place(&self) -> String {
        let at = match self.place {
            Place::None(why) => return format!("none ({why})"),
            Place::At(at) => at,
        };
        let one = |a: &At| {
            let parts = [a.area.name(), a.pane, &a.keys.replace(' ', ", ")];
            let parts: Vec<_> = parts.into_iter().filter(|p| !p.is_empty()).collect();
            parts.join(" · ")
        };
        at.iter().map(one).collect::<Vec<_>>().join("; ")
    }
}

const fn at(area: Area, pane: &'static str, keys: &'static str) -> At {
    At { area, pane, keys }
}

const fn tab(tab: Tab, pane: &'static str, keys: &'static str) -> At {
    at(Area::Tab(tab), pane, keys)
}

const fn entry(usage: &'static str, mode: Mode, place: &'static [At]) -> Entry {
    Entry {
        usage,
        mode,
        place: Place::At(place),
    }
}

const fn none(usage: &'static str, mode: Mode, why: &'static str) -> Entry {
    Entry {
        usage,
        mode,
        place: Place::None(why),
    }
}

use Mode::{AgentOnly, All, Interactive, Safe};
use Tab::{Health, NeedsYou, Obligations, Pipelines, Project, Queue, Runs, Settings, Tools};

const LOG: &str = "log pane";
const SEES: &str = "agent sees";

/// Every command and argument, in the order of `docs/console.md`.
pub const ENTRIES: &[Entry] = &[
    entry(
        "--project <dir>",
        All,
        &[
            tab(Settings, "project", ""),
            at(Area::ProjectSwitch, "", ""),
        ],
    ),
    entry("--version", All, &[tab(Health, "this ordo", "")]),
    entry(
        "<command> --help",
        All,
        &[at(Area::Palette, "", ""), tab(Tools, "commands", "")],
    ),
    entry("help", Safe, &[tab(Tools, "commands", "")]),
    entry("help exit-codes", Safe, &[tab(Tools, "exit codes", "")]),
    entry("schema <name>", Safe, &[tab(Tools, "schemas", "Enter")]),
    none("schema --write", Safe, "D117"),
    entry("executors", Safe, &[tab(Project, "executors", "")]),
    entry("executors --json", Safe, &[tab(Project, "executors", "J")]),
    entry("validate <file>", Safe, &[tab(Tools, "validate", "v")]),
    entry("validate -", Safe, &[tab(Tools, "validate", "p")]),
    entry(
        "validate --kind <kind>",
        Safe,
        &[tab(Tools, "validate", "k")],
    ),
    entry("pipelines", Safe, &[tab(Pipelines, "", "")]),
    entry("pipelines --json", Safe, &[tab(Pipelines, "", "J")]),
    entry("submit block <file>", AgentOnly, &[tab(Queue, "", "")]),
    entry("submit block -", AgentOnly, &[tab(Queue, "", "")]),
    entry("submit block --json", AgentOnly, &[tab(Queue, "", "")]),
    entry("submit pipeline <id>", AgentOnly, &[tab(Queue, "", "")]),
    entry(
        "submit pipeline --input <k=v>",
        AgentOnly,
        &[tab(Queue, "", "")],
    ),
    entry(
        "submit pipeline --context <text>",
        AgentOnly,
        &[tab(Queue, "", "")],
    ),
    entry("submit pipeline --json", AgentOnly, &[tab(Queue, "", "")]),
    entry("withdraw <sub-id>", AgentOnly, &[tab(Queue, "", "w")]),
    entry("wait <id>", AgentOnly, &[tab(Runs, SEES, "")]),
    entry(
        "wait --until <terminal|released>",
        AgentOnly,
        &[tab(Runs, SEES, "")],
    ),
    entry("wait --timeout <dur>", AgentOnly, &[tab(Runs, SEES, "")]),
    entry("wait --json", AgentOnly, &[tab(Runs, SEES, "J")]),
    entry(
        "status",
        Safe,
        &[
            tab(NeedsYou, "", ""),
            at(Area::Header, "", ""),
            tab(Queue, "", ""),
            tab(Runs, "", ""),
            tab(Obligations, "", ""),
            tab(Health, "", ""),
        ],
    ),
    entry("status <id>", Safe, &[tab(Runs, SEES, "")]),
    entry("status --json", Safe, &[tab(Health, "status", "J")]),
    entry("runs", Safe, &[tab(Runs, "", "")]),
    entry("runs --state <state>", Safe, &[tab(Runs, "", "s")]),
    entry("runs --limit <n>", Safe, &[tab(Runs, "", "l")]),
    entry("runs --json", Safe, &[tab(Runs, "", "J")]),
    entry(
        "show <id>",
        Safe,
        &[at(Area::Record, "", ""), tab(Runs, "", "Enter")],
    ),
    entry("show --json", Safe, &[at(Area::Record, "JSON", "J")]),
    entry("show --output", Safe, &[at(Area::Record, "Output", "")]),
    entry(
        "log <id>",
        Safe,
        &[tab(Runs, LOG, ""), at(Area::Record, "Output", "")],
    ),
    entry("log --step <n>", Safe, &[tab(Runs, LOG, "n p")]),
    entry(
        "log --stream <out|err|merged>",
        Safe,
        &[tab(Runs, LOG, "o")],
    ),
    entry("log --text", Safe, &[tab(Runs, LOG, "R")]),
    entry("log --raw", Safe, &[tab(Runs, LOG, "R")]),
    entry("log --tail <n>", Safe, &[tab(Runs, LOG, "t")]),
    entry("doctor", Safe, &[tab(Health, "doctor", "")]),
    entry("doctor --json", Safe, &[tab(Health, "doctor", "J")]),
    entry("approve", Interactive, &[tab(Queue, "", "Enter")]),
    entry(
        "approve <sub-id>",
        Interactive,
        &[tab(Queue, "", "Enter"), at(Area::Approval, "", "")],
    ),
    entry(
        "start <pipeline>",
        Interactive,
        &[tab(Pipelines, "", "Enter")],
    ),
    entry(
        "start --input <k=v>",
        Interactive,
        &[at(Area::InputForm, "", "")],
    ),
    entry(
        "release <run>",
        Interactive,
        &[tab(NeedsYou, "", "r"), at(Area::Record, "", "r")],
    ),
    entry("prune", Interactive, &[tab(Health, "", "p")]),
    entry("dismiss <name>", Interactive, &[tab(Obligations, "", "d")]),
    entry(
        "cancel <id>",
        Interactive,
        &[
            tab(Runs, "", "c Ctrl-C"),
            at(Area::Passthrough, "", "Ctrl-]"),
        ],
    ),
    none("cancel --timeout <dur>", Interactive, "D132"),
    entry("console", Interactive, &[at(Area::Console, "", "")]),
];

/// An entry's words, read against the command line.
#[derive(Debug, PartialEq, Eq)]
pub struct Words {
    /// The subcommands.
    pub path: Vec<String>,
    /// The option's name, or `None` for the command itself and for a value of its own.
    pub flag: Option<String>,
    /// Whether it is about a value of the command's own.
    pub value: bool,
}

/// The words of `usage`; subcommands are those `root` has.
pub fn words(root: &Command, usage: &str) -> Words {
    let mut at = root;
    let mut out = Words {
        path: Vec::new(),
        flag: None,
        value: false,
    };
    for word in usage.split(' ') {
        if let Some(flag) = word.strip_prefix("--") {
            out.flag = Some(flag.to_owned());
            return out;
        }
        match at.find_subcommand(word) {
            Some(sub) => {
                at = sub;
                out.path.push(word.to_owned());
            }
            None => out.value = true,
        }
    }
    out
}

/// Where a typed line leads.
#[derive(Debug, Clone)]
pub enum Went {
    /// To this place, with what was typed for it; no arguments when only the command was.
    To {
        /// The entry.
        entry: &'static Entry,
        /// The place.
        at: At,
        /// The subcommand's arguments, checked by clap.
        args: Option<ArgMatches>,
    },
    /// Nowhere: this says why, or is the help that was asked for.
    Says(String),
    /// Nowhere yet: the selected command is in the line now, for its arguments.
    Completed,
}

/// The open palette.
pub struct Palette {
    root: Command,
    line: String,
    list: List,
}

impl Palette {
    /// An empty one over the command line `root`.
    pub fn new(root: Command) -> Palette {
        let mut palette = Palette {
            root,
            line: String::new(),
            list: List::default(),
        };
        palette.narrow();
        palette
    }

    /// The line as typed so far.
    pub fn line(&self) -> &str {
        &self.line
    }

    /// Typed or pasted text; a line break is no Enter here.
    pub fn insert(&mut self, text: &str) {
        self.line.extend(text.chars().filter(|c| !c.is_control()));
        self.narrow();
    }

    /// Backspace.
    pub fn erase(&mut self) {
        self.line.pop();
        self.narrow();
    }

    /// Moves the selection.
    pub fn go(&mut self, to: Move) {
        self.list.go(to);
    }

    /// The line without a leading `:` or `ordo`, which it does not need.
    fn typed(&self) -> &str {
        let line = self.line.trim_start().trim_start_matches(':');
        match line.strip_prefix("ordo") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => rest.trim_start(),
            _ => line,
        }
    }

    /// Lists the entries of the commands that the typed ones can be.
    fn narrow(&mut self) {
        let typed: Vec<&str> = self.typed().split_whitespace().collect();
        let commands = typed.iter().take_while(|w| !w.starts_with('-'));
        let commands: Vec<&str> = commands.copied().collect();
        let fits = |e: &&Entry| {
            let of = words(&self.root, e.usage).path;
            // Beyond the command's own words come its values.
            let mut pairs = commands.iter().zip(&of);
            pairs.all(|(typed, word)| word.starts_with(typed))
                && (!of.is_empty() || commands.is_empty())
        };
        let rows = ENTRIES.iter().filter(fits).map(|e| Row {
            id: e.usage.to_owned(),
            cells: vec![
                Cell::Text(format!(":{}", e.usage)),
                Cell::Text(e.mode.as_str().to_owned()),
                Cell::Text(told(e)),
            ],
        });
        self.list.set(rows.collect());
    }

    /// Enter: goes where the line says. A line that is no command yet gets the selected one.
    pub fn enter(&mut self) -> Went {
        let args = match split(self.typed()) {
            Ok(args) => args,
            Err(why) => return Went::Says(why),
        };
        let first = args.first().map(String::as_str).unwrap_or_default();
        let known = first.starts_with('-') || self.root.find_subcommand(first).is_some();
        if !known {
            return self.complete();
        }
        let line = std::iter::once("ordo").chain(args.iter().map(String::as_str));
        match self.root.clone().try_get_matches_from(line) {
            Ok(matches) => self.place(&matches),
            Err(e) if e.kind() == ErrorKind::MissingRequiredArgument && self.bare(&args) => {
                self.bare_place(&args)
            }
            Err(e) => Went::Says(e.render().to_string()),
        }
    }

    fn complete(&mut self) -> Went {
        let Some(usage) = self.list.selected() else {
            let line = self.typed();
            return Went::Says(format!("no ordo command {line:?}"));
        };
        let of = words(&self.root, usage);
        self.line = match of.flag {
            _ if of.path.is_empty() => format!("--{}", of.flag.unwrap_or_default()),
            Some(flag) => format!("{} --{flag}", of.path.join(" ")),
            None => format!("{} ", of.path.join(" ")),
        };
        self.narrow();
        Went::Completed
    }

    /// Whether only a command was typed, with nothing for it.
    fn bare(&self, args: &[String]) -> bool {
        words(&self.root, &args.join(" ")).path.len() == args.len()
    }

    fn bare_place(&self, args: &[String]) -> Went {
        let mut of = ENTRIES.iter();
        let entry = of.find(|e| words(&self.root, e.usage).path == args);
        entry.map_or_else(|| Went::Says(String::new()), |e| went(e, None))
    }

    fn place(&self, matches: &ArgMatches) -> Went {
        let mut path = Vec::new();
        let mut at = matches;
        while let Some((name, below)) = at.subcommand() {
            path.push(name.to_owned());
            at = below;
        }
        let given = |id: &str| {
            let ids = at.ids().any(|i| i.as_str() == id);
            ids && at.value_source(id) == Some(ValueSource::CommandLine)
        };
        // A project given here would be ignored; an argument without a place has a reason.
        let first = |e: &&Entry| {
            let of = words(&self.root, e.usage);
            let here = of.path == path && matches!(e.place, Place::None(_));
            (of.path.is_empty() || here) && of.flag.is_some_and(|f| given(&f))
        };
        let command = path
            .iter()
            .try_fold(&self.root, |c, p| c.find_subcommand(p));
        let mut values = command.into_iter().flat_map(Command::get_positionals);
        let valued = values.any(|p| given(p.get_id().as_str()));
        // A command for one run has another place than the same for all of them.
        let exact = |e: &&Entry| {
            let of = words(&self.root, e.usage);
            of.path == path
                && match (valued, of.flag) {
                    (true, flag) => of.value && flag.is_none(),
                    (false, Some(flag)) => given(&flag),
                    (false, None) => false,
                }
        };
        let own = |e: &&Entry| words(&self.root, e.usage).path == path;
        let all = || ENTRIES.iter();
        let entry = all().find(first).or_else(|| all().find(exact));
        let Some(entry) = entry.or_else(|| all().find(own)) else {
            return Went::Says(format!("no place for {:?}", path.join(" ")));
        };
        went(entry, Some(at.clone()))
    }

    /// Draws the line and the commands that fit it.
    pub fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let area = pane(f, area, "commands", true, theme);
        let line = format!(":{}", field(self.line.trim_start_matches(':')));
        let end = u16::try_from(fit::width(&line)).unwrap_or(u16::MAX);
        let x = area.x + end.min(area.width.saturating_sub(1));
        f.render_widget(Line::from(Span::styled(line, theme.strong())), row(area, 0));
        f.set_cursor_position(Position::new(x, area.y));
        const COLUMNS: [Column; 3] = [
            Column {
                title: "command",
                width: Some(36),
            },
            Column {
                title: "for",
                width: Some(13),
            },
            Column {
                title: "in the console",
                width: None,
            },
        ];
        let none = "no command fits; Backspace widens the list";
        // The place of the selected command again, in full.
        let selected = ENTRIES
            .iter()
            .find(|e| Some(e.usage) == self.list.selected());
        let columns = usize::from(area.width).max(1);
        let place = selected.map(|e| fit::rows(&told(e), columns));
        let place = place.unwrap_or_default();
        let rest = below(area, 1);
        let height = rest
            .height
            .saturating_sub(u16::try_from(place.len()).unwrap_or(u16::MAX));
        let list = Rect { height, ..rest };
        self.list.draw(f, list, &COLUMNS, none, theme);
        for (n, text) in (height..rest.height).zip(place) {
            f.render_widget(Line::styled(text, theme.dim()), row(rest, n));
        }
    }
}

/// What the palette tells about an entry's place.
fn told(e: &Entry) -> String {
    let place = match e.place {
        Place::None(why) => return format!("command line only ({why})"),
        Place::At(_) if e.mode == AgentOnly => format!("its effect: {}", e.place()),
        Place::At(_) => e.place(),
    };
    let Place::At([first, ..]) = e.place else {
        return place;
    };
    match first.area.not_built() {
        Some(_) => format!("not built yet: {place}"),
        None => place,
    }
}

fn went(entry: &'static Entry, args: Option<ArgMatches>) -> Went {
    let first = match entry.place {
        Place::None(why) => {
            let usage = entry.usage;
            return Went::Says(format!("ordo {usage}: command line only ({why})"));
        }
        Place::At(at) => at[0],
    };
    if first.area.not_built().is_some() {
        return Went::Says(instead(entry, first));
    }
    Went::To {
        entry,
        at: first,
        args,
    }
}

/// What to do while a place is not built (D126).
fn instead(entry: &Entry, at: At) -> String {
    let place = at.area.name();
    let usage = entry.usage;
    match entry.mode {
        AgentOnly => format!("{place} is not built yet; ordo status shows the effect of {usage}"),
        // These need the project's console.lock, which an open console holds.
        Interactive if usage.starts_with("approve") || usage.starts_with("start") => {
            format!("{place} is not built yet; close the console and use ordo {usage}")
        }
        _ => format!("{place} is not built yet; use ordo {usage} in another terminal"),
    }
}

/// The commands that do the job of a part that is not built yet; none once it is.
pub fn meanwhile(area: Area) -> Option<String> {
    area.not_built()?;
    let here = |e: &&Entry| match e.place {
        Place::At(at) => at.iter().any(|a| a.area == area),
        Place::None(_) => false,
    };
    let mut out = format!("{} is not built yet. Until then:\n", area.name());
    for e in ENTRIES.iter().filter(here) {
        out.push_str(&format!("  ordo {}\n", e.usage));
    }
    Some(out)
}

/// A line in words; quotes keep spaces.
fn split(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => out.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    if let Some(q) = quote {
        return Err(format!("a {q} is not closed"));
    }
    out.extend(word);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use clap::{Arg, ArgAction};

    use super::*;
    use crate::keys::PANES;
    use crate::testing::{draw, plain};

    /// A command line of the same shape; `ordo-cli` tests the table against the real one.
    fn root() -> Command {
        let flag = |name: &'static str| Arg::new(name).long(name).action(ArgAction::SetTrue);
        let option = |name: &'static str| Arg::new(name).long(name);
        Command::new("ordo")
            .arg(option("project").global(true))
            .subcommand(Command::new("prune").about("Offers old runs"))
            .subcommand(
                Command::new("schema")
                    .arg(Arg::new("name"))
                    .arg(flag("write")),
            )
            .subcommand(
                Command::new("log")
                    .arg(Arg::new("id").required(true))
                    .arg(option("step").default_value("1")),
            )
            .subcommand(Command::new("approve").arg(Arg::new("id")))
            .subcommand(Command::new("start").arg(Arg::new("pipeline")))
            .subcommand(
                Command::new("submit")
                    .subcommand(Command::new("block").arg(Arg::new("file").required(true))),
            )
    }

    fn enter(line: &str) -> String {
        let mut p = Palette::new(root());
        p.insert(line);
        match p.enter() {
            Went::To { entry, .. } => format!("to {}", entry.usage),
            Went::Says(text) => text,
            Went::Completed => format!("now {}", p.line()),
        }
    }

    #[test]
    fn a_line_is_read_as_the_command_line_reads_it() {
        assert_eq!(enter("pru"), "now prune ");
        assert_eq!(enter(":ordo log"), enter("log"));
        assert_eq!(enter("log"), "to log <id>");
        assert_eq!(enter("log r-1 --step 2"), "to log <id>");
        assert_eq!(enter("approve"), "to approve");
        assert_eq!(enter("approve s-1"), "to approve <sub-id>");
        assert!(enter("prune").contains("7 Health is not built yet; use ordo prune"));
        assert!(enter("log r-1 --nope").contains("unexpected argument '--nope'"));
        assert!(enter("log --step 2").contains("required arguments"));
        assert!(enter("prune --help").contains("Offers old runs"));
        assert!(enter("start x").contains("close the console and use ordo start"));
        assert_eq!(enter("submit block x"), "to submit block <file>");
        assert_eq!(enter("xyz"), "no ordo command \"xyz\"");
        assert_eq!(enter("log 'r-1"), "a ' is not closed");
    }

    #[test]
    fn what_has_no_place_says_why_and_a_project_is_never_ignored() {
        let says = enter("schema record --write");
        assert_eq!(says, "ordo schema --write: command line only (D117)");
        assert!(enter("log r-1 --project x").contains("9 Settings is not built yet"));
    }

    #[test]
    fn quotes_keep_a_value_together() {
        let words = split("start x --input 'a=b c' --input \"d='e'\" ''");
        let want = ["start", "x", "--input", "a=b c", "--input", "d='e'", ""];
        assert_eq!(words.unwrap_or_default(), want);
    }

    #[test]
    fn the_keys_of_every_place_are_keys_of_a_pane_there() {
        for entry in ENTRIES {
            let Place::At(all) = entry.place else {
                continue;
            };
            assert!(!all.is_empty(), "{}", entry.usage);
            for at in all {
                let here = PANES.iter().filter(|p| p.area == at.area);
                let known: Vec<_> = here.flat_map(|p| p.keys).collect();
                for key in at.keys.split(' ').filter(|k| !k.is_empty()) {
                    let has = known.iter().any(|h| h.keys.split(' ').any(|k| k == key));
                    assert!(has, "{}: {key}", entry.usage);
                }
            }
        }
    }

    #[test]
    fn a_part_that_is_not_built_names_its_commands_d126() {
        let text = meanwhile(Area::Tab(Tab::Obligations)).unwrap_or_default();
        assert!(text.contains("\n  ordo dismiss <name>\n"), "{text}");
        assert_eq!(meanwhile(Area::Palette), None);
    }

    #[test]
    fn it_lists_what_the_typed_command_can_be() {
        let mut p = Palette::new(root());
        p.insert("lo");
        insta::assert_snapshot!(draw(100, 10, |f| p.draw(f, f.area(), plain())));
        p.insert("g r-1 --step 2");
        assert_eq!(p.list.selected(), Some("log <id>"));
        p.erase();
        assert_eq!(p.line(), "log r-1 --step ");
    }
}
