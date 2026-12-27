//! `ordo claude hook <hook>` (spec 15.2): the plugin's hooks, answered by the binary. Whatever
//! happens it exits 0, because Claude Code takes exit 2 of a hook as a refusal of the call. So
//! clap never sees these arguments, and an error or a panic ends as one line on stderr.

use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Value, json};

use super::log::{self, Decision, Line};
use super::rules::Rules;

/// The most lines that the kit lets a session's start and a loaded skill add.
const START: usize = 12;
const NUDGE: usize = 8;

/// What a hook says, and what its log line has.
struct Answer {
    decision: Decision,
    rule: Option<String>,
    stdout: String,
}

impl Answer {
    fn nothing(decision: Decision) -> Answer {
        Answer {
            decision,
            rule: None,
            stdout: String::new(),
        }
    }

    fn context(event: &str, lines: &[String], rule: Option<String>) -> Answer {
        if lines.is_empty() {
            return Answer::nothing(Decision::None);
        }
        let text = lines.join("\n");
        let out =
            json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}});
        Answer {
            decision: Decision::Context,
            rule,
            stdout: out.to_string(),
        }
    }
}

/// The name of the hook when the command line is `ordo claude hook ...`; empty without one.
/// Options before `claude`, and everything after the name, are ignored: a later plugin may pass
/// what this ordo does not know.
pub(crate) fn asked(args: impl Iterator<Item = OsString>) -> Option<String> {
    let mut words = args.map(|a| a.to_string_lossy().into_owned());
    let mut next = || {
        loop {
            let word = words.next()?;
            if word == "--project" {
                words.next();
            } else if !word.starts_with('-') {
                return Some(word);
            }
        }
    };
    if next()? != "claude" || next()? != "hook" {
        return None;
    }
    Some(next().unwrap_or_default())
}

/// Runs the hook and exits 0. Its stdout is written once, after everything that can fail.
pub(crate) fn run(hook: &str) -> ExitCode {
    let started = Instant::now();
    // The line below is all that a panic says.
    std::panic::set_hook(Box::new(|_| {}));
    let mut payload = Value::Null;
    let result = catch_unwind(AssertUnwindSafe(|| {
        payload = input();
        answer(hook, &payload)
    }));
    let result = result.unwrap_or_else(|_| Err("internal error".to_owned()));
    let (answer, error) = match result {
        Ok(answer) => (answer, None),
        Err(why) => (Answer::nothing(Decision::Error), Some(why)),
    };
    let logged = catch_unwind(AssertUnwindSafe(|| {
        log::write(&Line {
            hook,
            payload: &payload,
            rule: answer.rule.as_deref(),
            decision: answer.decision,
            started,
        });
    }));
    let error = error.or_else(|| logged.err().map(|_| "the log: internal error".to_owned()));
    // Nobody is told when these two fail: the call goes on either way.
    let _ = match error {
        Some(why) => writeln!(std::io::stderr(), "ordo hook: {}", why.replace('\n', " ")),
        None => std::io::stdout().write_all(answer.stdout.as_bytes()),
    };
    ExitCode::SUCCESS
}

/// The payload of Claude Code; `Null` when there is none, or it is no JSON.
fn input() -> Value {
    let mut stdin = std::io::stdin();
    let mut bytes = Vec::new();
    if stdin.is_terminal() || stdin.read_to_end(&mut bytes).is_err() {
        return Value::Null;
    }
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> Value {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice(bytes).unwrap_or_default()
}

fn answer(hook: &str, payload: &Value) -> Result<Answer, String> {
    #[cfg(feature = "conformance")]
    assert!(std::env::var_os("ORDO_HOOK_PANIC").is_none());
    match hook {
        "session-start" | "skill-nudge" if payload.is_null() => Ok(Answer::nothing(Decision::None)),
        "session-start" => {
            let rules = Rules::load()?;
            let mut lines = rules.session(&super::version(), &super::commands());
            lines.truncate(START);
            Ok(Answer::context("SessionStart", &lines, None))
        }
        "skill-nudge" => Ok(nudge(&Rules::load()?, payload)),
        other => Err(format!("unknown hook {other:?}")),
    }
}

/// The plan rule again, when a skill that writes plans was loaded.
fn nudge(rules: &Rules, payload: &Value) -> Answer {
    let skill = payload["tool_input"]["skill"].as_str().unwrap_or_default();
    if !rules.plans(skill) {
        return Answer::nothing(Decision::None);
    }
    let mut lines = rules.nudge();
    lines.truncate(NUDGE);
    Answer::context("PostToolUse", &lines, Some(skill.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(args: &[&str]) -> Option<String> {
        asked(args.iter().map(OsString::from))
    }

    #[test]
    fn a_hook_is_found_whatever_is_around_it() {
        for args in [
            &["claude", "hook", "x"][..],
            &["--project", "dir", "claude", "hook", "x"],
            &["--project=dir", "--later", "claude", "hook", "x"],
            &["claude", "--later", "hook", "--later", "x", "y", "--z"],
        ] {
            assert_eq!(of(args).as_deref(), Some("x"), "{args:?}");
        }
        assert_eq!(of(&["claude", "hook"]).as_deref(), Some(""));
        assert_eq!(of(&["claude", "hook", "--help"]).as_deref(), Some(""));
        for args in [
            &[][..],
            &["claude"],
            &["claude", "context"],
            &["show", "claude", "hook"],
            &["--project", "claude", "hook"],
        ] {
            assert_eq!(of(args), None, "{args:?}");
        }
    }

    #[test]
    fn only_a_skill_that_writes_plans_brings_the_plan_rule() {
        let rules = Rules::load().unwrap_or_else(|e| panic!("{e}"));
        let of = |skill: Value| nudge(&rules, &json!({"tool_input": {"skill": skill}}));
        let a = of("superpowers:writing-plans".into());
        assert!(a.stdout.contains("Plans the user executes"), "{}", a.stdout);
        assert_eq!(a.rule.as_deref(), Some("superpowers:writing-plans"));
        for other in [
            "superpowers:brainstorming".into(),
            "".into(),
            Value::Null,
            3.into(),
        ] {
            assert_eq!(of(other).stdout, "");
        }
    }

    #[test]
    fn one_bom_is_dropped_and_what_is_no_json_is_nothing() {
        assert_eq!(parse(b"\xEF\xBB\xBF{\"a\":1}"), json!({"a": 1}));
        for bad in [&b""[..], b" \n", b"{no", b"\xFF\xFE", b"\xEF\xBB\xBF"] {
            assert_eq!(parse(bad), Value::Null);
        }
    }
}
