//! docs/cli.md stays in step with the binary: the exit code table and every command.

mod common;

use common::{Fixture, code, out};

fn cli_md() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/cli.md");
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn the_documented_exit_codes_are_the_binarys() {
    let f = Fixture::new("docs");
    let o = f.run(&["help", "exit-codes"], "");
    assert_eq!(code(&o), 0);
    let doc = cli_md();
    let mut rows = 0;
    for line in out(&o)
        .lines()
        .filter(|l| l.starts_with(' ') || l.chars().next().is_some_and(|c| c.is_ascii_digit()))
    {
        let (num, meaning) = line
            .trim()
            .split_once("  ")
            .unwrap_or_else(|| panic!("{line:?}"));
        let row = format!("| {num} | {} |", meaning.trim());
        assert!(doc.contains(&row), "docs/cli.md lacks {row:?}");
        rows += 1;
    }
    assert_eq!(rows, 14);
    assert_eq!(
        doc.matches("\n| ").count() - doc.matches("\n| `ordo").count() - 2,
        rows
    );
}

#[test]
fn every_command_is_documented_with_its_agent_mode() {
    let f = Fixture::new("docscmds");
    let doc = cli_md();
    for (command, mode) in [
        ("executors", "safe"),
        ("pipelines", "safe"),
        ("validate", "safe"),
        ("submit", "safe"),
        ("withdraw", "safe"),
        ("wait", "safe"),
        ("status", "safe"),
        ("runs", "safe"),
        ("show", "safe"),
        ("log", "safe"),
        ("schema", "safe"),
        ("doctor", "safe"),
        ("help", "safe"),
        ("claude", "safe"),
        ("approve", "interactive"),
        ("start", "interactive"),
        ("release", "interactive"),
        ("prune", "interactive"),
        ("dismiss", "interactive"),
        ("cancel", "interactive"),
        ("console", "interactive"),
    ] {
        let o = f.run(&[command, "--help"], "");
        assert!(
            out(&o).contains(&format!("Agent: {mode}")),
            "{command}: {}",
            out(&o)
        );
        assert!(
            doc.contains(&format!("| `ordo {command}")),
            "docs/cli.md lacks {command}"
        );
    }
}
