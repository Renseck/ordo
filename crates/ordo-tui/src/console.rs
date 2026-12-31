//! The console (spec 17): what the human sees and types, over the operator library's
//! [`Supervisor`]. It reads no terminal and draws on any [`Frame`]; the program around it gives
//! it input, what was read from disk, and a screen.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use clap::{ArgMatches, Command};
use ordo_model::claude::Commands;
use ordo_operator::ctx::{Source, same_folder};
use ordo_operator::human::{Kind, Line};
use ordo_operator::prompt::Prompt;
use ordo_operator::supervisor::{About, Asked, Cause, FlowKind, FlowView, Refused, Supervisor};
use ordo_operator::view::{Clock, Colour, QueueSound, View as Defaults, ViewFile};
use ordo_operator::{CmdResult, Exit, Fail};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::area::Area;
use crate::board::{Act, LineFor, Tabbed, outcome};
use crate::commands::commands;
use crate::flow::{self, FlowPane};
use crate::frame::{Chrome, Header, Tab};
use crate::health::HealthTab;
use crate::input::Input;
use crate::keys::{self, Hint, pane_of};
use crate::list::Move;
use crate::needs::NeedsTab;
use crate::palette::{Palette, Went};
use crate::pane::pane;
use crate::pipelines::PipelinesTab;
use crate::project::ProjectTab;
use crate::prompt::ends_line;
use crate::queue::QueueTab;
use crate::quiet::Quiet;
use crate::read::{Snapshot, Watching};
use crate::record::{RecordTab, RecordView};
use crate::runs::RunsTab;
use crate::settings::SettingsTab;
use crate::status::{PROBES, StatusTab};
use crate::text::Text;
use crate::theme::Theme;
use crate::token::Token;
use crate::tools::ToolsTab;

/// What the program around the console knows.
pub struct Setup {
    /// The command line, for the palette.
    pub root: Command,
    /// The view defaults (D108).
    pub view: ViewFile,
    /// `NO_COLOR` is set (V41).
    pub no_color: bool,
    /// The terminal says that it has no colours (`TERM=dumb`).
    pub dumb: bool,
    /// How the project was found: by its flag, or from the directory ordo was started in.
    pub found: String,
    /// The lines of `ordo claude context`.
    pub context: Vec<String>,
    /// The value of `ORDO_STATE_DIR` when it is set.
    pub state_override: Option<String>,
}

/// What the console keeps for as long as it runs, whichever project it shows.
struct Kept {
    root: Command,
    /// Its commands by agent mode, for what doctor says.
    commands: Arc<Commands>,
    no_color: bool,
    dumb: bool,
    context: Vec<String>,
    state_override: Option<String>,
}

impl Kept {
    fn theme(&self, view: &Defaults) -> Theme {
        let colour = match view.colour {
            Colour::Auto => !self.dumb,
            Colour::Always => true,
            Colour::Never => false,
        };
        Theme::new(colour && !self.no_color, view.ascii)
    }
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

/// What lies over a tab.
enum View {
    /// One flow.
    Flow(Box<FlowPane>),
    Reading(Reading),
    /// A run's record.
    Record(Box<RecordView>),
    /// A text to validate, as it is typed.
    Typed(Text, String),
}

impl View {
    fn go(&mut self, to: Move) {
        match self {
            View::Flow(pane) => pane.go(to),
            View::Reading(reading) => reading.text.go(to),
            View::Record(record) => record.go(to),
            View::Typed(text, _) => text.go(to),
        }
    }
}

/// The console.
pub struct Console {
    supervisor: Arc<Supervisor>,
    setup: Kept,
    view: Defaults,
    clock: Clock,
    theme: Theme,
    start: Option<StartUp>,
    tab: Tab,
    /// The last one is on top, and has the keys.
    views: Vec<View>,
    palette: Option<Palette>,
    /// What is typed in a line of the console's own.
    line: Option<(LineFor, String)>,
    needs: NeedsTab,
    queue: QueueTab,
    runs: RunsTab,
    pipelines: PipelinesTab,
    status: StatusTab,
    project: ProjectTab,
    health: HealthTab,
    tools: ToolsTab,
    settings: SettingsTab,
    /// `console.toml` as it was just written.
    saved: Arc<Mutex<Option<ViewFile>>>,
    typed: Prompt,
    /// The question that keys go to, as the last drawing showed it.
    to: Option<u64>,
    quiet: Quiet,
    seen: Arc<Snapshot>,
    flows: Vec<FlowView>,
    asked: Vec<Asked>,
    /// What the console says about the last thing that was done, until Esc or the next one.
    says: Vec<String>,
    /// The screen is too small to show what a key would do (D109).
    small: bool,
    /// The last drawing was the first of a question.
    fresh: bool,
    /// The flow that was given the terminal, until its step took it and gave it back.
    gives: Option<u64>,
    /// The human chose when the queue's sound plays, and is to hear it.
    plays: bool,
    end: Option<CmdResult>,
    /// The project to go on with.
    next: Option<Supervisor>,
}

impl Console {
    /// Opens it with the start sequence, which begins now.
    pub fn new(supervisor: Arc<Supervisor>, setup: Setup) -> Console {
        let settings = SettingsTab::new(setup.view, setup.found);
        let view = settings.view();
        let setup = Kept {
            commands: Arc::new(commands(&setup.root)),
            root: setup.root,
            no_color: setup.no_color,
            dumb: setup.dumb,
            context: setup.context,
            state_override: setup.state_override,
        };
        Console {
            start: Some(StartUp::begin(&supervisor)),
            supervisor,
            theme: setup.theme(&view),
            clock: Clock::new(view.utc),
            view,
            setup,
            settings,
            saved: Arc::default(),
            tab: Tab::NeedsYou,
            views: Vec::new(),
            palette: None,
            line: None,
            needs: NeedsTab::default(),
            queue: QueueTab::default(),
            runs: RunsTab::new(&view),
            pipelines: PipelinesTab::default(),
            status: StatusTab::default(),
            project: ProjectTab::default(),
            health: HealthTab::default(),
            tools: ToolsTab::default(),
            typed: Prompt::default(),
            to: None,
            quiet: Quiet::default(),
            seen: Arc::default(),
            flows: Vec::new(),
            asked: Vec::new(),
            says: Vec::new(),
            small: false,
            fresh: false,
            gives: None,
            plays: false,
            end: None,
            next: None,
        }
    }

