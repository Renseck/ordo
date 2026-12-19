//! `ordo approve` end to end in a pseudo-terminal: the approval view, the short hash, the run,
//! waivers, declining, and the refusal in an agent context.

mod common;

use common::{Fixture, code, document_hash, record, submit};

const PASSING: &str = r#"{"schema":1,"kind":"block","title":"pass","executor":"sh",
  "script":"echo hello\nordo_gate n 7","gates":[{"name":"n","eq":"7"}]}"#;

const WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"soft","executor":"sh",
  "script":"ordo_gate n 8","gates":[{"name":"n","eq":"7","waivable":true}]}"#;

#[test]
fn approve_refuses_in_an_agent_context() {
    let f = Fixture::new("agentctx");
    let o = f.run(&["approve"], "");
    assert_eq!(code(&o), 14);
    let mut claude = f.ordo(&["approve"]);
    claude.env("CLAUDECODE", "1");
    let out = claude.output().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.status.code(), Some(14));
}

#[test]
fn the_human_approves_by_hash_and_the_block_runs() {
    let f = Fixture::new("approve");
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("# --- step script ---"), "{text}");
    let hash = document_hash(&text);
    pty.type_line("deadbeef");
    pty.expect("that is not the document's hash");
    pty.type_line(&hash[..8]);
    pty.expect("succeeded");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["approvals"][0]["sha256"], hash.as_str());
    assert_eq!(r["steps"][0]["gates"][0]["result"], "pass");
    assert_eq!(r["steps"][0]["gates"][0]["actual"], "7");
    assert!(
        f.project_state()
            .join("queue")
            .read_dir()
            .map(|d| d.count())
            .unwrap_or(0)
            == 0
    );
}

#[test]
fn declining_rejects_the_run() {
    let f = Fixture::new("decline");
    let id = submit(&f, PASSING);
    let mut pty = f.pty(&["approve", &id]);
    pty.expect("approve: type the first 8 hex digits");
    pty.type_line("n");
    assert_eq!(pty.wait(), 5, "{}", pty.text());
    assert_eq!(record(&f)["state"], "rejected");
}

#[test]
fn a_failed_waivable_gate_is_waived_with_a_note() {
    let f = Fixture::new("waive");
    let id = submit(&f, WAIVABLE);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("note to waive it");
    pty.type_line("eight is fine here");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["steps"][0]["gates"][0]["result"], "waived");
    assert_eq!(
        r["steps"][0]["gates"][0]["waiver"]["note"],
        "eight is fine here"
    );
}
