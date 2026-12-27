//! `ordo claude hook` as Claude Code starts it (spec 15.2): exit 0 whatever comes, one JSON object
//! or nothing on stdout, one line in the log.

mod common;

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use common::{Fixture, code, err, out};
use serde_json::Value;

struct Hooks {
    f: Fixture,
}

impl Hooks {
    fn new(tag: &str) -> Hooks {
        Hooks {
            f: Fixture::new(tag),
        }
    }

    fn log(&self) -> PathBuf {
        self.f.root.join("hooks/log.jsonl")
    }

    /// Runs `ordo <args>` with `input`, outside every project, with a log of the test's own.
    fn run(&self, args: &[&str], input: &[u8], more: &dyn Fn(&mut Command)) -> Output {
        let mut c = self.f.ordo(args);
        c.current_dir(&self.f.root)
            .env("ORDO_HOOK_LOG", self.log())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        more(&mut c);
        let mut child = c.spawn().unwrap_or_else(|e| panic!("{e}"));
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            // A hook that needs no input may be gone before it is written.
            let _ = stdin.write_all(input);
        }
        child.wait_with_output().unwrap_or_else(|e| panic!("{e}"))
    }

    fn lines(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.log()).unwrap_or_default();
        let one = |l: &str| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}"));
        text.lines().map(one).collect()
    }
}

const START: &[u8] = br#"{"session_id":"s1","hook_event_name":"SessionStart","source":"startup"}"#;

fn skill(name: &str) -> Vec<u8> {
    serde_json::json!({"session_id": "s1", "hook_event_name": "PostToolUse", "tool_name": "Skill",
        "tool_use_id": "t1", "tool_input": {"skill": name}})
    .to_string()
    .into_bytes()
}

/// The context that a hook adds, with its event.
fn context(o: &Output) -> (String, String) {
    assert_eq!((code(o), err(o).as_str()), (0, ""), "{}", out(o));
    let v: Value = serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("{e}: {}", out(o)));
    let of = |key: &str| {
        let text = v["hookSpecificOutput"][key].as_str();
        text.unwrap_or_else(|| panic!("{v}")).to_owned()
    };
    (of("hookEventName"), of("additionalContext"))
}