    /// Whether the human went to another project: then [`Console::successor`] is the one to go on with.
    pub fn left(&self) -> bool {
        self.next.is_some()
    }

    /// The console of the project the human went to. Its start sequence begins now, so nothing may
    /// read this one's state dir any more: a clone has the same. It has the command line, the view
    /// defaults and nothing else of this one (D106).
    pub fn successor(&mut self) -> Option<Console> {
        let setup = Setup {
            root: self.setup.root.clone(),
            view: self.settings.file().clone(),
            no_color: self.setup.no_color,
            dumb: self.setup.dumb,
            found: "chosen in the console".to_owned(),
            context: self.setup.context.clone(),
            state_override: self.setup.state_override.clone(),
        };
        let mut next = Console::new(Arc::new(self.next.take()?), setup);
        // What was typed for this one is not for that one.
        next.quiet.start();
        Some(next)
    }

    /// What it is about.
    pub fn supervisor(&self) -> &Arc<Supervisor> {
        &self.supervisor
    }

    fn switch(&mut self, root: &Path) {
        let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
        if same_folder(&root, &self.supervisor.session().project().root) {
            self.say("the console shows this project already");
            return;
        }
        match self.supervisor.switch(&root) {
            Ok(next) => self.next = Some(next),
            Err(Refused::Busy(causes)) => self.say(&refused(&causes)),
            Err(Refused::NotOpened(f)) => {
                let (code, why) = (f.exit.code(), &f.message);
                self.say(&format!("the console stays here: exit {code}: {why}"));
            }
        }
    }

    /// What is to be read for the next [`Snapshot`]: the run the human looks at.
    pub fn watching(&self) -> Watching {
        if let Some(View::Record(record)) = self.views.last() {
            return Watching {
                output: record.watch(),
                record: Some(record.run.clone()),
                ..Watching::default()
            };
        }
        let runs = match self.views.last() {
            Some(View::Flow(pane)) => pane.runs(),
            _ => None,
        };
        let open = |tab| self.start.is_none() && self.tab == tab;
        let selected = || open(Tab::Runs).then(|| self.runs.watch()).flatten();
        let defined = [Tab::Pipelines, Tab::Project, Tab::Health, Tab::Tools];
        Watching {
            output: match runs {
                Some(runs) => runs.watch(self.view.log_tail),
                None => selected(),
            },
            record: None,
            definitions: defined.into_iter().any(open),
            places: open(Tab::Settings).then(|| self.settings.reading()),
            validate: open(Tab::Tools).then(|| self.tools.wants()).flatten(),
            health: open(Tab::Health).then(|| Arc::clone(&self.setup.commands)),
            in_use: open(Tab::Project),
            // 7 Health tells of a refresh history that cannot be read.
            probes: open(Tab::Status) || open(Tab::Health),
            obligations: open(Tab::Status),
        }
    }

    /// When a new entry of the queue plays the sound (spec 17.8).
    pub fn sound(&self) -> QueueSound {
        self.view.queue_sound
    }

