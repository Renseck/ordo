//! Sensitive artifacts of a step that does not end well (spec 11.8, D194): however the step ended,
//! the file is gone after the run, the record says so, and `status` and `doctor` agree. The script
//! itself looks whether the file is there and prints a marker, so a file that was never written
//! does not pass for one that was deleted.

mod common;

use common::{Fixture, Pty, code, document_hash, err, exists, out, record};
use serde_json::{Value, json};

/// Writes the artifact `plan` and says so when it is there. The marker is computed, so it is not in
/// the approval view.
const WRITE: &str = r#"
printf 'abc\n' > "$ORDO_ARTIFACT_PLAN"
[ -s "$ORDO_ARTIFACT_PLAN" ] && echo "there-$((1 + 1))"
"#;
const THERE: &str = "there-2";

/// The coreutils, also without them on PATH (`CLAUDE.md`, known failure 1).
const TOOLS: &str = "PATH=/usr/bin:/bin:$PATH\n";

const PLAN: &str = r#"produces = [{ name = "plan", path = "plan.bin", sensitive = true }]"#;

/// A step or, with `more` naming `when`, the body of a finally step.
fn body(id: &str, script: &str, more: &str) -> String {
    format!(
        "id = \"{id}\"\ntype = \"run\"\nexecutor = \"sh\"\nno_gates = \"demo\"\nscript = '''\n{script}\n'''\n{more}\n"
    )
}

fn step(id: &str, script: &str, more: &str) -> String {
    format!("[[stages.steps]]\n{}", body(id, script, more))
}

fn finally(id: &str, script: &str, more: &str) -> String {
    format!("[[finally]]\nwhen = \"always\"\n{}", body(id, script, more))
}

/// A project whose `sh` has artifacts, with the pipeline `sens` of these steps.
fn fixture(tag: &str, steps: &str) -> Fixture {
    let f = Fixture::new(&format!("sens-{tag}"));
    f.edit_project(
        "name = \"Example\"\n",
        "name = \"Example\"\npipelines = [\".ordo/pipelines/*.toml\"]\n",
    );
    let root = f.root.join("artifacts");
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let root = root.to_string_lossy().replace('\\', "/");
    f.edit_project(
        "[executors.box]\n",
        &format!("[executors.sh.artifacts]\nroot = '{root}'\nconsole_root = '{root}'\n\n[executors.box]\n"),
    );
    f.put(
        ".ordo/pipelines/sens.toml",
        &format!(
            "schema = 1\nid = \"sens\"\nkind = \"pipeline\"\ntitle = \"sens\"\n[[stages]]\nid = \"only\"\n{steps}"
        ),
    );
    f
}

/// Starts the pipeline and approves it.
fn begin(f: &Fixture) -> Pty {
    let mut pty = f.pty(&["start", "sens"]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty
}

/// Runs the pipeline to its end: the exit code and what the terminal showed.
fn run(f: &Fixture) -> (u32, String) {
    let mut pty = begin(f);
    let rc = pty.wait();
    (rc, pty.text())
}

/// Cancels the only run from a second terminal; both end with 3.
fn cancel(f: &Fixture, client: &mut Pty) {
    let mut pty = f.pty(&["cancel", &run_id(f)]);
    pty.expect("[y/N]");
    pty.type_line("y");
    assert_eq!(client.wait(), 3, "{}", client.text());
    assert_eq!(pty.wait(), 3, "{}", pty.text());
}

fn run_id(f: &Fixture) -> String {
    let runs = std::fs::read_dir(f.project_state().join("runs"));
    let ids = runs.unwrap_or_else(|e| panic!("{e}")).flatten();
    let mut ids = ids.map(|e| e.file_name().to_string_lossy().into_owned());
    ids.next().unwrap_or_else(|| panic!("no run"))
}

/// A path in the run's artifact directory.
fn artifact(f: &Fixture, name: &str) -> std::path::PathBuf {
    f.root.join("artifacts").join(run_id(f)).join(name)
}

/// Whether nothing is at `path`, also no link whose target is gone.
fn gone(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// The run's `artifact-deleted` events, without their times.
fn deletions(f: &Fixture) -> Vec<Value> {
    let path = f.project_state().join("runs").join(run_id(f));
    let text = std::fs::read_to_string(path.join("events.jsonl"));
    let text = text.unwrap_or_else(|e| panic!("{e}"));
    let events = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok());
    events
        .filter(|e| e["ev"] == "artifact-deleted")
        .map(|e| json!([e["n"], e["name"], e["deleted"], e["detail"]]))
        .collect()
}

/// What `status` and `doctor` list, which must agree, and what `status` says as text.
fn leftovers(f: &Fixture) -> (Value, String) {
    let read = |command: &str| -> Value {
        let o = f.run(&[command, "--json"], "");
        serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}: {}", err(&o)))
    };
    let status = read("status")["sensitive_leftovers"].clone();
    let doctor = read("doctor")["sensitive_leftovers"].clone();
    assert!(status.is_array(), "{status}");
    assert_eq!(status, doctor);
    // doctor's text has the list as it is.
    let doctor = out(&f.run(&["doctor"], ""));
    let line = format!("sensitive_leftovers: {status}");
    assert!(doctor.contains(&line), "{line}: {doctor}");
    (status, out(&f.run(&["status"], "")))
}

