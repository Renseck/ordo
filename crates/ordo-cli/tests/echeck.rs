//! The executor check end to end (spec 6.3; D33, D34, D87, D93): run at operator-client start
//! from definitions that passed the policy, its output redacted into the record and withheld
//! from the agent, a failed check refusing the run when it is taken, no check from the working
//! tree.

mod common;

use common::{Fixture, code, document_hash, err, out, record, submit};

const PASSING: &str = r#"{"schema":1,"kind":"block","title":"pass","executor":"sh",
  "script":"echo hello","no_gates":"demo"}"#;

/// Gives the `sh` executor a check printing a secret and exiting `rc`; with `pinned`, the
/// definitions come from the committed ref.
fn with_check(f: &Fixture, rc: u8, pinned: bool) {
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| "sh".to_owned());
    f.edit_project(
        "args = [\"-s\"]\n",
        &format!(
            "args = [\"-s\"]\ncheck = ['{sh}', '-c', 'echo checked TOKEN-9; exit {rc}']\ncheck_timeout = \"30s\"\n"
        ),
    );
    f.edit_project(
        "[policy.release]",
        "[[policy.redact]]\nname = \"tok\"\npattern = 'TOKEN-[0-9]+'\n[policy.release]",
    );
    if pinned {
        f.edit_project(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.commit_all();
    }
}

#[test]
fn a_passing_check_verifies_the_executor_and_its_output_is_redacted_and_withheld_d34_d93() {
    let f = Fixture::new("echeck-pass");
    with_check(&f, 0, true);
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains("executor sh: check passed (verified)"),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    let sh = &r["executors"]["sh"];
    assert_eq!(sh["check"], "passed", "{r}");
    assert_eq!(sh["verified"], true, "{r}");
    assert_eq!(sh["check_rc"], 0, "{r}");
    let output = sh["check_output"].as_str().unwrap_or_default();
    assert!(output.contains("checked"), "{r}");
    assert!(!output.contains("TOKEN-9"), "redacted before disk: {r}");
    let shown = f.run(&["show", &id, "--json"], "");
    assert_eq!(code(&shown), 0, "{}", err(&shown));
    assert!(!out(&shown).contains("check_output"), "{}", out(&shown));
    assert!(
        out(&shown).contains("\"check\":\"passed\""),
        "{}",
        out(&shown)
    );
}

#[test]
fn a_failed_check_refuses_the_run_when_taken_d34() {
    let f = Fixture::new("echeck-fail");
    with_check(&f, 3, true);
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let text = pty.text();
    assert!(text.contains("executor sh: CHECK FAILED"), "{text}");
    let r = record(&f);
    assert_eq!(r["state"], "rejected", "{r}");
    assert_eq!(r["reason"], "policy-executor-check", "{r}");
}

#[test]
fn definitions_from_the_working_tree_run_no_check_d33() {
    let f = Fixture::new("echeck-tree");
    with_check(&f, 3, false);
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(
        text.contains("executor sh: unverified (no check ran): definitions from the working tree"),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["executors"]["sh"]["check"], "none", "{r}");
    assert_eq!(r["executors"]["sh"]["verified"], false, "{r}");
}

#[test]
fn a_check_whose_executor_lock_is_busy_fails_without_waiting_d87() {
    let f = Fixture::new("echeck-lock");
    f.edit_project(
        "args = [\"-s\"]\n",
        "args = [\"-s\"]\nlocks = [\"host:a\"]\n",
    );
    with_check(&f, 0, true);
    let id = submit(&f, PASSING);
    let dir = f.project_state().join("locks");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("host%3Aa.lock"))
        .unwrap_or_else(|e| panic!("{e}"));
    held.lock().unwrap_or_else(|e| panic!("{e}"));
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    assert!(
        pty.text().contains("CHECK FAILED: lock host:a is busy"),
        "{}",
        pty.text()
    );
    drop(held);
}