    /// Whether to play it now: the human just changed when it plays. True once per change.
    pub fn plays(&mut self) -> bool {
        std::mem::take(&mut self.plays)
    }

    /// Whether the start sequence is over: only then may the state dir be read again and again.
    pub fn started(&self) -> bool {
        let start = self.start.as_ref();
        start.is_none_or(|s| s.ended().is_some())
    }

    /// How it ended, once it did.
    pub fn ended(&self) -> Option<&CmdResult> {
        self.end.as_ref()
    }

    /// Takes in what changed: the flows, their questions, and what was last read from disk.
    /// Called before every drawing.
    pub fn update(&mut self, seen: Arc<Snapshot>) {
        self.seen = seen;
        self.view_changes();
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
        // It got no terminal after all: a blackout window or a changed tree came in between.
        let foreground = self.supervisor.foreground();
        self.gives.take_if(|f| foreground != Some(*f));
        self.asked = self.supervisor.questions();
        self.show_question();
        let to = self.asking().map(|a| a.question.id);
        if self.to != to {
            // What was typed for the one before, or for a pane, is not for this one.
            self.quiet.start();
            self.to = to;
        }
        self.typed.follow(to);
        self.drop_empty_view();
        let project = self.supervisor.session().project();
        let (entries, error) = match &self.seen.queue {
            Ok(entries) => (entries.as_slice(), None),
            Err(why) => (&[][..], Some(why.as_str())),
        };
        self.queue.update(entries, error, &self.flows, &project);
        self.runs
            .update(&self.seen, &self.flows, &self.clock, self.theme);
        self.pipelines.update(self.seen.defined.as_ref());
        if let Some(id) = self.pipelines.missing() {
            self.not_there(Tab::Pipelines, &id);
        }
        let (defined, in_use) = (self.seen.defined.as_ref(), self.seen.in_use.as_ref());
        self.project
            .update(defined, in_use, &self.seen.runs, &self.clock);
        let version = self.setup.root.render_version();
        self.health.update(&self.supervisor, &self.seen, &version);
        let validated = self.seen.validated.as_ref();
        let (root, context) = (&self.setup.root, &self.setup.context);
        self.tools.update(defined, validated, root, context);
        let reminders = self.seen.reminders.as_ref();
        let probes = self.seen.probes.as_ref();
        self.status
            .update(probes, reminders, &self.seen.runs, &self.clock);
        let places = self.seen.places.as_ref().map(|(_, p)| p);
        self.settings.update(&self.supervisor, places);
        if let Some(why) = self.status.refused() {
            self.say(&why);
        }
        if let Some(id) = self.status.obligations.missing() {
            self.not_there(Tab::Status, &id);
        }
        let needs = &mut self.needs;
        let (flows, asked) = (&self.flows, &self.asked);
        needs.update(&self.supervisor, flows, asked, &self.seen, &self.clock);
        match self.views.last_mut() {
            Some(View::Record(record)) => record.update(&self.seen, self.theme),
            Some(View::Flow(pane)) => {
                let mut flows = self.flows.iter();
                if let Some(flow) = flows.find(|f| f.id == pane.flow) {
                    pane.update(&self.supervisor, flow, &self.seen, &self.clock);
                }
            }
            _ => {}
        }
    }

    /// Uses the view defaults as they are now.
    fn view_changes(&mut self) {
        let saved = self
            .saved
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(file) = saved {
            self.settings.saved(file);
        }
        let now = self.settings.view();
        if now == self.view {
            return;
        }
        let was = std::mem::replace(&mut self.view, now);
        self.runs.changed(&was, &now);
        self.plays |= now.queue_sound != was.queue_sound && now.queue_sound != QueueSound::Off;
        self.theme = self.setup.theme(&now);
        self.clock = Clock::new(now.utc);
    }

    /// The view of a flow that ended before it showed anything has nothing to read; how it
    /// ended is told below.
    fn drop_empty_view(&mut self) {
        let Some(View::Flow(pane)) = self.views.last() else {
            return;
        };
        let id = pane.flow;
        let ended = self.flow(id).is_some_and(|f| f.ended.is_some());
        if ended && self.supervisor.text(id).is_empty() {
            self.views.pop();
        }
    }

    /// The question of the flow on the screen is the one the prompt line shows. One the human
    /// just asked for, a cancel or leaving a view, goes first.
    fn show_question(&mut self) {
        let Some(View::Flow(pane)) = self.views.last() else {
            return;
        };
        let flow = pane.flow;
        if self
            .asked
            .iter()
            .any(|a| a.active && a.about != About::Flow)
        {
            return;
        }
        let mut theirs = self.asked.iter().filter(|a| a.flow == flow);
        let first = theirs.find(|a| !a.active).map(|a| a.question.id);
        if let Some(id) = first {
            self.supervisor.activate(id);
            self.asked = self.supervisor.questions();
        }
    }