fn nothing_left(f: &Fixture) {
    let (list, text) = leftovers(f);
    println!("status and doctor: {list}");
    assert_eq!(list, json!([]));
    assert!(!text.contains("sensitive artifact not deleted"), "{text}");
}

/// The artifact records of the main step `i`, shown for the report of a failure.
fn artifacts(r: &Value, i: usize) -> Value {
    let list = r["steps"][i]["artifacts"].clone();
    println!("record: {list}");
    list
}

/// The record of a file that was written, never hashed, and deleted.
fn unhashed() -> Value {
    json!([{ "name": "plan", "role": "produced", "deleted": true, "sensitive": true }])
}

#[test]
fn a_file_of_a_step_with_the_wrong_rc_is_deleted() {
    let f = fixture("rc", &step("make", &format!("{WRITE}exit 1"), PLAN));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["steps"][0]["reason"]),
        (&json!("failed"), &json!("rc"))
    );
    assert_eq!(artifacts(&r, 0), unhashed(), "{r}");
    nothing_left(&f);

    // A record without a sha256 is released and read like any other.
    let id = run_id(&f);
    let mut pty = f.pty(&["release", &id]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(code(&shown), 0, "{}", err(&shown));
    let v: Value = serde_json::from_str(&out(&shown)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["released"], true, "{v}");
    assert_ne!(v["release_mismatch"], true, "{v}");
    assert!(!err(&shown).contains("mismatch"), "{}", err(&shown));
    assert_eq!(v["steps"][0]["artifacts"], unhashed(), "{v}");
}

#[test]
fn a_file_of_a_step_that_timed_out_is_deleted() {
    let script = format!("{TOOLS}{WRITE}while :; do sleep 0.2; done");
    // Long enough for a slow machine to write the file first.
    let more = format!("{PLAN}\ntimeout = \"8s\"");
    let f = fixture("timeout", &step("make", &script, &more));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["steps"][0]["reason"]),
        (&json!("failed"), &json!("timeout"))
    );
    assert_eq!(artifacts(&r, 0), unhashed(), "{r}");
    nothing_left(&f);
}

#[test]
fn a_file_of_a_step_that_was_cancelled_is_deleted() {
    let script = format!("{TOOLS}{WRITE}while :; do sleep 0.2; done");
    let f = fixture("cancel", &step("make", &script, PLAN));
    let mut client = begin(&f);
    client.expect(THERE);
    assert!(exists(&artifact(&f, "plan.bin")));
    cancel(&f, &mut client);
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(r["state"], "cancelled", "{r}");
    assert_eq!(artifacts(&r, 0), unhashed(), "{r}");
    nothing_left(&f);
}

/// A step whose parser script is `script`; the parser needs an artifact.
fn parsed(script: &str, parser: &str) -> String {
    let more = format!(
        "{PLAN}\n[[stages.steps.parsers]]\nparser = \"terraform-plan\"\nartifact = \"plan\"\nscript = '''\n{parser}\n'''\n\
         [[stages.steps.parsers.gates]]\nname = \"tf.add\"\nint = {{ eq = 1 }}\n"
    );
    step("make", script, &more).replace("no_gates = \"demo\"\n", "")
}

/// Hashed before the parser ran, so its record was there before D194 too.
#[test]
fn a_file_is_deleted_when_the_parser_script_is_cancelled() {
    let seen = "$ORDO_ARTIFACT_PLAN.seen";
    let parser = format!(
        "{TOOLS}[ -s \"$ORDO_ARTIFACT_PLAN\" ] && : > \"{seen}\"\nwhile :; do sleep 0.2; done"
    );
    let f = fixture("parser", &parsed(WRITE, &parser));
    let mut client = begin(&f);
    client.expect(THERE);
    // A parser script shows nothing on the terminal.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !exists(&artifact(&f, "plan.bin.seen")) {
        assert!(std::time::Instant::now() < until, "{}", client.text());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    cancel(&f, &mut client);
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(r["state"], "cancelled", "{r}");
    let list = artifacts(&r, 0);
    assert_eq!(list[0]["sha256"].as_str().map(str::len), Some(64), "{r}");
    assert_eq!(list[0]["deleted"], true, "{r}");
    nothing_left(&f);
}

