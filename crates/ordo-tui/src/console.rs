//! The console (spec 17): what the human sees and types, over the operator library's
//! [`Supervisor`]. It reads no terminal and draws on any [`Frame`]; the program around it gives
//! it input, what was read from disk, and a screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};

use clap::Command;
use ordo_operator::ctx::Source;
use ordo_operator::prompt::Prompt;
use ordo_operator::supervisor::{Cause, FlowView, Supervisor};
use ordo_operator::{CmdResult, Exit, Fail};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::area::Area;
use crate::frame::{Chrome, Header, Tab};
use crate::input::Input;
use crate::keys::{self, Hint, pane_of};
use crate::list::Move;
use crate::palette::{Palette, Went, meanwhile};
use crate::pane::pane;
use crate::read::Snapshot;
use crate::text::Text;
use crate::theme::Theme;
use crate::token::Token;

/// What the program around the console knows.
pub struct Setup {
    /// The command line, for the palette.
    pub root: Command,
    /// How everything is drawn.
    pub theme: Theme,
    /// The value of `ORDO_STATE_DIR` when it is set.
    pub state_override: Option<String>,
}

/// The start sequence, on its own screen (spec 17.5).
struct StartUp {
    /// What it ended with, once it did.
    end: Arc<Mutex<Option<Result<(), Fail>>>>,
    text: Text,
}

impl StartUp {
    /// Begins it on a thread of its own: checks can take long, and the screen shows each.
    fn begin(supervisor: &Arc<Supervisor>) -> StartUp {
        let end = Arc::new(Mutex::new(None));
        let (supervisor, out) = (Arc::clone(supervisor), Arc::clone(&end));
        let put = |end: &Mutex<_>, r| *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        let run = move || {
            let r = catch_unwind(AssertUnwindSafe(|| supervisor.start_up()));
            let r = r.unwrap_or_else(|_| Err(internal("the start sequence panicked")));
            put(&out, r);
        };
        let thread = std::thread::Builder::new().name("start".into()).spawn(run);
        if let Err(e) = thread {
            put(&end, Err(internal(&format!("thread: {e}"))));
        }
        let mut text = Text::default();
        text.follow(true);
        StartUp { end, text }
    }

    fn ended(&self) -> Option<Result<(), Fail>> {
        let end = self.end.lock().unwrap_or_else(PoisonError::into_inner);
        end.clone()
    }
}

fn internal(why: &str) -> Fail {
    Fail::new(Exit::Internal, why.to_owned())
}

/// Something to read over a tab.
struct Reading {
    title: String,
    /// Its pane, for its keys.
    pane: (Area, &'static str),
    text: Text,
}

/// The console.
pub struct Console {
    supervisor: Arc<Supervisor>,
    setup: Setup,
    start: Option<StartUp>,
    tab: Tab,
    reading: Vec<Reading>,
    palette: Option<Palette>,
    typed: Prompt,
    seen: Arc<Snapshot>,
    flows: Vec<FlowView>,
    /// What the console says about the last thing that was done, until Esc or the next one.
    says: Vec<String>,
    /// The screen is too small to show what a key would do (D109).
    small: bool,
    end: Option<CmdResult>,
}

impl Console {
    /// Opens it with the start sequence, which begins now.
    pub fn new(supervisor: Arc<Supervisor>, setup: Setup) -> Console {
        Console {
            start: Some(StartUp::begin(&supervisor)),
            supervisor,
            setup,
            tab: Tab::NeedsYou,
            reading: Vec::new(),
            palette: None,
            typed: Prompt::default(),
            seen: Arc::default(),
            flows: Vec::new(),
            says: Vec::new(),
            small: false,
            end: None,
        }
    }

    /// How it ended, once it did.
    pub fn ended(&self) -> Option<&CmdResult> {
        self.end.as_ref()
    }

    /// Takes in what changed: the flows, and what was last read from disk. Called before every
    /// drawing.
    pub fn update(&mut self, seen: Arc<Snapshot>) {
        self.seen = seen;
        let flows = self.supervisor.flows();
        let before = std::mem::replace(&mut self.flows, flows);
        // One that began and ended since the last time was never seen open; it is told too.
        let told = |id: u64| {
            let mut all = before.iter();
            all.any(|f| f.id == id && f.ended.is_some())
        };
        let done: Vec<_> = self.flows.iter().filter(|f| !told(f.id)).collect();
        let done: Vec<String> = done.into_iter().filter_map(outcome).collect();
        if !done.is_empty() {
            self.says = done;
        }
        let failed = self.start.as_ref().and_then(StartUp::ended);
        if let Some(Err(fail)) = failed {
            self.end = Some(Err(fail));
        }
    }