    /// The question that keys go to: a cancel or leave question, or the one of the flow on the
    /// screen while the human answers it there. A question that is only listed gets none.
    fn asking(&self) -> Option<&Asked> {
        if self.start.is_some() || self.palette.is_some() || self.line.is_some() {
            return None;
        }
        let active = self.asked.iter().find(|a| a.active)?;
        let here = match self.views.last() {
            Some(View::Flow(pane)) => pane.typing && pane.flow == active.flow,
            _ => false,
        };
        (here || active.about != About::Flow).then_some(active)
    }

    /// Shows flow `flow`; `typing`: its question gets the keys.
    pub fn watch(&mut self, flow: u64, typing: bool) {
        let same = |v: &View| matches!(v, View::Flow(p) if p.flow == flow);
        self.views.retain(|v| !same(v));
        self.views
            .push(View::Flow(Box::new(FlowPane::new(flow, typing))));
    }

    fn flow(&self, id: u64) -> Option<&FlowView> {
        self.flows.iter().find(|f| f.id == id)
    }

    fn say(&mut self, text: &str) {
        self.says = text.lines().map(str::to_owned).collect();
    }

    /// The program around it looked for input for `waited`, to the end of that time, and there
    /// was none.
    pub fn looked(&mut self, waited: Duration) {
        self.quiet.looked(waited);
    }

    /// Whether input counts again after one more look of `waited` that finds none (D141).
    pub fn quiet_after(&self, waited: Duration) -> bool {
        self.quiet.ends_after(waited)
    }

    /// Input from the terminal.
    pub fn input(&mut self, input: Input) {
        let (key, paste) = match input {
            Input::Key(key) => (key, None),
            Input::Paste(text) => (KeyEvent::from(KeyCode::Null), Some(text)),
            Input::Resize => return,
        };
        if self.quiet.drops() || self.small || self.end.is_some() || self.next.is_some() {
            return;
        }
        if self.start.is_some() {
            self.start_key(key);
        } else if let Some(flow) = self.gives {
            // What is typed now is for the program that is about to get the terminal.
            if is_ctrl_c(key) {
                self.cancel(flow);
                self.gives = None;
            }
        } else if self.palette.is_some() {
            self.palette_key(key, paste);
        } else if self.line.is_some() {
            self.line_key(key, paste);
        } else if let Some(asked) = self.asking().cloned() {
            self.answer_key(&asked, key, paste);
        } else if matches!(self.views.last(), Some(View::Typed(..))) {
            self.text_key(key, paste);
        } else if !self.view_key(key) && !self.tab_key(key) {
            self.global_key(key);
        }
    }

    /// A key for the prompt line (D118): each stands for an answer of line mode.
    fn answer_key(&mut self, asked: &Asked, key: KeyEvent, paste: Option<String>) {
        if let Some(text) = paste {
            let given = self.typed.insert(&text);
            self.answer(asked, given);
            return;
        }
        if let Some(to) = movement(key) {
            if let Some(view) = self.views.last_mut() {
                view.go(to);
            }
            return;
        }
        let own = asked.about != About::Flow;
        let kind = asked.question.kind;
        let blank = self.typed.text().is_empty();
        let given = match key.code {
            KeyCode::Enter => self.typed.insert("\n"),
            KeyCode::Backspace => {
                self.typed.erase();
                None
            }
            KeyCode::Tab | KeyCode::BackTab if !own => {
                self.type_here(false);
                None
            }
            _ if is_ctrl_c(key) && !own && kind == Kind::RunHash => return self.leave(asked),
            _ if is_ctrl_c(key) && !own => self.typed.give(Line::Interrupt),
            KeyCode::Char('q') if blank && !own && kind == Kind::RunHash => {
                return self.put_aside(asked);
            }
            KeyCode::Esc if !own && matches!(kind, Kind::RunHash | Kind::StepHash) => {
                return self.put_aside(asked);
            }
            // The empty line: no, nothing, keep waiting.
            KeyCode::Esc => self.typed.give(Line::Text(String::new())),
            _ if is_ctrl_c(key) => self.typed.give(Line::Text(String::new())),
            _ => typed_char(key).and_then(|c| self.typed.insert(c.encode_utf8(&mut [0; 4]))),
        };
        self.answer(asked, given);
    }

    fn answer(&mut self, asked: &Asked, given: Option<(u64, Line)>) {
        let Some((_, line)) = given.filter(|(id, _)| *id == asked.question.id) else {
            return;
        };
        // The rest of a paste is not for what comes next.
        self.quiet.start();
        if let Err(f) = self.supervisor.answer(asked, line) {
            self.say(&f.message);
        }
    }

