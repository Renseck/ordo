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
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, disable_raw_mode, enable_raw_mode, size,
};

use crate::console::{Console, Setup};
use crate::foreground::{Foreground, Keys};
use crate::input::{Input, input};
use crate::read::{Reader, Snapshot};
use crate::sound::Sound;

/// How long the loop waits for a key before it looks at what else changed.
const LOOK: Duration = Duration::from_millis(50);
/// How often it looks again, without waiting, before a look that found nothing ends a quiet moment.
/// Only then: what an earlier look missed still waits. Each look asks the console host, and on a
/// busy machine all of them take up to 0.2 s.
const AGAIN: usize = 32;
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
    mut supervisor: Arc<Supervisor>,
    setup: Setup,
    panics: &Panics,
    foreground: &Arc<Foreground>,
) -> Result<CmdResult, Broken> {
    supervisor.lend(Arc::clone(foreground) as Arc<dyn Tty>);
    let mut screen = Screen::enter().map_err(Broken::Before)?;
    let mut console = Console::new(Arc::clone(&supervisor), setup);
    let lost = Broken::During;
    let mut reader = None;
    let mut seen = Arc::<Snapshot>::default();
    let mut told = 0;
    let mut sound = Arc::<Sound>::default();
    loop {
        // Nothing reads the state dir while the start sequence repairs it.
        if reader.is_none() && console.started() {
            let (theirs, notes) = (Arc::clone(&sound), Arc::clone(&supervisor));
            let play = move || theirs.play(&notes);
            let started = Reader::start(Arc::clone(&supervisor), console.sound(), play);
            reader = Some(started.map_err(lost)?);
        }
        if let Some(step) = foreground.wanted() {
            screen.lend(foreground, step).map_err(lost)?;
            console.returned();
        }
        sound.ring().map_err(lost)?;
        for text in panics.after(&mut told) {
            supervisor.note(&format!("ordo has a defect: {text}"));
        }
        if let Some(reader) = &reader {
            seen = reader.seen();
        }
        let version = supervisor.wait(u64::MAX, Duration::ZERO);
        let drawn = Instant::now();
        console.update(Arc::clone(&seen));
        if let Some(end) = console.ended() {
            return Ok(end.clone());
        }
        if console.plays() {
            sound.play(&supervisor);
        }
        if let Some(reader) = &reader {
            reader.sound(console.sound());
            reader.watch(console.watching());
        }
        let draw = screen.0.draw(|f| console.draw(f));
        draw.map_err(lost)?;
        // What was typed while the drawing was under way was typed without seeing it.
        console.shown();
        // One event at a time: what it asks for is on the screen before the next one counts.
        let changed = || {
            let read = reader
                .as_ref()
                .is_some_and(|r| !Arc::ptr_eq(&r.seen(), &seen));
            read || foreground.wanted().is_some()
                || supervisor.wait(version, Duration::ZERO) != version
                || drawn.elapsed() > REDRAW
        };
        if let Some(input) = next(&mut Typed, &mut console, &changed).map_err(lost)? {
            console.input(input);
        }
        if console.left() {
            // The new project may be a clone in the same state dir, and its start repairs that.
            reader = None;
            seen = Arc::default();
        }
        if let Some(next) = console.successor() {
            // The old project's lock goes with the last of its console and its supervisor.
            console = next;
            sound = Arc::default();
            supervisor = Arc::clone(console.supervisor());
            supervisor.lend(Arc::clone(foreground) as Arc<dyn Tty>);
        }
    }
}

/// Where the events come from.
trait Events {
    /// Whether an interrupt came as a signal since the last time.
    fn interrupted(&mut self) -> bool;
    /// Waits for an event, `wait` at most. `false` is no proof that no input waits: on Windows
    /// crossterm reads one record, and one that is no event of its own (a Shift, half of a
    /// surrogate pair) ends the call with `false` when the time is up, whatever comes after it.
    fn poll(&mut self, wait: Duration) -> std::io::Result<bool>;
    /// The event that [`Events::poll`] found.
    fn read(&mut self) -> std::io::Result<Event>;
}

/// The terminal's.
struct Typed;

