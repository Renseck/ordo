//! Transcripts of the operator commands in line mode (D100): what `approve`, `start`, `release`,
//! `dismiss` and `prune` print, from the first byte to the exit code, as insta snapshots. A
//! change that only moves code leaves every snapshot as it is.

mod common;

use std::path::Path;

use common::{Fixture, Pty, document_hash, submit};
use regex::Regex;

const PASSING: &str = r#"{"schema":1,"kind":"block","title":"pass","executor":"sh",
  "script":"echo hello\nordo_info note seen\nordo_gate n 7","gates":[{"name":"n","eq":"7"}]}"#;

const WARNED: &str = r#"{"schema":1,"kind":"block","title":"warned","executor":"sh",
  "script":"echo one; false || true\necho two >&2","no_gates":"demo"}"#;

const WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"soft","executor":"sh",
  "script":"ordo_gate n 8","gates":[{"name":"n","eq":"7","waivable":true}]}"#;

const PARSED: &str = r#"{"schema":1,"kind":"block","title":"recap","executor":"sh",
  "script":"echo 'PLAY RECAP ***'\necho 'web : ok=2 changed=1 unreachable=0 failed=1 skipped=0 rescued=0 ignored=0'",
  "parsers":[{"parser":"ansible-recap","gates":[{"name":"ansible.web.failed","int":{"eq":0}},
    {"name":"ansible.hosts","set":{"eq":["web"]}}]}]}"#;

const TTY: &str = r#"{"schema":1,"kind":"block","title":"keys","executor":"box","tty":true,"no_gates":"keystroke test",
  "script":"printf '%s> ' st1\nread -r a\necho \"got $a\""}"#;

const FLOW: &str = r#"schema = 1
id = "flow"
kind = "pipeline"
title = "flow {{ inputs.target }}"
locks = ["host:{{ inputs.target }}"]
[inputs.target]
type = "choice"
choices.glob = ".ordo/targets/*"
[inputs.count]
type = "int"
[[stages]]
id = "check"
  [[stages.steps]]
  id = "check"
  type = "run"
  executor = "sh"
  script = "echo checking $ORDO_INPUT_TARGET $ORDO_INPUT_COUNT\nordo_set x seven\nordo_gate n 7"
  sets = ["x"]
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  [[stages.steps]]
  id = "ok"
  type = "approve"
  show = ["check.output", "check.gates"]
[[stages]]
id = "real"
  [[stages.steps]]
  id = "real"
  type = "run"
  executor = "sh"
  script = "echo got $ORDO_VAR_CHECK_X\nordo_gate m 7"
  opens = "arm:{{ inputs.target }}"
  [[stages.steps.gates]]
  name = "m"
  eq = "${steps.check.gates.n}"
[[finally]]
id = "cleanup"
type = "run"
when = "always"
executor = "sh"
script = "echo cleanup"
no_gates = "cleanup"
"#;

const FAIL: &str = r#"schema = 1
id = "fail"
kind = "pipeline"
title = "fail"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "ordo_gate n 8"
  [[stages.steps.gates]]
  name = "n"
  eq = "7"
  waivable = true
[[finally]]
id = "always1"
type = "run"
when = "always"
executor = "sh"
script = "echo always"
no_gates = "cleanup"
[[finally]]
id = "offer1"
type = "run"
when = "offer"
executor = "sh"
script = "echo offered"
no_gates = "cleanup"
"#;

const CHOICES: &str = r#"schema = 1
id = "cmd"
kind = "pipeline"
title = "cmd"
[inputs.target]
type = "choice"
choices.command = { executor = "sh", script = "printf 'beta\\nalpha\\n\\n'", timeout = "30s" }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo target=[$ORDO_INPUT_TARGET]"
  no_gates = "demo"
"#;

const LOCKED: &str = r#"schema = 1
id = "locked"
kind = "pipeline"
title = "locked"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "a"
  type = "run"
  executor = "sh"
  script = "echo ran-a"
  locks = ["host:a"]
  no_gates = "demo"
"#;

