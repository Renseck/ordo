//! 9 Settings (spec 17.3): the project and the state dir with their sources, the projects this
//! state dir knows, and the view defaults of `console.toml` (D106, D108).

use std::path::PathBuf;
use std::sync::Arc;

use clap::ArgMatches;
use ordo_operator::facts::{KnownProject, Lock, Places};
use ordo_operator::supervisor::Supervisor;
use ordo_operator::view::{KEYS, Key, View, ViewFile};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::board::{Act, Board, LineFor, Lines, Look, Tabbed};
use crate::items::{Item, Items};
use crate::list::{Cell, Column};
use crate::theme::Theme;
use crate::token::{Mark, Token};

/// The tab as the human left it.
pub(crate) struct SettingsTab {
    items: Items,
    file: ViewFile,
    /// How the project was found.
    found: String,
    /// Which reading of the known projects is wanted: one per opening and per `r` (D106).
    reading: u64,
    known: Vec<KnownProject>,
}

const COLUMNS: [Column; 4] = [
    Column {
        title: "part",
        width: Some(16),
    },
    Column {
        title: "name",
        width: Some(24),
    },
    Column {
        title: "from or state",
        width: Some(24),
    },
    Column {
        title: "value",
        width: None,
    },
];

const PROJECT: &str = "project";
const STATE: &str = "state dir";
const KNOWN: &str = "known projects";
const VIEW: &str = "view defaults";

fn item(part: &'static str, name: &str, from: Cell, value: &str, text: String) -> Item {
    let cell = |t: &str| Cell::Text(t.to_owned());
    Item {
        id: format!("{part} {name}"),
        part,
        cells: vec![cell(part), cell(name), from, cell(value)],
        text,
    }
}

impl SettingsTab {
    pub(crate) fn new(file: ViewFile, found: String) -> SettingsTab {
        SettingsTab {
            items: Items::default(),
            file,
            found,
            reading: 0,
            known: Vec::new(),
        }
    }

    pub(crate) fn view(&self) -> View {
        self.file.view()
    }

    /// The file, with what is not saved of it.
    pub(crate) fn file(&self) -> &ViewFile {
        &self.file
    }

    /// The file as it was just saved.
    pub(crate) fn saved(&mut self, file: ViewFile) {
        self.file = file;
    }

    /// Reads the known projects again: the locks are looked at once, never in a loop (D122).
    pub(crate) fn look(&mut self) {
        self.reading += 1;
    }

    pub(crate) fn reading(&self) -> u64 {
        self.reading
    }

    pub(crate) fn update(&mut self, supervisor: &Supervisor, places: Option<&Arc<Places>>) {
        let session = supervisor.session();
        let project = session.project();
        let mut all = Vec::new();
        let root = project.root.display().to_string();
        let mut out = Lines::default();
        out.add("project", &project.config.id);
        out.add("name", &project.config.name);
        out.add("directory", &root);
        out.add("found by", &self.found);
        out.0
            .push_str("Enter goes to the project in another directory, as --project names it.\n");
        let from = Cell::Text(self.found.clone());
        all.push(item(PROJECT, &project.config.id, from, &root, out.0));
        state_dir(&mut all, session.store().dir(), places);
        self.known = places.map(|p| p.known.clone()).unwrap_or_default();
        for (n, k) in self.known.iter().enumerate() {
            all.push(known(n, k));
        }
        if let Some(why) = places.and_then(|p| p.error.as_ref()) {
            let mark = Cell::Mark(Mark {
                token: Token::Integrity,
                word: "unreadable",
            });
            let mut out = Lines::default();
            out.add("cannot be read", why);
            all.push(item(KNOWN, "(projects directory)", mark, why, out.0));
        }
        all.extend(KEYS.iter().map(|k| self.key_item(k)));
        self.items.set(all);
    }

    fn key_item(&self, key: &Key) -> Item {
        let (value, from) = self.file.value(key);
        let mut out = Lines::default();
        out.add(key.name, key.about);
        out.add("value", &format!("{value}   from {}", from.as_str()));
        out.add("default", key.default);
        let can = match key.values {
            [] => "a number above 0".to_owned(),
            all => all.join(", "),
        };
        out.add("can be", &can);
        out.add("file", &self.path());
        out.0
            .push_str("Enter changes it for this session, S saves, u undoes what is not saved.\n");
        let from = Cell::Text(from.as_str().to_owned());
        item(VIEW, key.name, from, &value, out.0)
    }

    fn path(&self) -> String {
        let path = self.file.path.as_ref().map(|p| p.display().to_string());
        path.unwrap_or_else(|| "none: the environment names no place for it".to_owned())
    }

    fn default_key(&self) -> Option<&'static Key> {
        let name = self.items.selected()?.id.strip_prefix(VIEW)?.trim();
        KEYS.iter().find(|k| k.name == name)
    }

    /// The next value of the selected key, or a line to type it in.
    pub(crate) fn step(&mut self) -> Option<Act> {
        let key = self.default_key()?;
        if key.values.is_empty() {
            return Some(Act::Ask(LineFor::Number));
        }
        let now = self.file.value(key).0;
        let at = key.values.iter().position(|v| *v == now);
        let next = key.values[at.map_or(0, |at| (at + 1) % key.values.len())];
        self.file.change(key, next).err().map(Act::Say)
    }
}

