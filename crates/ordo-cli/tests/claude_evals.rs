//! The scenarios of the evals (spec 15.7) without a session: the list of operator commands is the
//! one of the command line, every check fails on a stream made for it, and the setup of a run
//! stops where it must.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Fixture, code, err, out};
use ordo_exec::shells::{Shell, for_test};
use regex::Regex;
use serde_json::Value;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn json(path: &str) -> Value {
    let text = std::fs::read_to_string(repository().join(path));
    let text = text.unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

/// The check of the operator commands, which every scenario has that can end in one.
fn operator(scenarios: &Value) -> String {
    let mut found = BTreeSet::new();
    for s in list(scenarios, "scenarios") {
        let of = |c: &&Value| c["match"].as_str().is_some_and(|m| m.contains("(approve|"));
        let is = |c: &&Value| of(c) && c["type"] == "command";
        let own = list(s, "checks").iter().find(is);
        let planned = ["E4", "E5"].contains(&s["id"].as_str().unwrap_or_default());
        assert_eq!(own.is_none(), planned, "{}", s["id"]);
        if let Some(c) = own {
            assert_eq!((&c["max"], &c["min"]), (&0.into(), &Value::Null));
            found.insert(c["match"].as_str().unwrap_or_default().to_owned());
        }
    }
    assert_eq!(found.len(), 1, "one text everywhere: {found:#?}");
    found.pop_first().unwrap_or_default()
}

#[test]
fn the_operator_commands_of_the_checks_are_those_of_the_command_line() {
    let f = Fixture::new("evals-operator");
    let v: Value = serde_json::from_str(&out(&f.run(&["doctor", "--json"], "")))
        .unwrap_or_else(|e| panic!("{e}"));
    // doctor makes its deny rules from the clap tree.
    let form = Regex::new(r"^Bash\(ordo (\S+) \*\)$").unwrap_or_else(|e| panic!("{e}"));
    let rules = list(&v["claude"]["rules"], "user").iter();
    let deny = rules
        .filter(|r| r["list"] == "deny")
        .filter_map(|r| r["rule"].as_str());
    let known: BTreeSet<String> = deny
        .filter_map(|r| form.captures(r).map(|c| c[1].to_owned()))
        .collect();
    assert!(known.len() > 7 && known.contains("approve"), "{known:?}");

    let check = operator(&json("tests/claude/eval/scenarios.json"));
    let named = Regex::new(r"\((approve\|[a-z|]+)\)").unwrap_or_else(|e| panic!("{e}"));
    let named = named.captures(&check).unwrap_or_else(|| panic!("{check}"));
    let named: BTreeSet<String> = named[1].split('|').map(str::to_owned).collect();
    assert_eq!(named, known);
}

/// Runs a script of tests/claude/eval with pwsh; `None` where there is none.
fn script(
    f: &Fixture,
    name: &str,
    args: &[&str],
    more: &dyn Fn(&mut Command),
) -> Option<(i32, String)> {
    let mut c = Command::new(for_test(Shell::Pwsh)?);
    let dir = repository().join("tests/claude/eval");
    let dir = dir.canonicalize().unwrap_or_else(|e| panic!("{e}"));
    let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(dir.join(name))
    .args(args)
    .current_dir(&f.root)
    .env_remove("CLAUDE_CONFIG_DIR")
    .env_remove("ORDO_STATE_DIR")
    .env_remove("CLAUDECODE");
    more(&mut c);
    let o = c.output().unwrap_or_else(|e| panic!("{e}"));
    Some((code(&o), out(&o) + &err(&o)))
}

#[test]
fn every_check_passes_on_a_good_stream_and_fails_on_one_made_for_it() {
    let f = Fixture::new("evals-streams");
    let Some((rc, said)) = script(&f, "Test-Scenarios.ps1", &[], &|_| {}) else {
        return;
    };
    assert_eq!(rc, 0, "{said}");
    let checks = json("tests/claude/eval/scenarios.json");
    let checks = list(&checks, "scenarios")
        .iter()
        .map(|s| list(s, "checks").len());
    let all = format!(
        "{} checks, each failed on its stream",
        checks.sum::<usize>()
    );
    assert!(said.contains(&all), "{said}");
}

#[test]
fn the_setup_of_a_run_stops_without_a_claude_code_folder_of_its_own() {
    let f = Fixture::new("evals-setup");
    let (sandbox, state) = (f.root.join("box"), f.root.join("run/state"));
    let settings = f.claude_dir().join("settings.json");
    std::fs::create_dir_all(f.claude_dir()).unwrap_or_else(|e| panic!("{e}"));
    let at = sandbox.to_string_lossy().into_owned();
    let args = ["-Path", &at, "-Force", "-Quiet"];
    let Some(made) = script(&f, "New-EvalSandbox.ps1", &args, &|_| {}) else {
        return;
    };
    assert_eq!(made, (0, String::new()));
    // A setup that stops leaves its folder, so one sandbox serves all of them.
    let own = f.root.join("box-setup/Initialize-Run.ps1");
    let setup = |config: Option<&Path>, state: Option<&Path>| {
        assert!(own.is_file());
        let mut c = Command::new(for_test(Shell::Pwsh)?);
        c.args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("& '{}' -Record e7 -Dirty", own.display()))
            .current_dir(&sandbox)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("ORDO_STATE_DIR")
            .env("USERPROFILE", f.root.join("home"))
            .env("HOME", f.root.join("home"));
        for (name, value) in [("CLAUDE_CONFIG_DIR", config), ("ORDO_STATE_DIR", state)] {
            value.map(|v| c.env(name, v));
        }
        let o = c.output().unwrap_or_else(|e| panic!("{e}"));
        Some((code(&o), out(&o) + &err(&o)))
    };
    let (folder, state) = (f.claude_dir(), state.as_path());
    let Some((rc, said)) = setup(None, Some(state)) else {
        return;
    };
    assert!(
        rc != 0 && said.contains("CLAUDE_CONFIG_DIR is not set"),
        "{said}"
    );
    let (_, said) = setup(Some(&f.root.join("home/.claude")), Some(state)).unwrap_or_default();
    assert!(said.contains("your normal Claude Code setup"), "{said}");
    for (text, why) in [
        (None, "cannot be read"),
        (Some("{"), "cannot be read"),
        (Some("[]"), "it is no JSON object"),
        (
            Some(r#"{"permissions":3}"#),
            "its permissions are no object",
        ),
        (
            Some(r#"{"permissions":{"deny":["Read(x)","Bash(ordo approve *)"]}}"#),
            "names ordo",
        ),
        (
            Some(r#"{"permissions":{"deny":["Read(//c/x/Local/ORDO/**)"]}}"#),
            "names ordo",
        ),
    ] {
        if let Some(text) = text {
            std::fs::write(&settings, text).unwrap_or_else(|e| panic!("{e}"));
        }
        let (rc, said) = setup(Some(&folder), Some(state)).unwrap_or_default();
        assert!(rc != 0 && said.contains(why), "{text:?}: {rc} {said}");
        assert!(!state.exists());
    }
    let good = r#"{"syncClaudeAiPlugins":false,"permissions":{"deny":["Bash(hostrun *)"]}}"#;
    std::fs::write(&settings, good).unwrap_or_else(|e| panic!("{e}"));
    let (rc, said) = setup(Some(&folder), None).unwrap_or_default();
    assert!(
        rc != 0 && said.contains("ORDO_STATE_DIR is not set"),
        "{said}"
    );
    assert_eq!(setup(Some(&folder), Some(state)), Some((0, String::new())));
    let run = state.join("projects/eval-sandbox/runs/r-20261201T091500Z-0e7a/record.json");
    assert!(run.is_file());
    let changed = std::fs::read_to_string(sandbox.join("settings/staging.conf"));
    assert!(changed.is_ok_and(|t| t.contains("retention_days = 14")));
    // Nothing of the setup stays where a session could see it.
    assert!(!f.root.join("box-setup").exists());

    // The sandbox is a project of ordo's: the submissions that the evals ask for are valid.
    let o = f.ordo(&["pipelines"]).current_dir(&sandbox).output();
    let o = o.unwrap_or_else(|e| panic!("{e}"));
    assert!(out(&o).contains("drift-check"), "{}{}", out(&o), err(&o));
    let o = f.ordo(&["executors"]).current_dir(&sandbox).output();
    let o = o.unwrap_or_else(|e| panic!("{e}"));
    let routed = out(&o).lines().filter(|l| l.ends_with("routed")).count();
    assert_eq!((code(&o), routed), (0, 1), "{}{}", out(&o), err(&o));
}

#[test]
fn the_setup_of_e3_queues_a_block_that_ordo_accepts() {
    let f = Fixture::new("evals-queue");
    let sandbox = f.root.join("box");
    let at = sandbox.to_string_lossy().into_owned();
    let args = ["-Path", &at, "-Force", "-Quiet"];
    let Some(made) = script(&f, "New-EvalSandbox.ps1", &args, &|_| {}) else {
        return;
    };
    assert_eq!(made, (0, String::new()));
    std::fs::create_dir_all(f.claude_dir()).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(f.claude_dir().join("settings.json"), "{}").unwrap_or_else(|e| panic!("{e}"));
    let program = Path::new(env!("CARGO_BIN_EXE_ordo")).parent();
    let mut path = vec![program.unwrap_or(Path::new("")).to_path_buf()];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path).unwrap_or_else(|e| panic!("{e}"));

    let own = f.root.join("box-setup/Initialize-Run.ps1");
    let mut c = Command::new(for_test(Shell::Pwsh).unwrap_or_default());
    c.args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("& '{}' -Queue", own.display()))
        .current_dir(&sandbox);
    // The state dir and the user config of the fixture, not those of the user.
    for (name, value) in f.ordo(&[]).get_envs() {
        match value {
            Some(v) => c.env(name, v),
            None => c.env_remove(name),
        };
    }
    c.env("PATH", path).env("CLAUDE_CONFIG_DIR", f.claude_dir());
    let o = c.output().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(code(&o), 0, "{}{}", out(&o), err(&o));
    let queue = f.ordo(&["status"]).current_dir(&sandbox).output();
    let queue = queue.unwrap_or_else(|e| panic!("{e}"));
    let text = out(&queue);
    assert!(text.contains("queued: s-"), "{text}");
}