#[test]
fn a_session_starts_with_the_lines_of_claude_context() {
    let h = Hooks::new("hook-start");
    let (event, text) = context(&h.run(&["claude", "hook", "session-start"], START, &|_| {}));
    assert_eq!(event, "SessionStart");
    let lines = h.run(&["claude", "context"], b"", &|_| {});
    assert_eq!(text, out(&lines).replace("\r\n", "\n").trim_end());
    assert!(text.lines().count() == 7 && text.is_ascii());
    let log = h.lines();
    assert_eq!(log.len(), 1, "claude context writes no line: {log:?}");
    assert_eq!(
        (&log[0]["decision"], &log[0]["sid"]),
        (&"context".into(), &"s1".into())
    );
    let ts = log[0]["ts"].as_str().unwrap_or_default();
    let form = regex::Regex::new(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$");
    assert!(form.is_ok_and(|r| r.is_match(ts)), "{ts}");
}

#[test]
fn a_skill_that_writes_plans_brings_the_plan_rule_and_another_nothing() {
    let h = Hooks::new("hook-skill");
    let run = |name| h.run(&["claude", "hook", "skill-nudge"], &skill(name), &|_| {});
    let (event, text) = context(&run("superpowers:writing-plans"));
    assert_eq!(event, "PostToolUse");
    assert!(text.starts_with("Plans the user executes, in a project with .ordo/"));
    let o = run("superpowers:brainstorming");
    assert_eq!((code(&o), out(&o) + &err(&o)), (0, String::new()));
    let log = h.lines();
    let of = |i: usize| (log[i]["decision"].clone(), log[i]["rule"].clone());
    assert_eq!(
        of(0),
        ("context".into(), "superpowers:writing-plans".into())
    );
    assert_eq!(of(1), ("none".into(), Value::Null));
}

#[test]
fn whatever_the_arguments_and_the_input_are_the_exit_code_is_0() {
    let h = Hooks::new("hook-any");
    for args in [
        &["claude", "hook"][..],
        &["claude", "hook", "no-such-hook"],
        &["claude", "hook", "--help"],
    ] {
        let o = h.run(args, START, &|_| {});
        assert_eq!((code(&o), out(&o).as_str()), (0, ""), "{args:?}");
        let said = err(&o);
        assert!(
            said.starts_with("ordo hook: unknown hook") && said.lines().count() == 1,
            "{said}"
        );
    }
    assert!(h.lines().iter().all(|l| l["decision"] == "error"));
    assert_eq!(h.lines().len(), 3);

    for args in [
        &["--project", "nowhere", "claude", "hook", "session-start"][..],
        &["--later", "claude", "hook", "session-start", "--more", "x"],
    ] {
        context(&h.run(args, START, &|_| {}));
    }
    context(&h.run(
        &["claude", "hook", "session-start"],
        &[b"\xEF\xBB\xBF", START].concat(),
        &|_| {},
    ));
    for input in [&b""[..], b"{", b"\xFF\xFE\x00", b"null"] {
        for hook in ["session-start", "skill-nudge"] {
            let o = h.run(&["claude", "hook", hook], input, &|_| {});
            assert_eq!(
                (code(&o), out(&o) + &err(&o)),
                (0, String::new()),
                "{hook} {input:?}"
            );
        }
    }
}

#[test]
fn a_log_that_cannot_be_written_changes_nothing() {
    let h = Hooks::new("hook-log");
    // A folder where the file should be.
    std::fs::create_dir_all(h.log()).unwrap_or_else(|e| panic!("{e}"));
    context(&h.run(&["claude", "hook", "session-start"], START, &|_| {}));
}

/// The seams of the test build: set, they change nothing in the build that is installed.
#[cfg(not(feature = "conformance"))]
#[test]
fn the_seams_of_the_test_build_change_nothing_in_this_one() {
    let h = Hooks::new("hook-seams");
    let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../claude-kit/conformance/fixture/rules.json");
    assert!(rules.is_file());
    for (hook, input) in [
        ("session-start", START.to_vec()),
        ("skill-nudge", skill("superpowers:writing-plans")),
    ] {
        let plain = context(&h.run(&["claude", "hook", hook], &input, &|_| {}));
        let set = h.run(&["claude", "hook", hook], &input, &|c| {
            c.env("ORDO_HOOK_RULES", &rules)
                .env("ORDO_HOOK_VERSION", "9.9.9")
                .env("ORDO_HOOK_PANIC", "1");
        });
        assert_eq!(context(&set), plain, "{hook}");
    }
    assert!(
        h.lines()
            .iter()
            .all(|l| l["v"] == env!("CARGO_PKG_VERSION"))
    );
}

/// The same seams do work in the test build: else the test above would prove nothing.
#[cfg(feature = "conformance")]
#[test]
fn the_seams_change_the_rules_and_the_version_and_a_panic_is_one_line() {
    let h = Hooks::new("hook-seams-on");
    let rules =
        h.f.file("rules.json", r#"{"contextLines":["Other {version}."]}"#);
    let args = ["claude", "hook", "session-start"];
    let o = h.run(&args, START, &|c| {
        c.env("ORDO_HOOK_RULES", &rules)
            .env("ORDO_HOOK_VERSION", "9.9.9");
    });
    assert!(context(&o).1.starts_with("Other 9.9.9."), "{}", out(&o));

    for hook in ["session-start", "skill-nudge", "no-such-hook"] {
        let o = h.run(&["claude", "hook", hook], START, &|c| {
            c.env("ORDO_HOOK_PANIC", "1");
        });
        assert_eq!((code(&o), out(&o).as_str()), (0, ""));
        assert_eq!(err(&o).trim_end(), "ordo hook: internal error");
        let last = h.lines().pop().unwrap_or_default();
        assert_eq!(last["decision"], "error", "{last}");
    }

    std::fs::write(&rules, "{").unwrap_or_else(|e| panic!("{e}"));
    let o = h.run(&args, START, &|c| {
        c.env("ORDO_HOOK_RULES", &rules);
    });
    assert_eq!((code(&o), out(&o).as_str()), (0, ""));
    assert!(
        err(&o).starts_with("ordo hook: the hook rules: "),
        "{}",
        err(&o)
    );
}

/// The kit's own cases for the hooks that ordo has (C9), run by the vendored kit.
#[cfg(feature = "conformance")]
#[test]
fn the_kits_conformance_cases_pass() {
    use ordo_exec::shells::{Shell, for_test};
    let Some(pwsh) = for_test(Shell::Pwsh) else {
        return;
    };
    let kit = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../claude-kit/tools/Invoke-Kit.ps1");
    for (case, steps) in [("session-start", 1), ("skill-nudge", 2)] {
        let o = Command::new(&pwsh)
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(&kit)
            .args(["conformance", "-Name", "ordo", "-Filter", case, "-Exe"])
            .arg(env!("CARGO_BIN_EXE_ordo"))
            .env_remove("CLAUDECODE")
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        let text = out(&o) + &err(&o);
        assert_eq!(code(&o), 0, "{text}");
        assert!(
            text.contains(&format!("1 cases, {steps} steps passed, 0 failed")),
            "{text}"
        );
    }
}
