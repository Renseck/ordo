//! The console on a terminal (spec 17): the loop that reads its events and draws, and what
//! gives the terminal back on every way out (V39).

use std::io::{BufWriter, Stdout, Write, stdout};
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ordo_exec::visible;
use ordo_operator::supervisor::{Supervisor, Tty};
use ordo_operator::{CmdResult, Exit, Fail};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::console::{Console, Setup};
use crate::foreground::{Foreground, Keys};
use crate::input::{Input, input};
use crate::read::{Reader, Snapshot};

/// How long the loop waits for a key before it looks at what else changed.
const LOOK: Duration = Duration::from_millis(50);
/// How old a drawing gets: a resize that no event told is seen then.
const REDRAW: Duration = Duration::from_millis(500);

/// Ends pastes as one event, leaves the alternate screen, and undoes a style and a hidden cursor.
const LEAVE: &str = "\x1b[?2004l\x1b[?1049l\x1b[0m\x1b[?25h";

/// Shows the console until it is closed. A panic of the console itself, or a terminal that is
/// gone, ends ordo as a crash does: every step's tree is killed and the next start recovers.
pub fn run(supervisor: Arc<Supervisor>, setup: Setup) -> CmdResult {
    // Ctrl-C is a key here; one that comes as a signal is read as that key.
    let _held = ordo_operator::interrupts::hold();
    let foreground = Arc::<Foreground>::default();
    supervisor.lend(Arc::clone(&foreground) as Arc<dyn Tty>);
    let panics = Panics::keep();
    let shown = catch_unwind(AssertUnwindSafe(|| {
        show(supervisor, setup, &panics, &foreground)
    }));
    let told = panics.stop();
    for text in &told {
        eprintln!("ordo: {}", visible::text(text));
    }
    match shown {
        Ok(Ok(end)) => end,
        Ok(Err(Broken::Before(e))) => Err(internal(&e)),
        Ok(Err(Broken::During(e))) => {
            eprintln!("ordo: {}", internal(&e).message);
            ordo_exec::end_now(Exit::Internal.code().into())
        }
        Err(_) => ordo_exec::end_now(Exit::Internal.code().into()),
    }
}

fn internal(e: &std::io::Error) -> Fail {
    Fail::new(Exit::Internal, format!("the terminal: {e}"))
}

/// The terminal cannot be used.
enum Broken {
    /// Nothing was started yet.
    Before(std::io::Error),
    /// Runs can be under way.
    During(std::io::Error),
}

fn show(
    supervisor: Arc<Supervisor>,
    setup: Setup,
    panics: &Panics,
    foreground: &Arc<Foreground>,
) -> Result<CmdResult, Broken> {
    let mut screen = Screen::enter().map_err(Broken::Before)?;
    let mut console = Console::new(Arc::clone(&supervisor), setup);
    let lost = Broken::During;
    let mut reader = None;
    let mut seen = Arc::<Snapshot>::default();
    let mut told = 0;
    loop {
        // Nothing reads the state dir while the start sequence repairs it.
        if reader.is_none() && console.started() {
            reader = Some(Reader::start(Arc::clone(&supervisor)).map_err(lost)?);
        }
        if let Some(step) = foreground.wanted() {
            screen.lend(foreground, step).map_err(lost)?;
            console.returned(Instant::now());
        }
        for text in panics.after(&mut told) {
            supervisor.note(&format!("ordo has a defect: {text}"));
        }
        if let Some(reader) = &reader {
            seen = reader.seen();
        }
        let version = supervisor.wait(u64::MAX, Duration::ZERO);
        let drawn = Instant::now();
        console.update(Arc::clone(&seen), drawn);
        if let Some(end) = console.ended() {
            return Ok(end.clone());
        }
        if let Some(reader) = &reader {
            reader.watch(console.watching());
        }
        let draw = screen.0.draw(|f| console.draw(f));
        draw.map_err(lost)?;
        // What was typed while the drawing was under way was typed without seeing it.
        console.shown(Instant::now());
        // One event at a time: what it asks for is on the screen before the next one counts.
        let changed = || {
            let read = reader
                .as_ref()
                .is_some_and(|r| !Arc::ptr_eq(&r.seen(), &seen));
            read || foreground.wanted().is_some()
                || supervisor.wait(version, Duration::ZERO) != version
                || drawn.elapsed() > REDRAW
        };
        if let Some(input) = next(&changed).map_err(lost)? {
            console.input(input, Instant::now());
        }
    }
}

