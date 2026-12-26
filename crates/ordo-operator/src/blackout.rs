//! Blackout windows in the operator client (spec 11.2; D49, D88, D94): the check before a run
//! step or a choices command, the wait as `blocked`, and the override with a note.

use crate::human::{Human, Interrupt, Kind, Line, Note, Phase, Subject, ask, note};
use crate::out::say;
use jiff::{SignedDuration, Timestamp};
use ordo_config::blackout::{Hit, TZDB_CRATE, blocked, tzdb_version};
use ordo_engine::Input;
use ordo_exec::visible::field;
use ordo_model::ProjectConfig;
use ordo_model::record::{Approval, TzdbRecord};
use serde_json::{Value, json};

use crate::runs::now;

/// The journal event that ends a blackout wait (the window ended, or an override).
pub const CLEARED: &str = ordo_store::view::BLACKOUT_CLEARED;

/// The tz database the record states (D94).
pub fn tzdb() -> TzdbRecord {
    TzdbRecord {
        iana: tzdb_version().map(str::to_owned),
        crate_version: TZDB_CRATE.to_owned(),
    }
}

/// The window that applies now to a step holding `locks` that is expected to take `expected`
/// (`<int>(s|m|h)`; zero when undeclared). An unparseable `expected_duration` never reaches
/// here: it is a load error of the pipeline (ordo-config `pipeline.rs`, `duration`).
pub fn check(config: &ProjectConfig, locks: &[String], expected: Option<&str>) -> Option<Hit> {
    let windows = config.resources.as_ref()?.blackout.as_slice();
    let expected = expected
        .and_then(|e| ordo_config::check::parse_duration(e).ok())
        .and_then(|d| SignedDuration::try_from(d).ok())
        .unwrap_or(SignedDuration::ZERO);
    blocked(windows, locks, Timestamp::now(), expected)
}

/// What the journal says of a window that holds up a run.
pub fn fields(hit: &Hit) -> Value {
    json!({ "reason": "blackout", "lock": hit.lock, "resource": hit.resource,
            "until": hit.until.to_string() })
}

/// A window for a human: what it is on and when it ends.
pub fn told(hit: &Hit) -> String {
    format!(
        "blackout on {} (window {}) until {}",
        field(&hit.lock),
        field(&hit.resource),
        hit.until
    )
}

/// The window the human overrode with a note, and for which step: a repeated check of that step
/// does not ask for the note again (D123).
#[derive(Default)]
pub struct Overridden(Option<(usize, Hit)>);

impl Overridden {
    /// Notes that `hit` was overridden for step `step`.
    pub fn note(&mut self, step: usize, hit: Hit) {
        self.0 = Some((step, hit));
    }

    /// Whether `hit` was overridden for step `step`.
    pub fn covers(&self, step: usize, hit: &Hit) -> bool {
        let Some((known_step, known)) = &self.0 else {
            return false;
        };
        *known_step == step
            && (&known.resource, &known.lock, known.until) == (&hit.resource, &hit.lock, hit.until)
    }
}

/// What the wait needs to record.
pub struct Waiting<'a> {
    /// The approval `what` of an override: `override:<step>` or `override:choices:<input>`.
    pub what: String,
    /// The step's locks.
    pub locks: &'a [String],
    /// The step's expected duration.
    pub expected: Option<&'a str>,
    /// The operator.
    pub by: &'a str,
}

/// Waits as `blocked` until no window applies (the window ended) or the human overrides with a
/// note (recorded as an approval) or cancels (D49, D88). Ctrl-C asks which. `hit` is left at the
/// window it waited for last.
pub fn wait(
    config: &ProjectConfig,
    w: &Waiting,
    hit: &mut Hit,
    run: &str,
    approvals: &mut Vec<Approval>,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    human: &mut dyn Human,
) -> Input {
    human.phase(Phase::Blackout);
    let input = wait_in(config, w, hit, run, approvals, journal, human);
    human.phase(Phase::Run);
    input
}

fn wait_in(
    config: &ProjectConfig,
    w: &Waiting,
    hit: &mut Hit,
    run: &str,
    approvals: &mut Vec<Approval>,
    journal: &dyn Fn(&str, Value) -> std::io::Result<()>,
    human: &mut dyn Human,
) -> Input {
    loop {
        let until = hit.until.to_string();
        let _ = journal("blocked", fields(hit));
        say!(
            human,
            "blocked: {}; waiting (Ctrl-C to cancel or override)",
            told(hit)
        );
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if human.cancel_request(run) {
                return Input::Cancel;
            }
            let answer = match human.interrupted() {
                Interrupt::No => Answer::Wait,
                Interrupt::Pressed => ask_window(human, &Subject::run(run)),
                Interrupt::Confirmed => Answer::Cancel,
            };
            match answer {
                Answer::Cancel => {
                    human.cancelled(run);
                    return Input::Cancel;
                }
                Answer::Override(note) => {
                    let approval = Approval {
                        what: w.what.clone(),
                        by: w.by.to_owned(),
                        at: now(),
                        sha256: String::new(),
                        lints: Vec::new(),
                        note: Some(note),
                    };
                    let _ = journal(CLEARED, json!({ "override": approval }));
                    approvals.push(approval);
                    return Input::BlackoutClear;
                }
                Answer::Wait => {}
            }
            if Timestamp::now() >= hit.until {
                break;
            }
        }
        match check(config, w.locks, w.expected) {
            Some(next) => *hit = next,
            None => {
                let _ = journal(CLEARED, json!({ "ended": until }));
                return Input::BlackoutClear;
            }
        }
    }
}

enum Answer {
    Cancel,
    Override(String),
    Wait,
}

fn ask_window(human: &mut dyn Human, subject: &Subject) -> Answer {
    let prompt =
        "\r\nblackout: c to cancel the run, o to override with a note, Enter to keep waiting: ";
    let Line::Text(t) = ask(human, Kind::Blackout, subject, prompt) else {
        return Answer::Cancel;
    };
    match t.trim() {
        "c" => Answer::Cancel,
        "o" => match note(human, subject, "override note (empty: keep waiting): ") {
            Note::Text(n) => Answer::Override(n),
            Note::Empty => Answer::Wait,
            Note::Interrupt | Note::Eof => Answer::Cancel,
        },
        _ => Answer::Wait,
    }
}

/// The choices command's check (D88): inside a window the form stops and offers an override
/// with a note; `None` when it may run, else the human's answer: `Some(Ok(approval))` for an
/// override, `Some(Err(()))` when the form ends.
pub fn for_choices(
    config: &ProjectConfig,
    run: &str,
    input: &str,
    locks: &[String],
    by: &str,
    human: &mut dyn Human,
) -> Option<Result<Approval, ()>> {
    let hit = check(config, locks, None)?;
    say!(
        human,
        "{}: the choices command for {input} does not run",
        told(&hit)
    );
    let prompt = "override note (empty: stop the form): ";
    let note = match note(human, &Subject::run(run), prompt) {
        Note::Text(n) => n,
        _ => return Some(Err(())),
    };
    Some(Ok(Approval {
        what: format!("override:choices:{input}"),
        by: by.to_owned(),
        at: now(),
        sha256: String::new(),
        lints: Vec::new(),
        note: Some(note),
    }))
}