impl Events for Typed {
    fn interrupted(&mut self) -> bool {
        ordo_exec::take_interrupt()
    }
    fn poll(&mut self, wait: Duration) -> std::io::Result<bool> {
        event::poll(wait)
    }
    fn read(&mut self) -> std::io::Result<Event> {
        event::read()
    }
}

/// The next input, or `None` when there is something else to draw. `console` is told of every
/// look that found nothing: only those make a quiet moment (D141).
fn next(
    events: &mut dyn Events,
    console: &mut Console,
    changed: &dyn Fn() -> bool,
) -> std::io::Result<Option<Input>> {
    loop {
        if events.interrupted() {
            let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
            return Ok(Some(Input::Key(key)));
        }
        if !events.poll(LOOK)? && !(console.quiet_after(LOOK) && found(events)?) {
            console.looked(LOOK);
            // One more look ends the quiet moment. With a drawing before it, a key that comes while a
            // slow machine draws would start that moment again, every time.
            if changed() && !console.quiet_after(LOOK) {
                return Ok(None);
            }
            continue;
        }
        if let Some(input) = input(events.read()?) {
            return Ok(Some(input));
        }
    }
}

/// Whether an event waits behind records that are none. Every look takes one such record.
fn found(events: &mut dyn Events) -> std::io::Result<bool> {
    for _ in 0..AGAIN {
        if events.poll(Duration::ZERO)? {
            return Ok(true);
        }
    }
    Ok(false)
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

    /// Gives the terminal, empty, to a tty step and takes it back (D113, D196).
    fn lend(&mut self, foreground: &Arc<Foreground>, step: String) -> std::io::Result<()> {
        let mut out = stdout();
        out.write_all(LEAVE.as_bytes())?;
        out.write_all(scrolled_away(size()?.1).as_bytes())?;
        out.flush()?;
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

/// Empties a screen of `rows` rows and puts the cursor at its top. The main screen still shows what
/// was there before the console or came from the step before, and ConPTY draws at absolute rows, on
/// top of that. Line feeds at the bottom move it into the scrollback, where an erase could lose it.
/// They scroll all of the screen only without the margins that a program can leave behind.
fn scrolled_away(rows: u16) -> String {
    let feeds = "\n".repeat(rows.into());
    format!("\x1b[r\x1b[{rows};1H{feeds}\x1b[H")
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

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use ratatui::crossterm::event::KeyEventKind;

    use super::*;
    use crate::testing::Operated;

    /// Longer than the quiet moment.
    const STALL: Duration = Duration::from_millis(150);

    /// What happens at the terminal, one after another.
    #[derive(Clone)]
    enum Step {
        /// The console stands still before it looks.
        StallBeforeLook,
        /// It stands still between the look that found the event and the reading of it.
        StallBeforeRead,
        /// The next event comes this much later, within one look.
        Gap(u64),
        /// A look finds nothing, however often it is made again without waiting.
        Nothing,
        /// Input waits that is no event of its own: it ends a look as if there were nothing.
        NoEvent,
        /// An interrupt comes as a signal.
        Interrupt,
        Event(Event),
    }

    struct Script {
        steps: VecDeque<Step>,
        /// The last look that waited found nothing: none without waiting finds more.
        nothing: bool,
    }

    impl Script {
        fn stall(&mut self, at: fn(&Step) -> bool) {
            if self.steps.pop_front_if(|s| at(s)).is_some() {
                std::thread::sleep(STALL);
            }
        }
    }

    impl Events for Script {
        fn interrupted(&mut self) -> bool {
            let interrupt = |s: &mut Step| matches!(s, Step::Interrupt);
            self.steps.pop_front_if(interrupt).is_some()
        }
        fn poll(&mut self, wait: Duration) -> std::io::Result<bool> {
            if wait.is_zero() && self.nothing {
                return Ok(false);
            }
            self.stall(|s| matches!(s, Step::StallBeforeLook));
            let gap = |s: &mut Step| matches!(s, Step::Gap(_));
            if let Some(Step::Gap(ms)) = self.steps.pop_front_if(gap) {
                std::thread::sleep(Duration::from_millis(ms));
            }
            let nothing = self.steps.pop_front_if(|s| matches!(s, Step::Nothing));
            self.nothing = nothing.is_some() || self.steps.is_empty();
            if self.nothing {
                std::thread::sleep(wait);
                return Ok(false);
            }
            let no_event = self.steps.pop_front_if(|s| matches!(s, Step::NoEvent));
            Ok(no_event.is_none())
        }
        fn read(&mut self) -> std::io::Result<Event> {
            self.stall(|s| matches!(s, Step::StallBeforeRead));
            match self.steps.pop_front() {
                Some(Step::Event(event)) => Ok(event),
                _ => Err(std::io::Error::other("the script has no event here")),
            }
        }
    }

    fn keys(text: &str) -> Vec<Step> {
        let code = |c| match c {
            '\r' => KeyCode::Enter,
            c => KeyCode::Char(c),
        };
        let key = |c| Step::Event(Event::Key(KeyEvent::from(code(c))));
        text.chars().map(key).collect()
    }

    /// `text` with `step` before each of its keys.
    fn each(step: &Step, text: &str) -> Vec<Step> {
        let both = |key| [step.clone(), key];
        keys(text).into_iter().flat_map(both).collect()
    }

    /// `text` with `n` records that are no event before each of its keys.
    fn behind(n: usize, text: &str) -> Vec<Step> {
        let before = |key| std::iter::repeat_n(Step::NoEvent, n).chain([key]);
        keys(text).into_iter().flat_map(before).collect()
    }

    /// The console's loop, until everything in `steps` happened; what is on the screen then.
    fn play(o: &mut Operated, steps: impl IntoIterator<Item = Step>) -> String {
        let mut script = Script {
            steps: steps.into_iter().collect(),
            nothing: false,
        };
        while !script.steps.is_empty() {
            o.see();
            let input = next(&mut script, &mut o.c, &|| true);
            if let Some(input) = input.unwrap_or_else(|e| panic!("{e}")) {
                o.c.input(input);
            }
        }
        o.see()
    }

    /// Everything that was typed or pasted before a question, as it can reach the loop after it.
    fn late(text: &str) -> Vec<(&'static str, Vec<Step>)> {
        let paste = || Step::Event(Event::Paste(text.replace('\r', "\n")));
        let long = text.repeat(12);
        vec![
            ("before the look", each(&Step::StallBeforeLook, text)),
            ("before the read", each(&Step::StallBeforeRead, text)),
            (
                "one event, before the look",
                vec![Step::StallBeforeLook, paste()],
            ),
            (
                "one event, before the read",
                vec![Step::StallBeforeRead, paste()],
            ),
            ("with short gaps", each(&Step::Gap(20), &long)),
            ("with a look between", each(&Step::Nothing, &long)),
            ("behind what is no event", behind(3, &long)),
            ("behind as many as a look passes", behind(AGAIN, text)),
        ]
    }

    /// Plays each way in which `text` can come late; the question that begins with `prompt`
    /// stays, with nothing typed. The quiet moment starts anew each time, as a new question does.
    fn answers_nothing(o: &mut Operated, prompt: &str, text: &str) {
        for (how, steps) in late(text) {
            o.c.returned();
            let before: Vec<_> = o.s.questions().iter().map(|a| a.question.id).collect();
            let seen = play(o, steps);
            let row = seen.lines().find(|l| l.contains(prompt));
            let typed = row.and_then(|l| l.rsplit_once(" >"));
            let typed = typed.map(|(_, t)| t.trim_matches(['"', ' ']).to_owned());
            assert_eq!(typed.as_deref(), Some(""), "{how}:\n{seen}");
            let after: Vec<_> = o.s.questions().iter().map(|a| a.question.id).collect();
            assert_eq!(before, after, "{how}: another question");
        }
    }

    /// A quiet moment, and then these keys.
    fn later(text: &str) -> Vec<Step> {
        let mut steps = vec![Step::Nothing, Step::Nothing];
        steps.extend(keys(text));
        steps
    }

    #[test]
    fn no_drawing_comes_between_the_two_looks_that_end_a_quiet_moment_d141() {
        let Some(mut o) = Operated::new("two-looks") else {
            return;
        };
        let sub = o.f.queue(1, "true");
        o.take(&sub);
        o.until("approve: type");
        o.c.returned();
        let mut steps = keys("9");
        steps.extend(later("1"));
        let mut script = Script {
            steps: steps.into(),
            nothing: false,
        };
        // Something else to draw is there at every look, as after a drawing that took long.
        let mut turn = |o: &mut Operated| {
            let input = next(&mut script, &mut o.c, &|| true);
            let input = input.unwrap_or_else(|e| panic!("{e}"));
            let typed = input.is_some();
            if let Some(input) = input {
                o.c.input(input);
            }
            (typed, script.steps.len())
        };
        assert_eq!(turn(&mut o), (true, 3), "the key is read, and dropped");
        assert!(o.see().contains("n to decline >  "));
        assert_eq!(turn(&mut o), (false, 1), "both looks, then the drawing");
        assert_eq!(turn(&mut o), (true, 0));
        let seen = o.see();
        assert!(seen.contains("n to decline > 1"), "{seen}");
    }

    #[test]
    fn what_waited_during_a_stall_answers_no_hash_and_no_yes_or_no_d141() {
        let Some(mut o) = Operated::new("stall") else {
            return;
        };
        let sub = o.f.queue(1, "true");
        o.take(&sub);
        o.until("approve: type");
        answers_nothing(&mut o, "approve: type", "n\r");
        let interrupt = [Step::Nothing, Step::Nothing, Step::Interrupt];
        play(&mut o, interrupt);
        o.until("leave without approving?");
        answers_nothing(&mut o, "leave without approving?", "y\r");
        // The human's own, after it, is an answer.
        play(&mut o, later("y\r"));
        o.until("ended, exit 5");
    }

    #[test]
    fn what_waited_during_a_stall_waives_nothing_d141() {
        let waivable = r#"schema = 1
id = "gate"
kind = "pipeline"
title = "a gate"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "soft"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 8"
  gates = [{ name = "n", eq = "7", waivable = true }]
"#;
        let put = |f: &ordo_operator::testing::Fixture| f.put("pipelines/gate.toml", waivable);
        let Some(mut o) = Operated::with("waiver", put) else {
            return;
        };
        let flow = o.s.start("gate", &[]);
        let flow = flow.unwrap_or_else(|f| panic!("{}", f.message));
        o.c.watch(flow, true);
        o.until("approve: type");
        o.approve();
        o.until("note to waive it");
        answers_nothing(&mut o, "note to waive it", "fine\r");
        play(&mut o, later("known\r"));
        o.until("ended, exit 0");
    }

    #[test]
    fn only_a_key_or_a_paste_starts_the_quiet_moment_again_d141() {
        let Some(mut o) = Operated::new("quiet") else {
            return;
        };
        let sub = o.f.queue(1, "true");
        o.take(&sub);
        o.until("approve: type");
        let release = KeyEvent::new_with_kind(
            KeyCode::Char('x'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        // Neither is quiet, nor does it break the quiet.
        for event in [Event::Resize(140, 40), Event::Key(release)] {
            o.c.returned();
            let mut steps = vec![Step::Nothing, Step::Event(event.clone())];
            steps.extend(keys("1"));
            let seen = play(&mut o, steps);
            assert!(seen.contains("n to decline >  "), "{event:?}:\n{seen}");
            let mut steps = vec![Step::Nothing, Step::Event(event.clone()), Step::Nothing];
            steps.extend(keys("1"));
            let seen = play(&mut o, steps);
            assert!(seen.contains("n to decline > 1"), "{event:?}:\n{seen}");
            o.key(KeyCode::Backspace);
        }
        // An interrupt is a typed Ctrl-C: dropped, and one that starts it again.
        o.c.returned();
        let steps = [
            Step::Nothing,
            Step::Interrupt,
            Step::Nothing,
            Step::Interrupt,
        ];
        let seen = play(&mut o, steps);
        assert!(seen.contains("n to decline >  "), "{seen}");
        play(&mut o, [Step::Nothing, Step::Nothing, Step::Interrupt]);
        o.until("leave without approving?");
    }
}
