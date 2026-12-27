//! 8 Tools (spec 17.3): `ordo validate` of a file or of typed text, the schemas, the exit codes,
//! the help of every command and what a Claude Code session is told. Nothing here executes anything.

use std::sync::Arc;

use clap::{ArgMatches, Command};
use ordo_operator::Exit;
use ordo_operator::facts::Kind;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, LineFor, Lines, Look, Tabbed};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::read::{Defined, Validate, Validated};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// The tab as the human left it.
#[derive(Default)]
pub(crate) struct ToolsTab {
    items: Items,
    /// The kind that is set; `None`: found from the text (D53).
    kind: Option<Kind>,
    /// What is to be validated, until its result is there.
    asked: Option<Arc<Validate>>,
    /// The last result.
    last: Option<Arc<Validated>>,
    /// What was validated last, for another kind.
    of: Option<(Option<String>, String)>,
    n: u64,
}

const COLUMNS: [Column; 4] = [
    Column {
        title: "part",
        width: Some(12),
    },
    Column {
        title: "name",
        width: Some(40),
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

const VALIDATE: &str = "validate";
const SCHEMAS: &str = "schemas";
const EXITS: &str = "exit codes";
const COMMANDS: &str = "commands";
const CLAUDE: &str = "claude";
const RESULT: &str = "validate result";
/// The project config, as every definitions tree has it.
const CONFIG: &str = ".ordo/project.toml";
const KINDS: [Option<Kind>; 5] = [
    None,
    Some(Kind::Block),
    Some(Kind::Start),
    Some(Kind::Pipeline),
    Some(Kind::Project),
];

fn item(part: &'static str, name: &str, state: Cell, detail: &str, text: String) -> Item {
    let cell = |t: &str| Cell::Text(t.to_owned());
    Item {
        id: format!("{part} {name}"),
        part,
        cells: vec![cell(part), cell(name), state, cell(detail)],
        text,
    }
}

fn no_state() -> Cell {
    Cell::Text(String::new())
}

impl ToolsTab {
    pub(crate) fn update(
        &mut self,
        defined: Option<&Arc<Defined>>,
        validated: Option<&Arc<Validated>>,
        root: &Command,
        context: &[String],
    ) {
        let Some(defined) = defined else {
            self.items.unread();
            return;
        };
        let answer = |v: &&Arc<Validated>| self.asked.as_ref().is_some_and(|a| a.n == v.n);
        if let Some(v) = validated.filter(answer) {
            self.last = Some(Arc::clone(v));
            self.asked = None;
        }
        let mut all = vec![self.result()];
        all.extend(files(defined));
        for name in ordo_model::SCHEMA_NAMES {
            let text = ordo_model::schema_json(name).unwrap_or_default();
            let detail = format!("{} lines; Enter shows it", text.lines().count());
            all.push(item(SCHEMAS, name, no_state(), &detail, text));
        }
        for (exit, meaning) in Exit::TABLE {
            let code = exit.code().to_string();
            let text = format!("{code}  {meaning}\n{}\n", Exit::GAPS);
            all.push(item(EXITS, &code, no_state(), meaning, text));
        }
        commands(&mut all, root, "");
        let detail = "the lines that a Claude Code session starts with";
        let text = format!("{}\n", context.join("\n"));
        all.push(item(CLAUDE, "context", no_state(), detail, text));
        self.items.set(all);
    }

    /// What is to be read for the tab.
    pub(crate) fn wants(&self) -> Option<Arc<Validate>> {
        self.asked.clone()
    }

    /// Validates `text`, or the file of that name.
    pub(crate) fn validate(&mut self, file: Option<String>, text: String) {
        self.n += 1;
        self.of = Some((file.clone(), text.clone()));
        self.asked = Some(Arc::new(Validate {
            n: self.n,
            file,
            text,
            kind: self.kind,
        }));
        self.items.board.filter("");
        self.items.select(RESULT);
    }

    fn result(&self) -> Item {
        let mut out = Lines::default();
        let kind = self.kind.map_or("found from the text", Kind::as_str);
        out.add("kind", kind);
        let (state, detail) = match (&self.asked, &self.last) {
            (Some(a), _) => (Cell::Mark(Token::Running.into()), a.name().to_owned()),
            (None, None) => {
                out.0
                    .push_str("v validates a file, p what you type or paste, Enter one of the definitions below.\n");
                (no_state(), "nothing was validated yet".to_owned())
            }
            (None, Some(v)) => {
                let (token, word) = match v.exit {
                    Exit::Ok => (Token::Succeeded, "valid"),
                    _ => (Token::Failed, "NOT VALID"),
                };
                out.add("validated", &v.name);
                out.add("read as", v.kind.map_or("not read", Kind::as_str));
                out.add("exit code", &v.exit.code().to_string());
                for line in &v.lines {
                    out.0.push_str(&format!("{line}\n"));
                }
                (Cell::Mark(Mark { token, word }), v.name.clone())
            }
        };
        item(VALIDATE, "result", state, &detail, out.0)
    }
}

/// The definitions, to pick one.
fn files(defined: &Defined) -> Vec<Item> {
    let read = defined.read.as_ref().ok();
    let pipelines = read.and_then(|d| d.pipelines.as_ref().ok());
    let pipelines = pipelines.iter().flat_map(|p| &p.pipelines);
    let paths = std::iter::once(CONFIG).chain(pipelines.map(|p| p.path.as_str()));
    let one = |path| {
        let mut out = Lines::default();
        out.add("file", path);
        out.0
            .push_str("Enter validates it as it is in the working tree.\n");
        item(VALIDATE, path, no_state(), "Enter validates it", out.0)
    };
    paths.map(one).collect()
}

/// `command` and all below it, each with its long help.
fn commands(all: &mut Vec<Item>, command: &Command, above: &str) {
    let name = format!("{above}{}", command.get_name());
    // The usage line names the whole command, as `--help` does.
    let mut own = command.clone().bin_name(&name);
    let about = command.get_about().map(ToString::to_string);
    let help = own.render_long_help().to_string();
    let about = about.unwrap_or_default();
    all.push(item(COMMANDS, &name, no_state(), &about, help));
    for sub in command.get_subcommands() {
        commands(all, sub, &format!("{name} "));
    }
}

impl Tabbed for ToolsTab {
    fn board(&mut self) -> &mut Board {
        &mut self.items.board
    }

    fn show_pane(&mut self, name: &'static str) {
        self.items.show(name);
    }

    /// A schema is what a command names here.
    fn select(&mut self, id: &str) -> bool {
        self.items.select(&format!("{SCHEMAS} {id}"))
    }

    fn enter(&self) -> Option<Act> {
        let i = self.items.selected()?;
        let name = i.id.strip_prefix(i.part).unwrap_or(&i.id).trim();
        if i.part == VALIDATE && i.id != RESULT {
            return Some(Act::Validate(Some(name.to_owned()), String::new()));
        }
        Some(Act::Read(name.to_owned(), i.text.clone()))
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        match key {
            'v' => Some(Some(Act::Ask(LineFor::Path))),
            'p' => Some(Some(Act::Type)),
            'k' => {
                let at = KINDS.iter().position(|k| *k == self.kind).unwrap_or(0);
                self.kind = KINDS[(at + 1) % KINDS.len()];
                match self.of.clone() {
                    Some((file, text)) => self.validate(file, text),
                    None => _ = self.items.board.select(RESULT),
                }
                Some(None)
            }
            _ => None,
        }
    }

    fn typed(&mut self, what: LineFor, text: &str) -> Result<(), String> {
        let path = text.trim();
        if what == LineFor::Path && !path.is_empty() {
            self.validate(Some(path.to_owned()), String::new());
        }
        Ok(())
    }

    fn given(&mut self, args: &ArgMatches) -> Result<Option<Act>, String> {
        let text = |name: &str| args.try_get_one::<String>(name).ok().flatten().cloned();
        if let Some(kind) = text("kind") {
            self.kind = Some(Kind::parse(&kind).map_err(|f| f.message)?);
        }
        if let Some(file) = text("file") {
            if file == "-" {
                return Ok(Some(Act::Type));
            }
            self.validate(Some(file), String::new());
        }
        let Some(name) = text("name") else {
            return Ok(None);
        };
        let known = ordo_model::SCHEMA_NAMES.join(", ");
        let none = || format!("no schema {name:?}; known: {known} (exit 12)");
        let schema = ordo_model::schema_json(&name).ok_or_else(none)?;
        Ok(Some(Act::Read(format!("schema {name}"), schema)))
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let kind = self.kind.map_or("found from the text", Kind::as_str);
        let dot = theme.dot();
        let look = Look {
            title: format!("Tools {dot} kind to validate: {kind}"),
            columns: &COLUMNS,
            empty: "the definitions are being read",
            entry: "",
        };
        self.items.board.draw(f, area, look, theme);
    }
}
