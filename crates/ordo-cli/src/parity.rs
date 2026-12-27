//! Parity of the console with the command line (D115): the palette's table against clap,
//! `docs/console.md` against the palette's table, and the fields that the JSON forms and the
//! records can have against their rows there. A command, an argument or a field that the console
//! has no place for fails here.

use std::collections::{BTreeMap, BTreeSet};

use clap::{Arg, Command, CommandFactory};
use ordo_model::facts::field_names;
use ordo_tui::area::Area;
use ordo_tui::palette::{ENTRIES, Entry, Mode, Place, words};

use crate::Cli;

fn root() -> Command {
    Cli::command()
}

/// The rows of the table under `## <title>` in docs/console.md, as cells.
fn table(title: &str) -> Vec<Vec<String>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/console.md");
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    let section = text
        .split("\n## ")
        .find(|s| s.lines().next() == Some(title));
    let section = section.unwrap_or_else(|| panic!("no section {title:?}"));
    let rows = section.lines().filter(|l| l.starts_with("| "));
    let cells = |l: &str| {
        // `\|` is a bar in a cell.
        let l = l.trim_matches('|').replace("\\|", "\u{0}");
        let cell = |c: &str| c.trim().replace('\u{0}', "|");
        l.split('|').map(cell).collect()
    };
    rows.skip(1).map(cells).collect()
}

fn command<'a>(root: &'a Command, path: &[String]) -> Option<&'a Command> {
    path.iter()
        .try_fold(root, |at, name| at.find_subcommand(name))
}

fn all_commands(at: &Command, path: &[String], out: &mut Vec<Vec<String>>) {
    for sub in at.get_subcommands() {
        let path = [path, &[sub.get_name().to_owned()]].concat();
        out.push(path.clone());
        all_commands(sub, &path, out);
    }
}

#[test]
fn every_command_and_argument_has_a_palette_entry() {
    let root = root();
    let mut commands = vec![Vec::new()];
    all_commands(&root, &[], &mut commands);
    assert!(commands.len() > 20);
    let entries: Vec<_> = ENTRIES.iter().map(|e| words(&root, e.usage)).collect();
    for path in commands {
        let at = command(&root, &path).unwrap_or_else(|| panic!("{path:?}"));
        let group = at.has_subcommands();
        let here: Vec<_> = entries.iter().filter(|w| w.path == path).collect();
        assert!(group || !here.is_empty(), "no entry for {path:?}");
        for arg in at.get_arguments().filter(|a| a.get_id() != "help") {
            let named = arg.get_long();
            let has = |w: &&&ordo_tui::palette::Words| match named {
                Some(name) => w.flag.as_deref() == Some(name),
                None => w.value,
            };
            assert!(here.iter().any(|w| has(&w)), "no entry for {path:?} {arg}");
        }
    }
}

#[test]
fn every_palette_entry_is_a_command() {
    let root = root();
    for e in ENTRIES {
        let at = words(&root, e.usage);
        let of = command(&root, &at.path).unwrap_or_else(|| panic!("{}", e.usage));
        let has = |f: &dyn Fn(&Arg) -> bool| of.get_arguments().any(f);
        match &at.flag {
            Some(flag) if flag == "help" || flag == "version" => {}
            Some(flag) => assert!(has(&|a| a.get_long() == Some(flag)), "{}", e.usage),
            None if at.value => assert!(has(&|a| a.is_positional()), "{}", e.usage),
            None => {}
        }
        assert!(at.flag.is_some() || !of.has_subcommands(), "{}", e.usage);
    }
}

#[test]
fn an_entrys_mode_is_the_commands_agent_mode() {
    let root = root();
    for e in ENTRIES.iter().filter(|e| e.mode != Mode::All) {
        let path = words(&root, e.usage).path;
        let Some(of) = command(&root, &path).filter(|_| !path.is_empty()) else {
            continue;
        };
        let help = of.get_after_help().map(ToString::to_string);
        let agent = if e.mode == Mode::Interactive {
            "Agent: interactive"
        } else {
            "Agent: safe"
        };
        assert_eq!(help.as_deref(), Some(agent), "{}", e.usage);
    }
}