    fn type_here(&mut self, on: bool) {
        if let Some(View::Flow(pane)) = self.views.last_mut() {
            pane.typing = on;
        }
    }

    /// Esc at a document: an offer stays open, an approve step keeps its question, a take is
    /// not left without D105's question.
    fn put_aside(&mut self, asked: &Asked) {
        // A run in full lies over its document: that is what is closed.
        if self.supervisor.close_full(asked.flow) {
            self.quiet.start();
            return;
        }
        let offer = self.flow(asked.flow).map(|f| &f.kind);
        if matches!(offer, Some(FlowKind::Offer(_))) {
            self.supervisor.leave_offer(asked.flow);
            self.views.pop();
            self.quiet.start();
        } else if asked.question.kind == Kind::StepHash {
            self.views.pop();
        } else {
            self.leave(asked);
        }
    }

    /// Asks D105's question.
    fn leave(&mut self, asked: &Asked) {
        self.quiet.start();
        self.cancel(asked.flow);
    }

    /// Asks whether to cancel flow `id`, as the point it is at has it.
    pub(crate) fn cancel(&mut self, id: u64) {
        if let Err(f) = self.supervisor.cancel(id) {
            self.say(&f.message);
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
            Went::To { at, args, .. } if at.area == Area::Record => {
                self.palette = None;
                self.open_record(at.pane, args.as_ref());
            }
            Went::To { at, .. } if at.area == Area::Console => {
                self.palette = None;
                self.say("this is the console");
            }
            Went::To { entry, args, .. } if entry.usage.starts_with("refresh") => {
                self.palette = None;
                self.open(Tab::Status);
                self.status.show_pane(PROBES);
                let names = args.as_ref().map(|a| a.try_get_many::<String>("probes"));
                let names = names.and_then(|n| n.ok().flatten()).into_iter().flatten();
                self.status.choose(names.cloned().collect());
            }
            Went::To { at, args, .. } => {
                self.palette = None;
                if let Area::Tab(tab) = at.area {
                    self.open(tab);
                    let id = args.as_ref().and_then(named);
                    if let Some(id) = id {
                        _ = self.select(&id);
                    }
                    let given = args.as_ref().map(|args| {
                        let tab = self.tab();
                        tab.show_pane(at.pane);
                        tab.given(args)
                    });
                    match given {
                        Some(Ok(Some(act))) => self.act(act),
                        Some(Err(why)) => self.say(&why),
                        _ => {}
                    }
                }
            }
        }
    }

    /// `ordo show`: the record of the run that was typed, or of the one selected in 3 Runs. An
    /// entry without a run has none; the queue tells its state.
    fn open_record(&mut self, pane: &str, args: Option<&ArgMatches>) {
        self.open(Tab::Runs);
        if let Some(id) = args.and_then(named)
            && !self.select(&id)
        {
            return;
        }
        let Some(id) = self.runs.selected() else {
            self.say("there is no run to show");
            return;
        };
        if id.starts_with("s-") {
            self.act(Act::Entry(id.clone()));
            self.say(&format!("{id} has no run yet, and no record"));
            return;
        }
        let mut record = RecordView::new(id, None, &self.view);
        let given = |flag| {
            let set = args.map(|a| a.try_get_one::<bool>(flag));
            matches!(set, Some(Ok(Some(true))))
        };
        let pane = match (given("output"), given("json")) {
            (true, _) => RecordTab::Output.title(),
            (_, true) => RecordTab::Json.title(),
            _ => pane,
        };
        let mut tabs = RecordTab::ALL.into_iter();
        record.open(
            tabs.find(|t| t.title() == pane)
                .unwrap_or(RecordTab::Summary),
        );
        self.views.push(View::Record(Box::new(record)));
    }