/// The next input, or `None` when there is something else to draw.
fn next(changed: &dyn Fn() -> bool) -> std::io::Result<Option<Input>> {
    loop {
        if ordo_exec::take_interrupt() {
            let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
            return Ok(Some(Input::Key(key)));
        }
        if !event::poll(LOOK)? {
            if changed() {
                return Ok(None);
            }
            continue;
        }
        if let Some(input) = input(event::read()?) {
            return Ok(Some(input));
        }
    }
}

/// The terminal while it is the console's: raw, on the alternate screen.
struct Screen(Terminal<CrosstermBackend<BufWriter<Stdout>>>);

impl Screen {
    fn enter() -> std::io::Result<Screen> {
        ordo_exec::restore_on_signal(Some(LEAVE));
        let entered = enable_raw_mode()
            .and_then(|()| execute!(stdout(), EnterAlternateScreen))
            .and_then(|()| paste_as_one_event())
            .and_then(|()| Terminal::new(CrosstermBackend::new(BufWriter::new(stdout()))));
        if entered.is_err() {
            leave();
        }
        entered.map(Screen)
    }

    /// Gives the terminal to a tty step and takes it back (D113).
    fn lend(&mut self, foreground: &Arc<Foreground>, step: String) -> std::io::Result<()> {
        let mut out = stdout();
        out.write_all(LEAVE.as_bytes()).and_then(|()| out.flush())?;
        let mut keys = Keys::start(foreground)?;
        foreground.lend(step, &mut || keys.pump())?;
        execute!(out, EnterAlternateScreen)?;
        paste_as_one_event()?;
        // A Ctrl-Break meanwhile was the program's.
        ordo_exec::take_interrupt();
        // A new one draws every cell. `Terminal::clear` asks the terminal where its cursor is, and
        // one that does not answer would end the console.
        execute!(out, Clear(ClearType::All))?;
        self.0 = Terminal::new(CrosstermBackend::new(BufWriter::new(stdout())))?;
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        leave();
    }
}

/// Windows has no such mode: a paste is single keys there (V37).
fn paste_as_one_event() -> std::io::Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    execute!(stdout(), event::EnableBracketedPaste)
}

/// Gives the terminal back. It may be gone: then there is nothing to give.
fn leave() {
    let mut out = stdout();
    let _ = out.write_all(LEAVE.as_bytes()).and_then(|()| out.flush());
    let _ = disable_raw_mode();
    ordo_exec::restore_on_signal(None);
}

/// Keeps what panics say, instead of the default hook that writes it over the screen. A flow
/// that panics ends with an error of its own (D128).
pub struct Panics(Arc<Mutex<Vec<String>>>);

impl Panics {
    /// From now on, for the whole process.
    pub fn keep() -> Panics {
        let kept = Arc::<Mutex<Vec<String>>>::default();
        let theirs = Arc::clone(&kept);
        std::panic::set_hook(Box::new(move |info: &PanicHookInfo| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("a thread");
            let mut kept = theirs.lock().unwrap_or_else(PoisonError::into_inner);
            kept.push(format!("{name} {info}"));
        }));
        Panics(kept)
    }

    /// Where the panics happened that came after the first `told`. What they say can hold a
    /// value, so that is only printed when the console has ended, as line mode does.
    fn after(&self, told: &mut usize) -> Vec<String> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let new = kept.iter().skip(*told);
        let new = new.filter_map(|t| t.lines().next()).map(str::to_owned);
        let new = new.collect();
        *told = kept.len();
        new
    }

    /// All of them, in full. Later ones are written to stderr again.
    pub fn stop(self) -> Vec<String> {
        drop(std::panic::take_hook());
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut kept)
    }
}
