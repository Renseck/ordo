//! `ordo approve` end to end in a pseudo-terminal: the approval view, the short hash, the run,
//! waivers, declining, and the refusal in an agent context.

mod common;

use common::{Fixture, TTY, box_on_bash, code, document_hash, err, record, submit};

/// A tty block (the markers `st1>` .. `st3>` appear only when it runs, not in the approval
/// view): Ctrl-C at the first read, a key after the cancel prompt at the second, then a
/// long read that Ctrl-] and `y` cancel. Runs on bash in POSIX mode: there a trapped SIGINT
/// ends a waiting `read` (outside POSIX mode bash restarts it).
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
    // D85: the approved document is stored for every run kind, byte for byte.
    let run = r["run"].as_str().unwrap_or_default();
    let stored = std::fs::read(
        f.project_state()
            .join("runs")
            .join(run)
            .join("approval.json"),
    )
    .unwrap_or_default();
    assert_eq!(ordo_exec::process::sha256_hex(&stored), hash);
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
fn the_digits_to_type_are_marked_and_the_text_stays_the_same_d198() {
    let shown = |tag: &str, env: &[(&str, &str)]| {
        let f = Fixture::new(tag);
        let id = submit(&f, PASSING);
        let mut pty = f.pty_of(&["approve", &id], 140, 40, env);
        let text = pty.expect("approve: type the first 8 hex digits");
        let hash = document_hash(&text);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{text}");
        pty.type_line("n");
        assert_eq!(pty.wait(), 5, "{}", pty.text());
        let bytes = String::from_utf8_lossy(&pty.bytes()).into_owned();
        (bytes, hash)
    };
    // The escape sequence between the digits and the rest is what marks them.
    let (bytes, hash) = shown("marked", &[("TERM", "xterm-256color")]);
    let (digits, rest) = hash.split_at(8);
    assert!(bytes.contains(digits) && bytes.contains(rest), "{bytes}");
    assert!(!bytes.contains(&hash), "{bytes}");
    let (bytes, hash) = shown("marked-dumb", &[("TERM", "dumb")]);
    assert!(bytes.contains(&hash), "{bytes}");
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

/// A block whose ansible-recap parser gate fails (F1): the recap reports a failed host.
const RECAP_FAILED: &str = r#"{"schema":1,"kind":"block","title":"recap","executor":"sh",
  "script":"echo 'PLAY RECAP ***'\necho 'web : ok=2 changed=1 unreachable=0 failed=1 skipped=0 rescued=0 ignored=0'",
  "parsers":[{"parser":"ansible-recap","gates":[{"name":"ansible.web.failed","int":{"eq":0}},
    {"name":"ansible.hosts","set":{"eq":["web"]}}]}]}"#;

/// The same block without a recap: the parser fails and so do its gates.
const RECAP_MISSING: &str = r#"{"schema":1,"kind":"block","title":"recap","executor":"sh",
  "script":"echo no recap here",
  "parsers":[{"parser":"ansible-recap","gates":[{"name":"ansible.web.failed","int":{"eq":0}}]}]}"#;

#[test]
fn a_failing_parser_gate_fails_a_block() {
    let f = Fixture::new("recapfail");
    let id = submit(&f, RECAP_FAILED);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains("parser 1 ansible-recap"), "{text}");
    assert!(
        text.contains("parser gate: {\"name\":\"ansible.web.failed\""),
        "{text}"
    );
    pty.type_line(&document_hash(&text)[..8]);
    assert_ne!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed", "{r}");
    let step = &r["steps"][0];
    assert_eq!(step["gates"][0]["source"], "parser:ansible-recap");
    assert_eq!(step["gates"][0]["result"], "fail");
    assert_eq!(step["gates"][0]["actual"], "1");
    assert_eq!(step["gates"][1]["result"], "pass");
    assert_eq!(step["gates"][1]["actual"], serde_json::json!(["web"]));
    assert_eq!(step["parsed"]["ansible.hosts"], serde_json::json!(["web"]));
    assert_eq!(step["parsers"][0]["outcome"], "parsed");
}