    pub(crate) fn read(&mut self, title: &str, pane: (Area, &'static str), text: &str) {
        let title = title.to_owned();
        let mut shown = Text::default();
        shown.set(text);
        let text = shown;
        let reading = Reading { title, pane, text };
        self.views.push(View::Reading(reading));
    }

    fn open(&mut self, tab: Tab) {
        if tab == Tab::Settings {
            self.settings.look();
        }
        self.tab = tab;
        self.views.clear();
    }

    /// A key for what lies over the tab; whether it was one.
    fn view_key(&mut self, key: KeyEvent) -> bool {
        let Some(view) = self.views.last_mut() else {
            return false;
        };
        if let Some(to) = movement(key) {
            view.go(to);
            return true;
        }
        let View::Flow(pane) = view else {
            if key.code == KeyCode::Esc {
                self.views.pop();
                return true;
            }
            return self.record_key(key);
        };
        let flow = pane.flow;
        if let (KeyCode::Enter, Some(runs)) = (key.code, pane.runs()) {
            if let Some(run) = runs.run() {
                self.act(Act::Record(run, None));
            }
            return true;
        }
        if typed_char(key) == Some('m') && pane.messages() {
            return true;
        }
        let live = self.flow(flow).is_some_and(|f| f.ended.is_none());
        match key.code {
            KeyCode::Esc => {
                let mut open = self.asked.iter();
                let own = |a: &&Asked| a.flow == flow && a.question.kind == Kind::RunHash;
                let holds = open.find(own).cloned();
                match holds {
                    // Leaving a view that holds a take asks first, wherever the keys go.
                    Some(asked) => self.put_aside(&asked),
                    None => _ = self.views.pop(),
                }
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('a') => self.type_here(true),
            KeyCode::Char('c') | KeyCode::Char('C') if live => self.cancel(flow),
            _ => return false,
        }
        true
    }

    /// A key for the record view, when that is on top; whether it was one.
    fn record_key(&mut self, key: KeyEvent) -> bool {
        let Some(View::Record(record)) = self.views.last_mut() else {
            return false;
        };
        let code = match key.code {
            KeyCode::Char(_) => typed_char(key).map_or(KeyCode::Null, KeyCode::Char),
            code => code,
        };
        if code != KeyCode::Char('r') {
            return record.key(code);
        }
        let run = record.run.clone();
        self.act(Act::Release(run));
        true
    }

    /// A key for the text to validate.
    fn text_key(&mut self, key: KeyEvent, paste: Option<String>) {
        let Some(View::Typed(shown, text)) = self.views.last_mut() else {
            return;
        };
        if let (Some(to), None) = (movement(key), &paste) {
            shown.go(to);
            return;
        }
        shown.follow(true);
        match (key.code, paste) {
            (_, Some(paste)) => text.push_str(&paste.replace("\r\n", "\n").replace('\r', "\n")),
            (KeyCode::F(2), _) => {
                let text = std::mem::take(text);
                self.views.pop();
                self.act(Act::Validate(None, text));
            }
            (KeyCode::Esc, _) => _ = self.views.pop(),
            _ if is_ctrl_c(key) => _ = self.views.pop(),
            (KeyCode::Enter, _) => text.push('\n'),
            (KeyCode::Tab, _) => text.push('\t'),
            (KeyCode::Backspace, _) => _ = text.pop(),
            _ => text.extend(typed_char(key)),
        }
    }

    /// A key for the line of the console's own.
    fn line_key(&mut self, key: KeyEvent, paste: Option<String>) {
        let Some((what, text)) = &mut self.line else {
            return;
        };
        let mut ended = false;
        match (key.code, paste) {
            (_, Some(paste)) => {
                let (typed, end) = ends_line(&paste);
                text.extend(typed.chars().filter(|c| !c.is_control()));
                ended = end;
            }
            (KeyCode::Enter, _) => ended = true,
            (KeyCode::Backspace, _) => _ = text.pop(),
            (KeyCode::Esc, _) => text.clear(),
            _ if is_ctrl_c(key) => text.clear(),
            _ => text.extend(typed_char(key)),
        }
        let given = (*what, text.clone());
        if ended || key.code == KeyCode::Esc || is_ctrl_c(key) {
            self.line = None;
        }
        match given {
            // The list narrows while it is typed.
            (LineFor::Filter, text) => self.filter(&text),
            (LineFor::Project, text) if ended && !text.trim().is_empty() => {
                self.act(Act::Switch(text.trim().into()));
            }
            (what, text) if ended => {
                self.says.clear();
                if let Err(why) = self.tab().typed(what, &text) {
                    self.say(&why);
                }
            }
            _ => {}
        }
    }

    fn filter(&mut self, text: &str) {
        self.tab().board().filter(text);
    }

    /// The open tab.
    fn tab(&mut self) -> &mut dyn Tabbed {
        match self.tab {
            Tab::NeedsYou => &mut self.needs,
            Tab::Queue => &mut self.queue,
            Tab::Runs => &mut self.runs,
            Tab::Pipelines => &mut self.pipelines,
            Tab::Status => &mut self.status,
            Tab::Project => &mut self.project,
            Tab::Health => &mut self.health,
            Tab::Tools => &mut self.tools,
            Tab::Settings => &mut self.settings,
        }
    }

    /// The pane of the open tab that has the focus.
    fn tab_pane(&self) -> &'static str {
        match self.tab {
            Tab::Runs => self.runs.pane(),
            Tab::Status => self.status.pane(),
            _ => "",
        }
    }

    /// A key for the open tab; whether it was one.
    fn tab_key(&mut self, key: KeyEvent) -> bool {
        if !self.views.is_empty() {
            return false;
        }
        let tab = self.tab();
        if let Some(to) = movement(key) {
            tab.go(to);
            return true;
        }
        let act = match (key.code, typed_char(key)) {
            (KeyCode::Tab | KeyCode::BackTab, _) => {
                tab.next_pane(key.code == KeyCode::BackTab);
                None
            }
            (KeyCode::Enter, _) => tab.enter(),
            (KeyCode::Esc, _) if tab.leave() => {
                self.says.clear();
                return true;
            }
            _ if is_ctrl_c(key) => match tab.cancel() {
                Some(act) => Some(act),
                None => return false,
            },
            (_, Some('/')) => {
                tab.board().filter("");
                self.line = Some((LineFor::Filter, String::new()));
                None
            }
            (_, Some(c)) => match tab.key(c) {
                Some(act) => act,
                None => return false,
            },
            _ => return false,
        };
        if let Some(act) = act {
            self.act(act);
        }
        true
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Take(sub) => {
                let flow = self.supervisor.take(&sub);
                self.launched(&FlowKind::Take(sub), flow);
            }
            Act::Start(id) => {
                let flow = self.supervisor.start(&id, &[]);
                self.launched(&FlowKind::Start(id), flow);
            }
            Act::Refresh(probes) => {
                let flow = self.supervisor.refresh(&probes);
                if flow.is_ok() {
                    self.status.chosen_runs();
                }
                self.launched(&FlowKind::Refresh, flow);
            }
            Act::Offer(run) => {
                let flow = self.supervisor.open_offer(&run);
                self.launched(&FlowKind::Offer(run), flow);
            }
            Act::Release(run) => {
                let flow = self.supervisor.release(&run);
                self.launched(&FlowKind::Release(run), flow);
            }
            Act::Dismiss(name) => {
                let flow = self.supervisor.dismiss(&name);
                self.launched(&FlowKind::Dismiss(name), flow);
            }
            Act::Checks => {
                let flow = self.supervisor.check_again();
                self.launched(&FlowKind::Check, flow);
            }
            Act::Leftovers => {
                let flow = self.supervisor.retry_leftovers();
                self.launched(&FlowKind::Leftovers, flow);
            }
            Act::Prune => {
                let flow = self.supervisor.prune();
                self.launched(&FlowKind::Prune, flow);
            }
            Act::Look => match self.supervisor.look_again() {
                Ok(()) => self.say("the interrupted runs are looked for again"),
                Err(f) => self.say(&f.message),
            },
            Act::Window(flow) => {
                self.cancel(flow);
                self.watch(flow, true);
            }
            Act::Terminal(flow) => match self.supervisor.give_terminal(flow) {
                Ok(()) => {
                    self.gives = Some(flow);
                    self.say("its step gets the terminal; Ctrl-C cancels");
                }
                Err(f) => self.say(&f.message),
            },
            Act::Watch(flow, typing) => self.watch(flow, typing),
            Act::Run(run) => {
                self.open(Tab::Runs);
                _ = self.select(&run);
            }
            Act::Entry(id) => {
                self.open(Tab::Queue);
                _ = self.select(&id);
            }
            Act::Cancel(flow) => self.cancel(flow),
            Act::Record(run, agent) => {
                let record = RecordView::new(run, agent, &self.view);
                self.views.push(View::Record(Box::new(record)));
            }
            Act::Change => {
                if let Some(act) = self.settings.step() {
                    self.act(act);
                }
            }
            Act::Save => {
                let file = self.settings.file().clone();
                let flow = self.supervisor.save_view(file, Arc::clone(&self.saved));
                self.launched(&FlowKind::Save, flow);
            }
            Act::Switch(root) => self.switch(&root),
            Act::Validate(file, text) => self.tools.validate(file, text),
            Act::Type => {
                let mut text = Text::default();
                text.follow(true);
                self.views.push(View::Typed(text, String::new()));
            }
            Act::Ask(what) => self.line = Some((what, String::new())),
            Act::Say(text) => self.say(&text),
            Act::Probes => self.needs.fold(),
            Act::Read(title, text) => self.read(&title, (Area::Palette, "help"), &text),
        }
    }