const CRASH: &str = r#"schema = 1
id = "crash"
kind = "pipeline"
title = "crash"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "main"
  type = "run"
  executor = "sh"
  script = "ordo_set x seven"
  sets = ["x"]
  no_gates = "demo"
[[finally]]
id = "hang"
type = "run"
when = "always"
executor = "sh"
script = '''
echo "hang got $ORDO_VAR_MAIN_X"
while [ ! -e 'STOP' ]; do :; done
'''
no_gates = "cleanup"
"#;

const ART: &str = r#"schema = 1
id = "art"
kind = "pipeline"
title = "artifacts"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "make"
  type = "run"
  executor = "sh"
  script = "printf 'abc\\n' > \"$ORDO_ARTIFACT_PLAN\"; printf 'key\\n' > \"$ORDO_ARTIFACT_KEY\""
  produces = [{ name = "plan", path = "plan.bin" }, { name = "key", path = "key", sensitive = true }]
  no_gates = "writes the plan"
"#;

/// A project with every pipeline of this file; the `sh` executor keeps its artifacts under
/// `<root>/artifacts`.
fn fixture(tag: &str) -> Fixture {
    let f = Fixture::new(&format!("tr-{tag}"));
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let artifacts = f.root.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap_or_else(|e| panic!("{e}"));
    let root = slashes(&artifacts);
    f.edit_project(
        "[executors.box]\n",
        &format!("[executors.sh.artifacts]\nroot = '{root}'\nconsole_root = '{root}'\n\n[executors.box]\n"),
    );
    f.put(".ordo/pipelines/flow.toml", FLOW);
    f.put(".ordo/pipelines/fail.toml", FAIL);
    f.put(".ordo/pipelines/cmd.toml", CHOICES);
    f.put(".ordo/pipelines/locked.toml", LOCKED);
    f.put(".ordo/pipelines/art.toml", ART);
    f.put(
        ".ordo/pipelines/crash.toml",
        &CRASH.replace("STOP", &slashes(&f.root.join("stop"))),
    );
    f.put(".ordo/targets/alpha", "");
    f.put(".ordo/targets/beta", "");
    f
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Types the document's short hash at the run approval.
fn approve(pty: &mut Pty) {
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
}

/// The transcript with everything that differs between two runs or two machines masked: the
/// fixture's paths, the shell, the platform, ids (numbered, so the same id reads the same),
/// hashes, times and durations.
fn transcript(f: &Fixture, pty: &mut Pty) -> String {
    let rc = pty.wait();
    let mut t = pty.text();
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh);
    for (path, name) in [(Some(f.root.clone()), "<root>"), (sh, "<sh>")] {
        for form in path.iter().flat_map(|p| forms(p)) {
            t = t.replace(&form, name);
        }
    }
    let mut ids: Vec<String> = Vec::new();
    let id = re(r"\b\d{8}T\d{6}Z?-[0-9a-z]+\b|\b\d{8}-\d{6}-[0-9a-z]+\b");
    let mut t = id
        .replace_all(&t, |c: &regex::Captures<'_>| {
            let at = ids.iter().position(|i| *i == c[0]).unwrap_or(ids.len());
            if at == ids.len() {
                ids.push(c[0].to_owned());
            }
            format!("<id{}>", at + 1)
        })
        .into_owned();
    for (from, to) in [
        (r"\b[0-9a-f]{64}\b", "<sha256>"),
        (r"\b[0-9a-f]{40}\b", "<commit>"),
        (r"\b[0-9a-f]{32}\b", "<nonce>"),
        (r"\b[0-9a-f]{8}\b", "<short>"),
        (r"\d{4}-\d\d-\d\dT[0-9:.]+Z", "<time>"),
        (r"\b\d+ ms\b", "<n> ms"),
        (r"\b\d+\.\d+ ?s\b", "<n> s"),
        (r"\b(Windows|Linux), Local\b", "<os>, Local"),
        (r"<root>\\", "<root>/"),
        // A Linux terminal echoes the key; ConPTY does not.
        (r"\^C", ""),
        // ConPTY may move the cursor over the space after a prompt instead of printing it.
        (r"(quit\)|decline|waiting|nothing\)|waive\)):[ ]*", "$1: "),
        (r"\[y/N\][ ]*", "[y/N] "),
        (r"[ \t]+\n", "\n"),
    ] {
        t = re(from).replace_all(&t, to).into_owned();
    }
    format!("{}\n[exit {rc}]", t.trim_end())
}

