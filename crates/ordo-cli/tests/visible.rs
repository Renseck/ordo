//! Untrusted text on a terminal (D110): what an agent wrote and what a step printed reach the
//! human's terminal and the agent commands' text with every control and invisible character as
//! a visible escape; JSON output and `log --raw` keep the bytes.

mod common;

use common::{Fixture, Pty, approve, code, document_hash, err, out, submit};

/// A title that clears the screen and draws a line of its own, a context with a bidirectional
/// override, a script with an OSC 52 clipboard write in its text and in its output.
const HOSTILE: &str = r##"{"schema":1,"kind":"block","title":"ti\u001b[2Jtle\nrelease: none","context":"ab\u202ecd","executor":"sh",
  "script":"# \u001b]52;c;eA==\u0007\nprintf '\\033[31mred\\033[0m \\033[2Kgone \\342\\200\\256x\\n'\nprintf '\\033[32mleft green\\n'\nordo_gate n 8","gates":[{"name":"n","eq":"7","waivable":true}]}"##;

/// The raw bytes the terminal got, as text.
fn raw(pty: &Pty) -> String {
    String::from_utf8_lossy(&pty.bytes()).into_owned()
}

#[test]
fn the_operator_sees_escapes_and_no_hostile_byte_reaches_the_terminal_d110() {
    let f = Fixture::new("vis-op");
    let id = submit(&f, HOSTILE);
    let mut pty = f.pty(&["approve", &id]);
    let text = pty.expect("approve: type the first 8 hex digits");
    assert!(text.contains(r"ti\x1b[2Jtle\nrelease: none"), "{text}");
    assert!(text.contains(r"context: ab\u{202e}cd"), "{text}");
    assert!(text.contains(r"# \x1b]52;c;eA==\x07"), "{text}");
    pty.type_line(&document_hash(&text)[..8]);
    let text = pty.expect("note to waive it");
    assert!(text.contains(r"red \x1b[2Kgone \u{202e}x"), "{text}");
    pty.type_line("fine");
    assert_eq!(pty.wait(), 0, "{}", pty.text());
    let raw = raw(&pty);
    assert!(!raw.contains("]52;c;eA==\x07"), "{raw:?}");
    assert!(!raw.contains('\u{202e}'), "{raw:?}");
    // The style the step left set is gone before ordo's own next line.
    let green = raw.rfind("left green").unwrap_or_default();
    let gate = raw[green..].find("gate   ").unwrap_or_default();
    assert!(
        raw[green..green + gate].contains("\x1b[0m") || raw[green..green + gate].contains("\x1b[m"),
        "{raw:?}"
    );
}

#[test]
fn agent_commands_show_escapes_as_text_and_keep_json_and_raw_bytes_d110() {
    let f = Fixture::new("vis-agent");
    let id = submit(&f, &HOSTILE.replace("n 8", "n 7"));
    assert_eq!(approve(&f, &id), 0);
    let mut pty = f.pty(&["release", &run_of(&f, &id)]);
    pty.expect("release the full record");
    pty.type_line("y");
    assert_eq!(pty.wait(), 0, "{}", pty.text());

    for args in [
        vec!["show", &id, "--output"],
        vec!["runs"],
        vec!["log", &id],
    ] {
        let o = f.run(&args, "");
        assert_eq!(code(&o), 0, "{args:?}: {}", err(&o));
        let text = out(&o);
        assert!(
            !text.contains(|c: char| c == '\u{202e}' || (c.is_control() && c != '\n')),
            "{args:?}: {text:?}"
        );
    }
    let runs = out(&f.run(&["runs"], ""));
    assert_eq!(runs.lines().count(), 1, "a title draws no line: {runs}");
    assert!(runs.contains(r"ti\x1b[2Jtle\nrelease: none"), "{runs}");
    let log = out(&f.run(&["log", &id], ""));
    assert!(log.contains(r"\u{202e}x"), "{log}");

    let shown = out(&f.run(&["show", &id, "--json"], ""));
    let v: serde_json::Value = serde_json::from_str(&shown).unwrap_or_default();
    assert_eq!(v["title"], "ti\u{1b}[2Jtle\nrelease: none", "{shown}");
    let stored = f
        .project_state()
        .join("runs")
        .join(run_of(&f, &id))
        .join("steps")
        .join("1")
        .join("out.raw");
    let bytes = std::fs::read(stored).unwrap_or_default();
    assert!(bytes.windows(4).any(|w| w == b"\x1b[2K"));
    assert_eq!(f.run(&["log", &id, "--raw"], "").stdout, bytes);
}

/// The run of submission `id`.
fn run_of(f: &Fixture, id: &str) -> String {
    let o = f.run(&["wait", id, "--json"], "");
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap_or_default();
    v["run"].as_str().unwrap_or_default().to_owned()
}