#[test]
fn a_step_that_fails_before_it_writes_has_an_absent_file() {
    let script = format!("echo \"early-$((1 + 1))\"\nexit 1\n{WRITE}");
    let f = fixture("early", &step("make", &script, PLAN));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains("early-2") && !text.contains(THERE), "{text}");
    let r = record(&f);
    let mut absent = unhashed();
    absent[0]["detail"] = json!("already-absent");
    assert_eq!(artifacts(&r, 0), absent, "{r}");
    nothing_left(&f);
}

/// Only on Linux: on Windows `ln -s` of MSYS makes a copy.
#[cfg(unix)]
#[test]
fn a_symlink_goes_and_what_it_points_to_stays() {
    let script = format!(
        "{TOOLS}printf keep > \"$ORDO_ARTIFACTS/target.txt\"\nln -s target.txt \"$ORDO_ARTIFACT_PLAN\"\n\
         [ -L \"$ORDO_ARTIFACT_PLAN\" ] && [ -s \"$ORDO_ARTIFACT_PLAN\" ] && echo \"there-$((1 + 1))\""
    );
    let f = fixture("link", &step("make", &script, PLAN));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    let target = std::fs::read_to_string(artifact(&f, "target.txt"));
    assert_eq!(target.unwrap_or_default(), "keep");
    let r = record(&f);
    assert_eq!(r["steps"][0]["reason"], "artifact-missing", "{r}");
    assert_eq!(artifacts(&r, 0), unhashed(), "{r}");
    nothing_left(&f);
}

/// A directory at the path stays, is listed everywhere, and is off the list once it is gone.
fn a_directory(tag: &str, rc: u32, reason: &str) {
    let script = format!(
        "{TOOLS}mkdir \"$ORDO_ARTIFACT_PLAN\"\nprintf x > \"$ORDO_ARTIFACT_PLAN/in\"\n\
         [ -s \"$ORDO_ARTIFACT_PLAN/in\" ] && echo \"there-$((1 + 1))\"\nexit {rc}"
    );
    let f = fixture(tag, &step("make", &script, PLAN));
    let (ended, text) = run(&f);
    assert_eq!(ended, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    let dir = artifact(&f, "plan.bin");
    assert!(exists(&dir.join("in")), "never -r");
    let r = record(&f);
    assert_eq!(r["steps"][0]["reason"], reason, "{r}");
    let why = "plan.bin is not a regular file";
    let mut kept = unhashed();
    kept[0]["deleted"] = json!(false);
    kept[0]["detail"] = json!(why);
    assert_eq!(artifacts(&r, 0), kept, "{r}");
    let warnings = r["steps"][0]["warnings"].as_array().cloned();
    let warning = json!({ "code": "artifact-not-deleted", "detail": format!("plan: {why}") });
    assert!(warnings.unwrap_or_default().contains(&warning), "{r}");

    let (list, text) = leftovers(&f);
    println!("status and doctor: {list}\n{text}");
    let id = run_id(&f);
    assert_eq!(
        list,
        json!([{ "run": id, "n": 1, "name": "plan", "detail": why }])
    );
    let line = format!("sensitive artifact not deleted: run {id} step 1 plan ({why})");
    assert!(text.contains(&line), "{text}");

    // By hand; then the next start looks again.
    std::fs::remove_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["approve"]);
    pty.expect("the queue is empty");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    assert_eq!(
        deletions(&f),
        [json!([1, "plan", true, "already-absent"])],
        "the end of the run itself is in the record"
    );
    nothing_left(&f);
}

#[test]
fn a_directory_of_a_step_with_the_right_rc_is_a_leftover_until_it_is_gone() {
    a_directory("dir0", 0, "artifact-missing");
}

#[test]
fn a_directory_of_a_step_with_the_wrong_rc_is_a_leftover_until_it_is_gone() {
    a_directory("dir1", 1, "rc");
}