    fn say(&mut self, text: &str) {
        self.says = text.lines().map(str::to_owned).collect();
    }

    /// Input from the terminal.
    pub fn input(&mut self, input: Input) {
        let (key, paste) = match input {
            Input::Key(key) => (key, None),
            Input::Paste(text) => (KeyEvent::from(KeyCode::Null), Some(text)),
            Input::Resize => return,
        };
        if self.small || self.end.is_some() {
            return;
        }
        if self.start.is_some() {
            self.start_key(key);
        } else if self.palette.is_some() {
            self.palette_key(key, paste);
        } else if !self.reading_key(key) {
            self.global_key(key);
        }
    }

    fn start_key(&mut self, key: KeyEvent) {
        let Some(start) = &mut self.start else {
            return;
        };
        if let Some(to) = movement(key) {
            start.text.go(to);
        } else if is_ctrl_c(key) {
            self.close();
        } else if key.code == KeyCode::Enter && start.ended().is_some() {
            self.start = None;
            self.says.clear();
        }
    }

    fn palette_key(&mut self, key: KeyEvent, paste: Option<String>) {
        let Some(palette) = &mut self.palette else {
            return;
        };
        if let Some(text) = paste {
            palette.insert(&text);
            return;
        }
        if let Some(to) = movement(key) {
            palette.go(to);
            return;
        }
        match key.code {
            KeyCode::Esc => self.palette = None,
            _ if is_ctrl_c(key) => self.palette = None,
            KeyCode::Backspace => palette.erase(),
            KeyCode::Enter => {
                let went = palette.enter();
                self.went(went);
            }
            _ => {
                if let Some(c) = typed_char(key) {
                    palette.insert(c.encode_utf8(&mut [0; 4]));
                }
            }
        }
    }

    fn went(&mut self, went: Went) {
        match went {
            Went::Completed => {}
            Went::Says(text) if text.lines().count() > 4 => {
                self.palette = None;
                self.read("command line", (Area::Palette, "help"), &text);
            }
            Went::Says(text) => {
                self.palette = None;
                self.say(&text);
            }
            Went::To { at, .. } => {
                self.palette = None;
                if let Area::Tab(tab) = at.area {
                    self.open(tab);
                }
            }
        }
    }