#[test]
fn the_matrix_has_exactly_the_palettes_entries() {
    let doc = table("Commands and arguments");
    let doc = doc.iter().map(|r| r[..3].join(" | "));
    let row = |e: &Entry| {
        let mode = e.mode.as_str();
        format!("`ordo {}` | {mode} | {}", e.usage, e.place())
    };
    let (doc, table): (Vec<_>, Vec<_>) = (doc.collect(), ENTRIES.iter().map(row).collect());
    for row in &table {
        assert!(doc.contains(row), "docs/console.md lacks:\n{row}");
    }
    assert_eq!(doc, table);
}

#[test]
fn an_exception_to_parity_is_in_the_list_of_what_is_not_in_the_console() {
    let list = table("Not in the console");
    for e in ENTRIES {
        let Place::None(why) = e.place else {
            continue;
        };
        let item = format!("`ordo {}`", e.usage);
        let row = list.iter().find(|r| r[0] == item);
        let row = row.unwrap_or_else(|| panic!("{item} is not in the list"));
        assert!(row[1].starts_with(why), "{row:?}");
    }
}

/// The places in a cell: the parts between `; ` outside brackets.
fn places(cell: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    for c in cell.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out.iter().map(|p| p.trim().to_owned()).collect()
}

#[test]
fn every_other_row_of_the_matrix_starts_its_places_with_a_part_of_the_console() {
    let mut rows = 0;
    for (title, column) in [
        ("Environment and files", 1),
        ("Exit codes", 2),
        ("Diagnostics on stderr", 1),
        ("Queue, run and step states", 1),
        ("record.json (record_schema 1)", 1),
        ("status --json", 1),
        ("wait --json and status <id> --json", 1),
        ("doctor --json", 1),
        ("Prompts", 1),
    ] {
        for row in table(title) {
            rows += 1;
            let cell = &row[column];
            for place in places(cell) {
                let known = Area::of_place(&place).is_some() || place.starts_with("none (D132)");
                assert!(known, "{title}: {}: {place:?}", row[0]);
            }
        }
    }
    assert!(rows > 100, "{rows}");
}

/// The field names in the first cells of a table: `a[].b`, `c` is `a.b` and `a.c`. A bare name
/// is next to the last full one, else under one of its parents.
fn documented(title: &str, known: &BTreeSet<String>) -> BTreeSet<String> {
    documented_in(&table(title), title, known)
}

fn documented_in(rows: &[Vec<String>], title: &str, known: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for row in rows {
        if row[0].starts_with("derived") || row[0].starts_with("`events.jsonl`") {
            continue;
        }
        let mut parent = String::new();
        for name in row[0].split('`').skip(1).step_by(2) {
            let name = name.replace("[]", "").replace(".<name>", "");
            if known.contains(&name) && name.contains('.') {
                parent = name.rsplit_once('.').map_or("", |(p, _)| p).to_owned();
            }
            let mut at = Some(parent.as_str());
            let mut found = None;
            while let Some(p) = at {
                let full = if p.is_empty() {
                    name.clone()
                } else {
                    format!("{p}.{name}")
                };
                if known.contains(&full) {
                    found = Some(full);
                    break;
                }
                at = match p.rsplit_once('.') {
                    Some((up, _)) => Some(up),
                    None if p.is_empty() => None,
                    None => Some(""),
                };
            }
            let found = found.unwrap_or_else(|| panic!("{title}: no field {name:?}"));
            assert!(out.insert(found.clone()), "{title}: {found} is there twice");
        }
    }
    out
}

/// The fields without a row. A field has one when it is named, when all that it holds is, or
/// when only what holds it is named, and nothing next to it.
fn missing(known: &BTreeSet<String>, named: &BTreeSet<String>) -> Vec<String> {
    let above = |f: &str| f.rsplit_once('.').map(|(p, _)| p.to_owned());
    let mut below: BTreeMap<Option<String>, Vec<&String>> = BTreeMap::new();
    for f in known {
        below.entry(above(f)).or_default().push(f);
    }
    let holds_named = |f: &str| {
        let inside = format!("{f}.");
        named.iter().any(|n| n.starts_with(&inside))
    };
    let whole = |f: &str| {
        let mut at = above(f);
        while let Some(p) = at {
            if holds_named(&p) {
                return false;
            }
            if named.contains(&p) {
                return true;
            }
            at = above(&p);
        }
        false
    };
    let has = |f: &&String| named.contains(*f) || holds_named(f) || whole(f);
    known.iter().filter(|f| !has(f)).cloned().collect()
}