#[test]
fn of_two_files_the_one_that_was_written_is_deleted_and_both_are_recorded() {
    let more = r#"produces = [{ name = "key", path = "key.bin", sensitive = true }, { name = "plan", path = "plan.bin", sensitive = true }]"#;
    let f = fixture("two", &step("make", WRITE, more));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(r["steps"][0]["reason"], "artifact-missing", "{r}");
    let list = artifacts(&r, 0);
    let list = list.as_array().cloned().unwrap_or_default();
    let of = |name: &str| list.iter().find(|a| a["name"] == name).cloned();
    let (key, plan) = (
        of("key").unwrap_or_default(),
        of("plan").unwrap_or_default(),
    );
    assert_eq!(list.len(), 2, "{r}");
    assert_eq!(
        (&key["deleted"], &key["detail"]),
        (&json!(true), &json!("already-absent"))
    );
    assert!(key.get("sha256").is_none(), "{key}");
    assert_eq!(plan["sha256"].as_str().map(str::len), Some(64), "{plan}");
    assert_eq!(plan["deleted"], true);
    assert!(plan.get("detail").is_none(), "{plan}");
    nothing_left(&f);
}

#[test]
fn a_finally_step_sees_the_file_and_one_that_consumes_it_does_not_run() {
    let look = "[ -s \"$ORDO_ARTIFACTS/plan.bin\" ] && echo \"still-$((1 + 1))\"";
    let steps = step("make", &format!("{WRITE}exit 1"), PLAN)
        + &finally("use", "echo \"used-$((1 + 1))\"", "consumes = [\"plan\"]")
        + &finally("look", look, "");
    let f = fixture("finally", &steps);
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE) && text.contains("still-2"), "{text}");
    assert!(!text.contains("used-2"), "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    let r = record(&f);
    assert_eq!(artifacts(&r, 0), unhashed(), "{r}");
    let used = &r["finally"][0];
    assert_eq!(used["reason"], "artifact-missing", "{r}");
    assert!(used["started"].is_null(), "nothing was spawned: {used}");
    let why = used["warnings"].to_string();
    assert!(why.contains("its producer recorded no sha256"), "{why}");
    assert_eq!(r["finally"][1]["outcome"], "passed", "{r}");
    nothing_left(&f);
}

/// The step makes a directory where ordo wants to write the stderr of its parser script. The step
/// has ended by then, and its file is there.
#[test]
fn an_error_of_ordo_after_the_step_ran_deletes_the_file_and_journals_it() {
    let steps = parsed(
        &format!("{TOOLS}{WRITE}mkdir \"STATE/runs/$ORDO_RUN_ID/steps/1/parser-1.err.raw\""),
        "echo '{}'",
    );
    let f = fixture("internal", "");
    let state = f.project_state().to_string_lossy().replace('\\', "/");
    f.edit(
        ".ordo/pipelines/sens.toml",
        "id = \"only\"\n",
        &format!("id = \"only\"\n{}", steps.replace("STATE", &state)),
    );
    let (rc, text) = run(&f);
    assert!(text.contains(THERE), "{text}");
    assert!(text.contains("parser streams"), "another error: {text}");
    assert_ne!(rc, 0, "{text}");
    assert!(gone(&artifact(&f, "plan.bin")));
    assert_eq!(deletions(&f), [json!([1, "plan", true, null])]);
    nothing_left(&f);
}

#[test]
fn a_file_that_is_not_sensitive_stays_without_a_record() {
    let more = PLAN.replace(", sensitive = true", "");
    let f = fixture("kept", &step("make", &format!("{WRITE}exit 1"), &more));
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    assert!(exists(&artifact(&f, "plan.bin")));
    assert_eq!(artifacts(&record(&f), 0), json!([]));
    nothing_left(&f);
}

/// Neither the step that is not spawned, for what it consumes changed, nor the one after it.
#[test]
fn a_step_that_never_started_has_no_artifact_record() {
    let plain = PLAN.replace(", sensitive = true", "");
    let key = r#"produces = [{ name = "key", path = "key.bin", sensitive = true }]"#;
    let late = r#"produces = [{ name = "late", path = "late.bin", sensitive = true }]"#;
    let steps = step("make", WRITE, &plain)
        + &step("touch", "printf x > \"$ORDO_ARTIFACTS/plan.bin\"", "")
        + &step("use", "true", &format!("consumes = [\"plan\"]\n{key}"))
        + &step("after", "true", late);
    let f = fixture("never", &steps);
    let (rc, text) = run(&f);
    assert_eq!(rc, 1, "{text}");
    assert!(text.contains(THERE), "{text}");
    let r = record(&f);
    assert_eq!(r["steps"][2]["reason"], "artifact-missing", "{r}");
    assert!(r["steps"][2]["started"].is_null(), "{r}");
    let steps = r["steps"].as_array().cloned().unwrap_or_default();
    for s in &steps[2..] {
        assert_eq!(s["artifacts"], json!([]), "{s}");
    }
    assert!(deletions(&f).is_empty());
    nothing_left(&f);
}
