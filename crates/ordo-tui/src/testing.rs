//! Drawing on ratatui's test backend, and a console with a test as its human.

use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::{Arg, ArgAction, Command};
use ordo_operator::supervisor::Supervisor;
use ordo_operator::testing::Fixture;
use ordo_operator::view::ViewFile;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, Terminal};

use crate::console::{Console, Setup};
use crate::input::Input;
use crate::quiet::QUIET;
use crate::read::Snapshot;
use crate::theme::Theme;

/// A theme without colours: what the snapshots show has to carry every meaning.
pub(crate) fn plain() -> Theme {
    Theme::new(false, false)
}

/// What one drawing leaves on a screen of this size.
pub(crate) fn cells(width: u16, height: u16, f: impl FnOnce(&mut Frame)) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap_or_else(|e| match e {});
    t.draw(f).unwrap_or_else(|e| match e {});
    t.backend().buffer().clone()
}

/// The same as lines of text.
pub(crate) fn draw(width: u16, height: u16, f: impl FnOnce(&mut Frame)) -> String {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap_or_else(|e| match e {});
    t.draw(f).unwrap_or_else(|e| match e {});
    t.backend().to_string()
}

/// A console on a real session, its human a test.
pub(crate) struct Operated {
    pub(crate) s: Arc<Supervisor>,
    pub(crate) c: Console,
    // Dropped last: the session holds files in it.
    pub(crate) f: Fixture,
}

impl Operated {
    /// With the start screen left behind. `None` without a sh.
    pub(crate) fn new(tag: &str) -> Option<Operated> {
        Operated::with(tag, |_| {})
    }

    /// The same, after `before` changed the project or its state.
    pub(crate) fn with(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
        let mut o = Operated::starting(tag, before)?;
        o.until("start: done");
        o.key(KeyCode::Enter);
        Some(o)
    }

    /// Still on the start screen.
    pub(crate) fn starting(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
        let f = Fixture::new(&format!("tui-{tag}"))?;
        before(&f);
        let s = Arc::new(Supervisor::new(Arc::new(f.session())));
        let c = Console::new(Arc::clone(&s), setup(&f));
        Some(Operated { s, c, f })
    }

    /// Goes on with the console of the project that was switched to, as the loop does.
    pub(crate) fn go_on(&mut self) {
        let next = self.c.successor().unwrap_or_else(|| panic!("no switch"));
        self.c = next;
        self.s = Arc::clone(self.c.supervisor());
    }

    /// The screen as it is now, after a fresh reading.
    pub(crate) fn see(&mut self) -> String {
        self.see_in(140, 40)
    }

    pub(crate) fn see_in(&mut self, width: u16, height: u16) -> String {
        let watching = self.c.watching();
        let seen = Snapshot::read(&self.s, &watching, &Snapshot::default());
        self.c.update(Arc::new(seen));
        let drawn = draw(width, height, |f| self.c.draw(f));
        self.c.shown();
        drawn
    }

    /// The screen once `text` is on it.
    pub(crate) fn until(&mut self, text: &str) -> String {
        self.until_all(&[text])
    }

    /// The screen once all of `texts` are on it at once.
    pub(crate) fn until_all(&mut self, texts: &[&str]) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let seen = self.see();
            if texts.iter().all(|t| seen.contains(t)) {
                return seen;
            }
            assert!(Instant::now() < end, "no {texts:?} in\n{seen}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Types a key after a quiet moment, as a human does; a paste has none between its keys.
    pub(crate) fn key(&mut self, code: KeyCode) {
        self.c.looked(QUIET);
        self.c.input(Input::Key(KeyEvent::from(code)));
    }

    pub(crate) fn ctrl(&mut self, c: char) {
        let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        self.c.looked(QUIET);
        self.c.input(Input::Key(key));
    }

    /// Pastes `text` as a terminal without paste events does: a key at a time, all at once, with
    /// the console drawing in between.
    pub(crate) fn pasted_as_keys(&mut self, text: &str) {
        self.c.looked(QUIET);
        for c in text.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                c => KeyCode::Char(c),
            };
            self.c.input(Input::Key(KeyEvent::from(code)));
            self.see();
        }
    }

    /// Pastes `text` as one event.
    pub(crate) fn pasted(&mut self, text: &str) {
        self.c.looked(QUIET);
        self.c.input(Input::Paste(text.to_owned()));
    }

    /// Takes `sub` and shows its view, its question on the prompt line.
    pub(crate) fn take(&mut self, sub: &str) -> u64 {
        let flow = self.s.take(sub).unwrap_or_else(|f| panic!("{}", f.message));
        self.c.watch(flow, true);
        flow
    }

    /// Types the hash of the document that the prompt line asks about.
    pub(crate) fn approve(&mut self) {
        let asked = self.s.questions().into_iter().find(|a| a.active);
        let sha = asked.and_then(|a| a.question.subject.sha256);
        let sha = sha.unwrap_or_else(|| panic!("no document"));
        self.see();
        self.typed(&sha[..8]);
        self.key(KeyCode::Enter);
    }

    /// Types `text`, a key at a time.
    pub(crate) fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }
}

/// The command line and the view defaults of a test: no colours, and UTC. They are a file of its
/// own; the user's is not looked at.
pub(crate) fn setup(f: &Fixture) -> Setup {
    let path = f.root.join("console.toml");
    if !path.exists() {
        let text = "schema = 1\ncolour = \"never\"\ntime = \"utc\"\n";
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    }
    let view = ViewFile::at(Some(path)).unwrap_or_else(|f| panic!("{}", f.message));
    let flag = |name: &'static str| Arg::new(name).long(name).action(ArgAction::SetTrue);
    let root = Command::new("ordo")
        .version("1.2.3")
        .subcommand(Command::new("schema").arg(Arg::new("name")))
        .subcommand(
            Command::new("validate")
                .about("Check a file")
                .long_about("Check a file\n\nAgent: safe")
                .arg(Arg::new("file").required(true))
                .arg(Arg::new("kind").long("kind")),
        )
        .subcommand(Command::new("doctor").arg(flag("json")))
        .subcommand(Command::new("approve").arg(Arg::new("id")))
        .subcommand(Command::new("prune"))
        .subcommand(Command::new("executors").arg(flag("json")))
        .subcommand(Command::new("dismiss").arg(Arg::new("name").required(true)))
        .subcommand(
            Command::new("start")
                .arg(Arg::new("pipeline").required(true))
                .arg(Arg::new("inputs").long("input").action(ArgAction::Append)),
        )
        .subcommand(
            Command::new("refresh").arg(Arg::new("probes").action(ArgAction::Append).num_args(0..)),
        )
        .subcommand(Command::new("status").arg(Arg::new("id")))
        .subcommand(
            Command::new("claude")
                .subcommand(Command::new("context"))
                .subcommand(Command::new("plugin").arg(flag("check"))),
        )
        .subcommand(
            Command::new("show")
                .arg(Arg::new("id"))
                .arg(flag("json"))
                .arg(flag("output")),
        );
    Setup {
        root,
        view,
        no_color: false,
        dumb: false,
        found: "--project".to_owned(),
        context: vec!["ordo is installed.".to_owned()],
        state_override: None,
    }
}
