//! `choices.command` end to end (spec 7.5; D33, D35, D36, D93): its own `y`, recorded as
//! approval `choices:<input>`; the run exists from the take, so the command's rc, output and
//! values are recorded even when the run is declined or refused; an agent's value is checked
//! against the output at take; definitions from the working tree refuse it.

mod common;

use common::{Fixture, code, document_hash, err, out, record};

const PIPE: &str = r#"schema = 1
id = "cmd"
kind = "pipeline"
title = "cmd"
[inputs.target]
type = "choice"
choices.command = { executor = "sh", script = "printf 'beta\\nalpha\\n\\n'\nexit RC", timeout = "30s" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo target=[$ORDO_INPUT_TARGET]"
  no_gates = "demo"
"#;

fn setup(f: &Fixture, rc: u8, pinned: bool) {
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(
        ".ordo/pipelines/cmd.toml",
        &PIPE.replace("RC", &rc.to_string()),
    );
    if pinned {
        f.edit_project(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.commit_all();
    }
}

fn whats(r: &serde_json::Value) -> Vec<String> {
    r["approvals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["what"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_choices_command_runs_after_its_own_yes_and_its_values_are_recorded_d36() {
    let f = Fixture::new("choices-ok");
    setup(&f, 0, true);
    let mut pty = f.pty(&["start", "cmd"]);
    let text = pty.expect("run choices command for target? [y/N]");
    assert!(
        text.contains("choices command for input target, on executor sh"),
        "{text}"
    );
    assert!(text.contains("printf 'beta"), "{text}");
    pty.type_line("y");
    let text = pty.expect("input target (number");
    assert!(
        text.contains("  1  beta") && text.contains("  2  alpha"),
        "{text}"
    );
    pty.type_line("2");
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert!(pty.text().contains("target=[alpha]"), "{}", pty.text());
    let r = record(&f);
    assert_eq!(whats(&r), ["choices:target", "run"], "{r}");
    let c = &r["choices"][0];
    assert_eq!(c["input"], "target", "{r}");
    assert_eq!(c["rc"], 0, "{r}");
    assert_eq!(c["values"], serde_json::json!(["beta", "alpha"]), "{r}");
    let run = r["run"].as_str().unwrap_or_default().to_owned();
    let shown = f.run(&["show", &run, "--json"], "");
    assert_eq!(code(&shown), 0, "{}", err(&shown));
    let v: serde_json::Value = serde_json::from_str(&out(&shown)).unwrap_or_default();
    assert!(v["choices"][0].get("output").is_none(), "D93: {v}");
    assert_eq!(
        v["choices"][0]["values"],
        serde_json::json!(["beta", "alpha"])
    );
}

#[test]
fn a_started_run_with_a_command_is_listed_with_the_title_that_was_approved_d162() {
    let f = Fixture::new("choices-title");
    setup(&f, 0, false);
    let stop = f.root.join("stop").to_string_lossy().replace('\\', "/");
    let path = ".ordo/pipelines/cmd.toml";
    f.edit(
        path,
        "title = \"cmd\"",
        "title = \"cmd on {{ inputs.target }}\"",
    );
    let said = "echo target=[$ORDO_INPUT_TARGET]";
    let hang = format!("{said}; while [ ! -e '{stop}' ]; do :; done");
    f.edit(path, said, &hang);
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    pty.expect("input target (number");
    pty.type_line("2");
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("cmd: cmd on alpha"), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("target=[alpha]");
    // While it runs there is no record: the lists have the journal only.
    let list = f.run(&["runs"], "");
    let status = f.run(&["status"], "");
    std::fs::write(&stop, "").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    for o in [&list, &status, &f.run(&["runs"], "")] {
        assert!(out(o).contains("cmd on alpha"), "{}", out(o));
        assert!(!out(o).contains("{{"), "{}", out(o));
    }
    assert_eq!(record(&f)["title"], "cmd on alpha");
}

#[test]
fn declining_the_command_ends_the_run_declined_in_the_run_created_at_take_d36() {
    let f = Fixture::new("choices-no");
    setup(&f, 0, true);
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "declined", "{r}");
    assert!(r.get("choices").is_none(), "{r}");
}

#[test]
fn a_running_command_can_be_cancelled_and_the_form_ends_declined_d124() {
    let f = Fixture::new("choices-cancel");
    let started = f.root.join("started");
    let mark = started.to_string_lossy().replace('\\', "/");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let pipe = PIPE.replace(
        r"printf 'beta\\nalpha\\n\\n'\nexit RC",
        &format!(r"printf x > '{mark}'\nwhile :; do :; done"),
    );
    assert!(pipe.contains("while :"), "{pipe}");
    f.put(".ordo/pipelines/cmd.toml", &pipe);
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let begin = std::time::Instant::now();
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    while !common::exists(&started) {
        assert!(begin.elapsed().as_secs() < 30, "{}", pty.text());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    pty.type_bytes(b"\x03");
    pty.expect("cancel the run? [y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert!(begin.elapsed().as_secs() < 50, "the command was not killed");
    let r = record(&f);
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "declined", "{r}");
    assert_eq!(r["choices"][0]["reason"], "cancelled", "{r}");
    assert_eq!(whats(&r), ["choices:target"], "{r}");
}

#[test]
fn a_failing_command_or_an_agent_value_not_in_its_output_is_invalid_and_recorded_d35_d36() {
    let f = Fixture::new("choices-rc");
    setup(&f, 3, true);
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["reason"], "invalid", "{r}");
    assert_eq!(r["choices"][0]["reason"], "rc", "{r}");
    assert_eq!(r["choices"][0]["rc"], 3, "{r}");
    assert_eq!(whats(&r), ["choices:target"], "{r}");

    let f = Fixture::new("choices-agent");
    setup(&f, 0, true);
    let o = f.run(
        &["submit", "pipeline", "cmd", "--input", "target=gamma"],
        "",
    );
    assert_eq!(code(&o), 0, "checked at take, not at submit: {}", err(&o));
    let id = out(&o).trim().to_owned();
    let mut pty = f.pty(&["approve", &id]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["reason"], "invalid", "{r}");
    assert_eq!(
        r["choices"][0]["values"],
        serde_json::json!(["beta", "alpha"]),
        "{r}"
    );
}

#[test]
fn a_choices_command_from_working_tree_definitions_is_refused_d33() {
    let f = Fixture::new("choices-tree");
    setup(&f, 0, false);
    let mut pty = f.pty(&["start", "cmd"]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    assert!(
        !pty.text().contains("run choices command"),
        "{}",
        pty.text()
    );
    let r = record(&f);
    assert_eq!(r["reason"], "policy-definitions", "{r}");
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("{e}"));
    for item in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{e}")) {
        let item = item.unwrap_or_else(|e| panic!("{e}"));
        let target = to.join(item.file_name());
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            copy_dir(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), &target).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// `setup` with the `sh` executor's tree in a second clone of the definitions repo, both at
/// the pinned commit. Returns the clone.
fn with_tree(f: &Fixture) -> std::path::PathBuf {
    setup(f, 0, false);
    let there = f.root.join("there");
    let dir = there.to_string_lossy().replace('\\', "/");
    f.edit_project(
        "args = [\"-s\"]\n",
        &format!("args = [\"-s\"]\nworkdir = '{dir}'\ngit = \"git\"\n"),
    );
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    copy_dir(&f.repo(), &there);
    there
}

#[test]
fn a_failed_executor_check_refuses_the_form_before_the_prompt_d98() {
    let f = Fixture::new("choices-check");
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| "sh".to_owned());
    f.edit_project(
        "args = [\"-s\"]\n",
        &format!("args = [\"-s\"]\ncheck = ['{sh}', '-c', 'exit 1']\ncheck_timeout = \"30s\"\n"),
    );
    setup(&f, 0, true);
    let mut pty = f.pty(&["start", "cmd"]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let text = pty.text();
    assert!(!text.contains("run choices command"), "{text}");
    assert!(text.contains("CHECK FAILED"), "{text}");
    let r = record(&f);
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "policy-executor-check", "{r}");
    assert!(r.get("choices").is_none(), "{r}");
}

#[test]
fn a_tree_not_at_the_definitions_commit_refuses_the_form_before_the_prompt_d98() {
    let f = Fixture::new("choices-head");
    with_tree(&f);
    f.git(&["commit", "-q", "--allow-empty", "-m", "newer"]);
    let mut pty = f.pty(&["start", "cmd"]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    assert!(
        !pty.text().contains("run choices command"),
        "{}",
        pty.text()
    );
    let r = record(&f);
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "policy-head", "{r}");
}

#[test]
fn a_tree_that_moves_during_the_prompt_fails_the_run_before_the_spawn_d98() {
    let f = Fixture::new("choices-moved");
    let there = with_tree(&f);
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    f.git_at(&there, &["commit", "-q", "--allow-empty", "-m", "moved"]);
    pty.type_line("y");
    assert_eq!(pty.wait(), 1, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed", "{r}");
    assert_eq!(r["reason"], "tree-changed", "{r}");
    assert!(r.get("choices").is_none(), "the command never ran: {r}");
    assert_eq!(whats(&r), ["choices:target"], "{r}");
}

#[test]
fn a_clean_tree_at_the_definitions_commit_lets_the_command_run_d98() {
    let f = Fixture::new("choices-tree-ok");
    with_tree(&f);
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    pty.expect("input target (number");
    pty.type_line("1");
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(record(&f)["choices"][0]["rc"], 0);
}

const SECRETS: &str = r#"schema = 1
id = "cmd"
kind = "pipeline"
title = "cmd"
[inputs.target]
type = "choice"
choices.command = { executor = "sh", script = "echo OUTLINE-$((40+2))\necho ERRLINE-$((40+2)) >&2\nexit RC", timeout = "30s" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_set x VARVALUE-$((40+2))"
  sets = ["x"]
  no_gates = "demo"
"#;

/// The markers are made at run time (`$((40+2))`), so the script text, which agents may read,
/// does not hold them.
///
/// Every agent read command on `run`: none prints a var value, a choices output line that is
/// not a value, or choices stderr (fix 4: the journal's `step-ended` vars and `choices-ran`
/// record hold them).
fn agent_reads_withhold(f: &Fixture, run: &str, hidden: &[&str]) {
    let commands: [&[&str]; 8] = [
        &["status", run],
        &["status", run, "--json"],
        &["wait", run, "--timeout", "1s"],
        &["wait", run, "--json", "--timeout", "1s"],
        &["runs"],
        &["runs", "--json"],
        &["show", run],
        &["show", run, "--json"],
    ];
    for args in commands {
        let o = f.run(args, "");
        let all = format!("{}{}", out(&o), err(&o));
        for h in hidden {
            assert!(!all.contains(h), "{args:?} printed {h}: {all}");
        }
    }
    let o = f.run(&["log", run, "--step", "1"], "");
    assert_eq!(code(&o), 8, "log before release: {}", err(&o));
    for h in hidden {
        assert!(
            !out(&o).contains(h) && !err(&o).contains(h),
            "log printed {h}"
        );
    }
}

#[test]
fn agent_reads_never_show_journaled_vars_or_choices_output_before_release_fix4() {
    // A succeeded run, release required: its var and the command's stderr are in the journal.
    let f = Fixture::new("choices-wh-ok");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/cmd.toml", &SECRETS.replace("RC", "0"));
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    pty.expect("input target (number");
    pty.type_line("1");
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    let run = r["run"].as_str().unwrap_or_default().to_owned();
    let journal = std::fs::read_to_string(
        f.project_state()
            .join("runs")
            .join(&run)
            .join("events.jsonl"),
    )
    .unwrap_or_default();
    assert!(
        journal.contains("VARVALUE-42"),
        "step-ended holds the var: {journal}"
    );
    let stderr = f
        .project_state()
        .join("runs")
        .join(&run)
        .join("choices/target/err.raw");
    let stderr = std::fs::read_to_string(stderr).unwrap_or_default();
    assert!(
        stderr.contains("ERRLINE-42"),
        "the stderr is stored: {stderr}"
    );
    agent_reads_withhold(&f, &run, &["VARVALUE-42", "ERRLINE-42"]);
    // The same run read from its journal alone (no record, as after a crash before it).
    std::fs::remove_file(
        f.project_state()
            .join("runs")
            .join(&run)
            .join("record.json"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    agent_reads_withhold(&f, &run, &["VARVALUE-42", "ERRLINE-42"]);

    // A failing command: its output line is no value, and with its stderr it stays withheld.
    let f = Fixture::new("choices-wh-rc");
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    f.put(".ordo/pipelines/cmd.toml", &SECRETS.replace("RC", "3"));
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    let run = r["run"].as_str().unwrap_or_default().to_owned();
    let journal = std::fs::read_to_string(
        f.project_state()
            .join("runs")
            .join(&run)
            .join("events.jsonl"),
    )
    .unwrap_or_default();
    assert!(
        journal.contains("OUTLINE-42"),
        "choices-ran holds the output: {journal}"
    );
    agent_reads_withhold(&f, &run, &["OUTLINE-42", "ERRLINE-42"]);
    std::fs::remove_file(
        f.project_state()
            .join("runs")
            .join(&run)
            .join("record.json"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    agent_reads_withhold(&f, &run, &["OUTLINE-42", "ERRLINE-42"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_choices_command_whose_stream_stays_open_gives_no_values_d147() {
    let f = Fixture::new("choices-held");
    setup(&f, 0, false);
    let holds = common::holds_the_streams(&f, "choices");
    let holds = serde_json::Value::from(format!("printf 'beta\\n'\n{holds}")).to_string();
    let was = "\"printf 'beta\\\\nalpha\\\\n\\\\n'\\nexit RC\"";
    assert!(PIPE.contains(was));
    f.put(".ordo/pipelines/cmd.toml", &PIPE.replace(was, &holds));
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    let mut pty = f.pty(&["start", "cmd"]);
    pty.expect("run choices command for target? [y/N]");
    pty.type_line("y");
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    let c = &r["choices"][0];
    assert_eq!(
        (&c["rc"], &c["reason"]),
        (&0.into(), &"stream-left-open".into()),
        "{r}"
    );
}