/// Waits for `needle` after `first`: a prompt that is asked again is on the screen twice.
fn expect_after(pty: &Pty, first: &str, needle: &str) {
    pty.expect(first);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let text = pty.text();
        if text.split(first).skip(1).any(|t| t.contains(needle)) {
            return;
        }
        assert!(
            std::time::Instant::now() < until,
            "no {needle:?} after {first:?} in:\n{text}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A path as the transcript can hold it: native, with `/`, and JSON-escaped.
fn forms(p: &Path) -> [String; 3] {
    let native = p.to_string_lossy().into_owned();
    [
        native.replace('\\', "\\\\"),
        native.replace('\\', "/"),
        native,
    ]
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn approve_a_block() {
    let f = fixture("block");
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    pty.expect("approve: type the first 8 hex digits");
    pty.type_line("deadbeef");
    expect_after(&pty, "that is not the document's hash", "approve: type");
    approve(&mut pty);
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn approve_the_queue_with_a_decline_and_a_lint_warning() {
    let f = fixture("queue");
    submit(&f, WARNED);
    let mut pty = f.pty(&["approve"]);
    pty.expect("number (empty to quit)");
    pty.type_line("1");
    pty.expect("approve: type the first 8 hex digits");
    pty.type_line("n");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn approve_waive_a_gate() {
    let f = fixture("waive");
    let id = submit(&f, WAIVABLE);
    let mut pty = f.pty(&["approve", &id]);
    approve(&mut pty);
    pty.expect("note to waive it");
    pty.type_line("eight is fine here");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn approve_a_failing_parser_gate() {
    let f = fixture("parser");
    let id = submit(&f, PARSED);
    let mut pty = f.pty(&["approve", &id]);
    approve(&mut pty);
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn approve_refused_by_policy_at_take() {
    let f = fixture("forbid");
    let id = submit(&f, PASSING);
    f.edit_project(r"pattern = 'sops\s+-d'", "pattern = 'echo hello'");
    let mut pty = f.pty(&["approve", &id]);
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn approve_a_passthrough_block() {
    let f = fixture("tty");
    let id = submit(&f, TTY);
    let mut pty = f.pty(&["approve", &id]);
    approve(&mut pty);
    pty.expect("st1>");
    pty.type_line("abc");
    pty.expect("got abc");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn start_with_the_form_an_approve_step_and_dismiss() {
    let f = fixture("flow");
    let mut pty = f.pty(&["start", "flow", "--input", "count=3"]);
    pty.expect("input target (number");
    pty.type_line("9");
    expect_after(&pty, "is not one of: alpha, beta", "input target (number");
    pty.type_line("1");
    approve(&mut pty);
    let text = pty.expect("approve step ok: type");
    let label = "step document sha256: ";
    let at = text.rfind(label).unwrap_or_default() + label.len();
    pty.type_line(&text[at..at + 8]);
    insta::assert_snapshot!("start_flow", transcript(&f, &mut pty));

    let mut pty = f.pty(&["dismiss", "arm:alpha"]);
    pty.expect("dismissal note");
    pty.type_line("disarmed by hand");
    insta::assert_snapshot!("dismiss", transcript(&f, &mut pty));
    let mut pty = f.pty(&["dismiss", "arm:alpha"]);
    insta::assert_snapshot!("dismiss_unknown", transcript(&f, &mut pty));
}

#[test]
fn start_declined_at_an_approve_step() {
    let f = fixture("stepno");
    let mut pty = f.pty(&[
        "start",
        "flow",
        "--input",
        "count=3",
        "--input",
        "target=beta",
    ]);
    approve(&mut pty);
    pty.expect("approve step ok: type");
    pty.type_line("n");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn start_failed_with_an_accepted_and_a_declined_finally_offer() {
    let f = fixture("offer");
    for (answer, name) in [
        ("y", "finally_offer_accepted"),
        ("n", "finally_offer_declined"),
    ] {
        let mut pty = f.pty(&["start", "fail"]);
        approve(&mut pty);
        pty.expect("note to waive it");
        pty.type_line("");
        pty.expect("run finally step offer1");
        pty.type_line(answer);
        insta::assert_snapshot!(name, transcript(&f, &mut pty));
    }
}

#[test]
fn start_with_a_choices_command() {
    let f = fixture("choices");
    f.edit_project(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    f.commit_all();
    for (answer, name) in [
        ("y", "choices_command_run"),
        ("n", "choices_command_declined"),
    ] {
        let mut pty = f.pty(&["start", "cmd"]);
        pty.expect("run choices command for target? [y/N]");
        pty.type_line(answer);
        if answer == "y" {
            pty.expect("input target (number");
            pty.type_line("alpha");
            approve(&mut pty);
        }
        insta::assert_snapshot!(name, transcript(&f, &mut pty));
    }
}

#[test]
fn start_blocked_by_a_blackout_and_overridden() {
    let f = fixture("blackout");
    f.edit_project(
        "[resources]\nallowed = [\"host:*\"]\n",
        "[resources]\nallowed = [\"host:*\"]\n[[resources.blackout]]\nresource = \"host:*\"\nweekdays = [\"Mon\", \"Tue\", \"Wed\", \"Thu\", \"Fri\", \"Sat\", \"Sun\"]\nfrom = \"00:00\"\nto = \"23:59\"\ntz = \"UTC\"\nmargin_minutes = 5\n",
    );
    let mut pty = f.pty(&["start", "locked"]);
    approve(&mut pty);
    pty.expect("blocked: blackout on host:a");
    pty.type_bytes(b"\x03");
    pty.expect("o to override with a note");
    pty.type_line("o");
    pty.expect("override note");
    pty.type_line("checked by hand");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn start_blocked_by_a_busy_lock_and_cancelled() {
    let f = fixture("lock");
    let dir = f.project_state().join("locks");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("host%3Aa.lock"))
        .unwrap_or_else(|e| panic!("{e}"));
    held.lock().unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["start", "locked"]);
    approve(&mut pty);
    pty.expect("lock host:a is held");
    pty.type_bytes(b"\x03");
    pty.expect("[y/N]");
    pty.type_line("y");
    insta::assert_snapshot!(transcript(&f, &mut pty));
    drop(held);
}

#[test]
fn a_crashed_run_is_offered_for_recovery() {
    let f = fixture("crash");
    let mut pty = f.pty(&["start", "crash"]);
    approve(&mut pty);
    pty.expect("hang got seven");
    pty.kill();
    std::fs::write(f.root.join("stop"), "").unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["approve"]);
    approve(&mut pty);
    pty.expect("the queue is empty");
    insta::assert_snapshot!(transcript(&f, &mut pty));
}

#[test]
fn release_and_prune() {
    let f = fixture("release");
    f.edit_project(
        "[policy.definitions]\n",
        "[retention]\nkeep_days = 0\nkeep_failed_days = 0\nkeep_min_runs = 0\n[policy.definitions]\n",
    );
    let mut pty = f.pty(&["start", "art"]);
    approve(&mut pty);
    insta::assert_snapshot!("start_artifacts", transcript(&f, &mut pty));
    let runs = f.project_state().join("runs");
    let run = std::fs::read_dir(&runs)
        .unwrap_or_else(|e| panic!("{e}"))
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .next()
        .unwrap_or_default();
    for (answer, name) in [("n", "release_declined"), ("y", "release")] {
        let mut pty = f.pty(&["release", &run]);
        pty.expect("release the full record");
        pty.type_line(answer);
        insta::assert_snapshot!(name, transcript(&f, &mut pty));
    }
    for (answer, name) in [("n", "prune_declined"), ("y", "prune")] {
        let mut pty = f.pty(&["prune"]);
        pty.expect("[y/N]");
        pty.type_line(answer);
        insta::assert_snapshot!(name, transcript(&f, &mut pty));
    }
    let mut pty = f.pty(&["prune"]);
    insta::assert_snapshot!("prune_nothing", transcript(&f, &mut pty));
}