#[test]
fn a_parser_error_fails_its_gates() {
    let f = Fixture::new("recapmissing");
    let id = submit(&f, RECAP_MISSING);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    assert_ne!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "failed", "{r}");
    let step = &r["steps"][0];
    assert_eq!(step["gates"][0]["reason"], "parser-error");
    assert_eq!(step["parsers"][0]["outcome"], "parser-error");
    assert_eq!(step["parsers"][0]["error"], "no PLAY RECAP block");
}

#[test]
fn ctrl_c_goes_to_the_program_and_ctrl_bracket_asks_to_cancel() {
    let f = Fixture::new("keys");
    box_on_bash(&f);
    let id = submit(&f, TTY);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("st1>");
    pty.type_bytes(b"\x03");
    let text = pty.expect("st2>");
    assert!(
        text.contains("a=3") || text.contains("got-int"),
        "Ctrl-C did not reach the program:\n{text}"
    );
    assert!(!text.contains("cancel the run?"), "{text}");
    pty.type_bytes(b"\x1d");
    pty.expect("cancel the run? [y/N]");
    pty.type_bytes(b"n");
    pty.expect("ordo: resumed");
    pty.type_bytes(b"x");
    let text = pty.expect("st3>");
    assert!(
        text.contains("b=120"),
        "Ctrl-] reached the program:\n{text}"
    );
    pty.type_bytes(b"\x1d");
    std::thread::sleep(std::time::Duration::from_millis(300));
    pty.type_bytes(b"y");
    pty.expect("ordo: cancelling the run");
    assert_eq!(pty.wait(), 3, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "cancelled");
    assert_eq!(r["steps"][0]["outcome"], "cancelled");
}

/// Rewrites the fixture's project config between submit and take.
fn reconfigure(f: &Fixture, from: &str, to: &str) {
    let path = f.repo().join(".ordo").join("project.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(text.contains(from), "{from}");
    std::fs::write(&path, text.replace(from, to)).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_block_forbidden_when_taken_is_rejected_by_policy_and_exits_11() {
    let f = Fixture::new("forbidtake");
    let id = submit(&f, PASSING);
    reconfigure(&f, r"pattern = 'sops\s+-d'", "pattern = 'echo hello'");
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 11, "{}", pty.text());
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["reason"]),
        (&"rejected".into(), &"policy-forbid".into())
    );
    let waited = f.run(&["wait", &id], "");
    assert_eq!(code(&waited), 11, "{}", err(&waited));
}

#[test]
fn a_block_invalid_when_taken_is_rejected_as_invalid_and_exits_10() {
    let f = Fixture::new("invalidtake");
    let id = submit(&f, PASSING);
    reconfigure(&f, "[executors.sh]", "[executors.other]");
    let mut pty = f.pty(&["approve", &id]);
    assert_eq!(pty.wait(), 10, "{}", pty.text());
    let r = record(&f);
    assert_eq!(
        (&r["state"], &r["reason"]),
        (&"rejected".into(), &"invalid".into())
    );
    assert_eq!(code(&f.run(&["wait", &id], "")), 10);
}

const TWO_WAIVABLE: &str = r#"{"schema":1,"kind":"block","title":"two soft","executor":"sh",
  "script":"ordo_gate a 1\nordo_gate b 2","gates":[{"name":"a","eq":"7","waivable":true},{"name":"b","eq":"7","waivable":true}]}"#;

#[test]
fn two_failed_waivable_gates_are_asked_one_after_the_other() {
    let f = Fixture::new("waive2");
    let id = submit(&f, TWO_WAIVABLE);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    pty.type_line(&document_hash(&text)[..8]);
    pty.expect("gate a failed and is waivable");
    pty.type_line("a is fine");
    pty.expect("gate b failed and is waivable");
    pty.type_line("b is fine");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let r = record(&f);
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["steps"][0]["outcome"], "waived");
    assert_eq!(r["approvals"].as_array().map(Vec::len), Some(3));
}