fn state_dir(all: &mut Vec<Item>, dir: &std::path::Path, places: Option<&Arc<Places>>) {
    let mut out = Lines::default();
    out.add("this project's", &dir.display().to_string());
    let Some(p) = places else {
        let value = dir.display().to_string();
        all.push(item(
            STATE,
            "root",
            Cell::Text(String::new()),
            &value,
            out.0,
        ));
        return;
    };
    out.add("root", &p.root);
    out.add("from", &p.how);
    let from = Cell::Text(p.how.clone());
    match &p.next {
        Ok((root, how)) if *root != p.root => {
            out.add("the next start", &format!("{root}   from {how}"));
        }
        Ok(_) => {}
        Err(why) => out.add("the next start", &format!("REFUSED: {why}")),
    }
    out.0.push_str(
        "It stays the same while a console runs; a change applies at the next start (D106).\n",
    );
    all.push(item(STATE, "root", from, &p.root, out.0));
    let override_dir = p.override_dir.as_deref().unwrap_or("not set");
    let mut out = Lines::default();
    out.add("ORDO_STATE_DIR", override_dir);
    out.0.push_str("It is not changed here.\n");
    let none = || Cell::Text(String::new());
    all.push(item(STATE, "ORDO_STATE_DIR", none(), override_dir, out.0));
    let config = p.user_config.as_deref().unwrap_or("none");
    let mut out = Lines::default();
    out.add("user config", config);
    let set = p.user_state_dir.as_deref().unwrap_or("not set");
    out.add("state_dir in it", set);
    out.0.push_str("ordo does not write it.\n");
    all.push(item(STATE, "user config", none(), config, out.0));
}

fn known(n: usize, k: &KnownProject) -> Item {
    let (token, word, about) = match &k.lock {
        Lock::Here => (Token::Succeeded, "this console", None),
        Lock::Running => (Token::Running, "a client runs", None),
        Lock::Free => (Token::Queued, "no client runs", None),
        Lock::Unknown(why) => (Token::Integrity, "not known", Some(why)),
    };
    let mut out = Lines::default();
    out.add("project", &k.id);
    out.add("directory", &k.root);
    out.add("client", word);
    if let Some(why) = about {
        out.add("why", why);
    }
    out.0
        .push_str("As it was when this tab was opened; r looks again. Enter goes there.\n");
    let mut item = item(
        KNOWN,
        &k.id,
        Cell::Mark(Mark { token, word }),
        &k.root,
        out.0,
    );
    // Two clones have one id.
    item.id = format!("{KNOWN} {n}");
    item
}

impl Tabbed for SettingsTab {
    fn board(&mut self) -> &mut Board {
        &mut self.items.board
    }

    fn show_pane(&mut self, name: &'static str) {
        self.items.show(name);
    }

    fn select(&mut self, id: &str) -> bool {
        self.items.select(id)
    }

    fn enter(&self) -> Option<Act> {
        let i = self.items.selected()?;
        match i.part {
            PROJECT => Some(Act::Ask(LineFor::Project)),
            STATE => Some(Act::Say(
                "the state dir is set in the user config or ORDO_STATE_DIR, for the next start"
                    .to_owned(),
            )),
            KNOWN => {
                let n: Option<usize> = i.id.strip_prefix(KNOWN)?.trim().parse().ok();
                let k = self.known.get(n?)?;
                if k.root.is_empty() {
                    let why = "its directory is not known; Enter on the project line takes one";
                    return Some(Act::Say(why.to_owned()));
                }
                let root = PathBuf::from(&k.root);
                if !root.is_absolute() {
                    let why = format!("{:?} is not absolute, so it is no folder's (D182)", k.root);
                    return Some(Act::Say(why));
                }
                Some(Act::Switch(root))
            }
            _ => Some(Act::Change),
        }
    }

    fn key(&mut self, key: char) -> Option<Option<Act>> {
        Some(match key {
            'S' if !self.file.is_changed() => {
                Some(Act::Say("nothing was changed in this session".to_owned()))
            }
            'S' => Some(Act::Save),
            'u' => {
                self.file.undo();
                Some(Act::Say("back to the values of the file".to_owned()))
            }
            'D' => {
                let mut text = String::from("schema = 1\n");
                for k in &KEYS {
                    let line = format!("{} = {}", k.name, k.default);
                    text.push_str(&format!("{line:<28} # {}\n", k.about));
                }
                Some(Act::Read("the defaults of console.toml".to_owned(), text))
            }
            'r' => {
                self.look();
                Some(Act::Say("the known projects are read again".to_owned()))
            }
            _ => return None,
        })
    }

    fn typed(&mut self, what: LineFor, text: &str) -> Result<(), String> {
        match (what, self.default_key()) {
            (LineFor::Filter, _) => self.board().filter(text),
            (LineFor::Number, Some(key)) if !text.trim().is_empty() => {
                self.file.change(key, text.trim())?;
            }
            _ => {}
        }
        Ok(())
    }

    fn given(&mut self, args: &ArgMatches) -> Result<Option<Act>, String> {
        // A flag of another command: what that would show is of the other project.
        let project = args.try_get_one::<std::path::PathBuf>("project");
        Ok(project.ok().flatten().map(|_| {
            Act::Say("a console shows one project; Enter here goes to another".to_owned())
        }))
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, theme: Theme) {
        let mut title = "Settings".to_owned();
        if self.file.is_changed() {
            title.push_str(&format!(" {} NOT SAVED; S saves", theme.dot()));
        }
        let look = Look {
            title,
            columns: &COLUMNS,
            empty: "nothing",
            entry: "",
        };
        self.items.board.draw(f, area, look, theme);
    }
}