    /// Selects what `id` names in the open tab; whether it is there.
    fn select(&mut self, id: &str) -> bool {
        self.filter("");
        let found = self.tab().select(id);
        if !found {
            self.not_there(self.tab, id);
        }
        found
    }

    fn not_there(&mut self, tab: Tab, id: &str) {
        self.say(&format!("{id} is not in {} (exit 12)", tab.title()));
    }

    /// Shows a flow that was started, or says why it was not.
    fn launched(&mut self, kind: &FlowKind, flow: Result<u64, Fail>) {
        match flow {
            Ok(id) => {
                self.says.clear();
                self.watch(id, true);
            }
            Err(f) => self.say(&format!("{kind}: exit {}: {}", f.exit.code(), f.message)),
        }
    }

    fn global_key(&mut self, key: KeyEvent) {
        if is_ctrl_c(key) {
            self.close();
            return;
        }
        if key.code == KeyCode::Esc {
            self.says.clear();
            self.filter("");
            return;
        }
        match typed_char(key) {
            Some(':') => self.palette = Some(Palette::new(self.setup.root.clone())),
            Some('?') => {
                let text = keys::help(self.theme);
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
            (Token::Integrity, self.seen.wrong().len() + unrepaired),
        ]
    }

    /// The keys of the pane that has the focus.
    fn keys(&self) -> Vec<Hint> {
        let (area, name) = if self.start.is_some() {
            (Area::StartUp, "")
        } else if self.palette.is_some() {
            (Area::Palette, "")
        } else if self.line.is_some() {
            (Area::PromptLine, "a line of the console")
        } else if let Some(asked) = self.asking() {
            flow::answers(asked, self.flow(asked.flow))
        } else {
            match self.views.last() {
                Some(View::Reading(reading)) => reading.pane,
                Some(View::Flow(p)) if p.runs().is_some() => {
                    (Area::Tab(Tab::Status), flow::RUNNING)
                }
                Some(View::Flow(_)) => (Area::Approval, "reading"),
                Some(View::Record(_)) => (Area::Record, ""),
                Some(View::Typed(..)) => (Area::Tab(Tab::Tools), "text to validate"),
                None => (Area::Tab(self.tab), self.tab_pane()),
            }
        };
        pane_of(area, name).map(keys::footer).unwrap_or_default()
    }

    /// Draws all of it.
    pub fn draw(&mut self, f: &mut Frame) {
        self.paint(f);
        if !self.small {
            let fresh = &mut self.fresh;
            self.typed.drawn(|| *fresh = true);
        }
    }

    /// The console has the terminal again: a tty step ended.
    pub fn returned(&mut self) {
        self.gives = None;
        self.quiet.start();
    }

    /// The last drawing is on the screen. Only what is typed after its question was
    /// there answers it.
    pub fn shown(&mut self) {
        if std::mem::take(&mut self.fresh) {
            self.quiet.start();
        }
    }

    fn paint(&mut self, f: &mut Frame) {
        let theme = self.theme;
        let (header, keys) = (self.header(), self.keys());
        let line = self.line.as_ref();
        let chrome = Chrome {
            header: &header,
            tab: self.start.is_none().then_some(self.tab),
            keys: &keys,
            says: &self.says,
            asked: self.asked.iter().find(|a| a.active),
            typed: self.asking().map(|_| &self.typed),
            line: line.map(|(l, t)| (l.label(), t.as_str())),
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
        match self.views.last_mut() {
            Some(View::Reading(reading)) => {
                let area = pane(f, body, &reading.title, true, theme);
                reading.text.draw(f, area, theme);
                return;
            }
            Some(View::Flow(pane)) => {
                let mut flows = self.flows.iter();
                if let Some(flow) = flows.find(|f| f.id == pane.flow) {
                    let mut theirs = self.asked.iter().filter(|a| a.flow == flow.id);
                    let hash = theirs.find_map(|a| a.question.subject.sha256.as_deref());
                    pane.draw(f, body, &self.supervisor, flow, hash, theme);
                }
                return;
            }
            Some(View::Record(record)) => {
                record.draw(f, body, theme);
                return;
            }
            Some(View::Typed(shown, text)) => {
                let title = format!("text to validate: {} characters", text.chars().count());
                let area = pane(f, body, &title, true, theme);
                shown.set(&format!("{text}_"));
                shown.draw(f, area, theme);
                return;
            }
            None => {}
        }
        self.tab().draw(f, body, theme);
    }
}

/// What the arguments of a typed command name: a run, an entry of the queue, a pipeline, an
/// obligation.
fn named(args: &ArgMatches) -> Option<String> {
    let of = |name: &&str| args.try_get_one::<String>(name).ok().flatten().cloned();
    ["id", "run", "pipeline", "name"].iter().find_map(of)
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
mod answers;
#[cfg(test)]
mod health;
#[cfg(test)]
mod needs;
#[cfg(test)]
mod obligations;
#[cfg(test)]
mod pipelines;
#[cfg(test)]
mod project;
#[cfg(test)]
mod queue;
#[cfg(test)]
mod record;
#[cfg(test)]
mod refresh;
#[cfg(test)]
mod runs;
#[cfg(test)]
mod settings;
#[cfg(test)]
mod status;
#[cfg(test)]
mod switch;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tools;