    fn read(&mut self, title: &str, pane: (Area, &'static str), text: &str) {
        let title = title.to_owned();
        let mut shown = Text::default();
        shown.set(text);
        let text = shown;
        self.reading.push(Reading { title, pane, text });
    }

    fn open(&mut self, tab: Tab) {
        self.tab = tab;
        self.reading.clear();
    }

    /// A key for what is read over the tab; whether it was one.
    fn reading_key(&mut self, key: KeyEvent) -> bool {
        let Some(reading) = self.reading.last_mut() else {
            return false;
        };
        if let Some(to) = movement(key) {
            reading.text.go(to);
            return true;
        }
        if key.code == KeyCode::Esc {
            self.reading.pop();
            return true;
        }
        false
    }

    fn global_key(&mut self, key: KeyEvent) {
        if is_ctrl_c(key) {
            self.close();
            return;
        }
        if key.code == KeyCode::Esc {
            self.says.clear();
            return;
        }
        match typed_char(key) {
            Some(':') => self.palette = Some(Palette::new(self.setup.root.clone())),
            Some('?') => {
                let text = keys::help(self.setup.theme);
                self.read("keys", (Area::Palette, "help"), &text);
            }
            Some('q') => self.close(),
            Some(c) => {
                if let Some(tab) = Tab::of_key(c) {
                    self.open(tab);
                }
            }
            None => {}
        }
    }

    /// Closes the console, or says what refuses it (D135).
    fn close(&mut self) {
        match self.supervisor.close() {
            Ok(()) => self.end = Some(Ok(Exit::Ok)),
            Err(causes) => self.say(&refused(&causes)),
        }
    }

    fn header(&self) -> Header {
        let session = self.supervisor.session();
        let project = session.project();
        let mut definitions = match &project.source {
            Source::Worktree => "worktree".to_owned(),
            Source::Ref { name, commit, .. } => {
                format!("ref {name}@{}", commit.get(..7).unwrap_or(commit))
            }
        };
        let stale = session.stale().is_some();
        if stale {
            definitions.push_str(" (CANNOT BE READ AGAIN)");
        }
        Header {
            project: project.config.id.clone(),
            path: project.root.display().to_string(),
            definitions,
            stale,
            // A session on a read-only state dir does not open.
            writable: true,
            state_override: self.setup.state_override.clone(),
            counts: self.counts(),
        }
    }

    fn counts(&self) -> Vec<(Token, usize)> {
        let unrepaired = self.supervisor.session().unrepaired().len();
        vec![
            (Token::NeedsYou, self.seen.waiting(&self.supervisor)),
            (Token::Running, self.seen.running()),
            (Token::Blocked, self.seen.blocked()),
            (Token::Obligation, self.seen.obligations()),
            (Token::Integrity, self.seen.health() + unrepaired),
        ]
    }

    /// The keys of the pane that has the focus.
    fn keys(&self) -> Vec<Hint> {
        let (area, name) = if self.start.is_some() {
            (Area::StartUp, "")
        } else if self.palette.is_some() {
            (Area::Palette, "")
        } else if let Some(reading) = self.reading.last() {
            reading.pane
        } else {
            (Area::Tab(self.tab), "")
        };
        if area.not_built().is_some() {
            return keys::unbuilt();
        }
        pane_of(area, name).map(keys::footer).unwrap_or_default()
    }

    /// Draws all of it.
    pub fn draw(&mut self, f: &mut Frame) {
        let theme = self.setup.theme;
        let (header, keys) = (self.header(), self.keys());
        let chrome = Chrome {
            header: &header,
            tab: self.start.is_none().then_some(self.tab),
            keys: &keys,
            says: &self.says,
            asked: None,
            typed: &self.typed,
        };
        let body = chrome.draw(f, theme);
        self.small = body.is_none();
        let Some(body) = body else {
            self.typed.clear();
            return;
        };
        if let Some(start) = &mut self.start {
            let title = match start.ended() {
                None => "start: working",
                Some(_) => "start: done; Enter continues",
            };
            let area = pane(f, body, title, true, theme);
            start.text.set(&self.supervisor.notes());
            start.text.draw(f, area, theme);
            return;
        }
        if let Some(palette) = &mut self.palette {
            palette.draw(f, body, theme);
            return;
        }
        if let Some(reading) = self.reading.last_mut() {
            let area = pane(f, body, &reading.title, true, theme);
            reading.text.draw(f, area, theme);
            return;
        }
        let area = pane(f, body, self.tab.title(), true, theme);
        let mut text = Text::default();
        text.set(&meanwhile(Area::Tab(self.tab)).unwrap_or_default());
        text.draw(f, area, theme);
    }
}

/// How a flow ended, for the line that says so; nothing for one that said it itself.
fn outcome(flow: &FlowView) -> Option<String> {
    let end = flow.ended.as_ref()?;
    let run = flow.run.as_deref();
    let run = run.map(|r| format!(" ({r})")).unwrap_or_default();
    let what = format!("{}{run}: exit {}", flow.kind, end.exit.code());
    let message = end.message.as_deref();
    Some(message.map_or_else(|| what.clone(), |m| format!("{what}: {m}")))
}

/// What refuses a close.
fn refused(causes: &[Cause]) -> String {
    let lines: Vec<String> = causes.iter().map(|c| format!("  {c}")).collect();
    format!("the console stays open:\n{}", lines.join("\n"))
}

/// The move that `key` stands for.
pub(crate) fn movement(key: KeyEvent) -> Option<Move> {
    Some(match key.code {
        KeyCode::Up => Move::Up,
        KeyCode::Down => Move::Down,
        KeyCode::PageUp => Move::PageUp,
        KeyCode::PageDown => Move::PageDown,
        KeyCode::Home => Move::Home,
        KeyCode::End => Move::End,
        _ => return None,
    })
}

/// The character that `key` types. AltGr is Ctrl and Alt together on Windows, and types one.
pub(crate) fn typed_char(key: KeyEvent) -> Option<char> {
    let held = key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT);
    let types = held.is_empty() || held == KeyModifiers::CONTROL | KeyModifiers::ALT;
    match key.code {
        KeyCode::Char(c) if types => Some(c),
        _ => None,
    }
}

pub(crate) fn is_ctrl_c(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
        && matches!(key.code, KeyCode::Char('c' | 'C'))
}

#[cfg(test)]
mod tests;