#[test]
fn every_field_that_the_json_forms_and_a_record_can_have_has_a_row() {
    for (of, title) in [
        ("record", "record.json (record_schema 1)"),
        ("status", "status --json"),
        ("wait", "wait --json and status <id> --json"),
        ("doctor", "doctor --json"),
    ] {
        // A finally step has the fields of a step, and its rows.
        let known = field_names(of).into_iter();
        let known: BTreeSet<_> = known
            .filter(|f| f.split('.').next() != Some("finally"))
            .collect();
        assert!(known.len() > 8, "{of}");
        let named = documented(title, &known);
        assert_eq!(missing(&known, &named), Vec::<String>::new(), "{of}");
    }
}

#[test]
fn a_records_field_is_documented_in_the_tab_that_draws_it() {
    let known = field_names("record").into_iter().collect();
    let mut n = 0;
    for row in table("record.json (record_schema 1)") {
        let of = documented_in(std::slice::from_ref(&row), "record.json", &known);
        for field in of {
            n += 1;
            let tab = ordo_tui::record::tab_of(&field).title();
            let place = format!("record view · {tab}");
            assert!(row[1].starts_with(&place), "{field}: {place}: {}", row[1]);
        }
    }
    assert!(n > 90, "{n}");
}

#[test]
fn the_rows_of_the_json_lists_name_every_field_of_an_item() {
    let doc = table("Commands and arguments");
    for of in ["executors", "pipelines", "runs"] {
        let row = doc.iter().find(|r| r[0] == format!("`ordo {of} --json`"));
        let row = row.unwrap_or_else(|| panic!("{of}"));
        let fields = field_names(of);
        let items = fields.iter().filter_map(|f| f.rsplit_once('.'));
        let mut n = 0;
        for (_, name) in items {
            n += 1;
            let mut words = row[3].split(|c: char| !(c.is_alphanumeric() || c == '_'));
            assert!(words.any(|w| w == name), "{of}: {name}");
        }
        assert!(n > 3, "{of}");
    }
}

#[test]
fn missing_finds_a_field_next_to_named_ones_and_not_what_a_whole_row_covers() {
    let set = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    let known = set(&["a", "a.b", "a.c", "d", "d.e", "d.e.f"]);
    assert_eq!(missing(&known, &set(&["a.b", "d"])), ["a.c"]);
    assert_eq!(missing(&known, &set(&["a", "a.b", "d.e"])), ["a.c"]);
    assert_eq!(missing(&known, &set(&["a"])), ["d", "d.e", "d.e.f"]);
}

#[test]
fn the_help_of_schema_names_every_schema() {
    let root = root();
    let schema = root.find_subcommand("schema");
    let name = schema.and_then(|c| c.get_positionals().next());
    let help = name.and_then(Arg::get_help).map(ToString::to_string);
    let help = help.unwrap_or_default();
    for name in ordo_model::SCHEMA_NAMES {
        assert!(help.contains(name), "{name}: {help}");
    }
}

/// The rules that doctor prints name the top-level commands only, so a group has one mode.
#[test]
fn every_command_has_an_agent_mode_and_a_group_has_that_of_its_commands() {
    let root = root();
    let mut all = Vec::new();
    all_commands(&root, &[], &mut all);
    let mode = |path: &[String]| {
        let of = command(&root, path).and_then(Command::get_after_help);
        of.map(ToString::to_string).unwrap_or_default()
    };
    for path in &all {
        let own = mode(path);
        assert!(
            ["Agent: safe", "Agent: interactive"].contains(&own.as_str()),
            "{path:?}: {own}"
        );
        assert_eq!(own, mode(&path[..1]), "{path:?}");
    }
    let known = ordo_tui::commands::commands(&root);
    let top = root.get_subcommands().count();
    assert_eq!(known.safe.len() + known.interactive.len(), top);
}
