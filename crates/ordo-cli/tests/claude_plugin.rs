//! `ordo claude context` and `ordo claude plugin` as commands (spec 15.2).

mod common;

use std::path::Path;

use common::{Fixture, code, err, out};

/// A folder with the declaration and the committed plugin files, as in a clone of ordo.
fn clone(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for name in [
        "claude-integration.json",
        "claude-plugin/.claude-plugin/plugin.json",
        "claude-plugin/hooks/hooks.json",
        "claude-plugin/skills/ordo/SKILL.md",
    ] {
        let to = f.repo().join(name);
        let dir = to.parent().unwrap_or_else(|| panic!("{name}"));
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
        std::fs::copy(root.join(name), to).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    f
}

#[test]
fn context_prints_the_lines_of_a_session_start_in_any_folder() {
    let f = Fixture::new("claude-context");
    let mut c = f.ordo(&["claude", "context"]);
    let o = c
        .current_dir(&f.root)
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((code(&o), err(&o).as_str()), (0, ""));
    assert_eq!(out(&o).lines().count(), 7, "{}", out(&o));
}

#[test]
fn check_names_what_differs_and_plugin_writes_it() {
    let f = clone("claude-plugin-check");
    let run = |args: &[&str]| f.run(args, "");
    assert_eq!(code(&run(&["claude", "plugin", "--check"])), 0);

    let hooks = f.repo().join("claude-plugin/hooks/hooks.json");
    std::fs::write(&hooks, "{}").unwrap_or_else(|e| panic!("{e}"));
    let o = run(&["claude", "plugin", "--check"]);
    assert_eq!(code(&o), 1);
    assert!(
        out(&o).contains("differs: claude-plugin/hooks/hooks.json"),
        "{}",
        out(&o)
    );
    assert_eq!(out(&o).matches("differs: ").count(), 1);
    assert_eq!(std::fs::read_to_string(&hooks).ok().as_deref(), Some("{}"));

    assert_eq!(
        out(&run(&["claude", "plugin"])).trim(),
        "wrote claude-plugin/hooks/hooks.json"
    );
    assert_eq!(code(&run(&["claude", "plugin", "--check"])), 0);
}

#[test]
fn outside_a_clone_of_ordo_nothing_is_written() {
    let f = clone("claude-plugin-elsewhere");
    let declaration = f.repo().join("claude-integration.json");
    let hooks = f.repo().join("claude-plugin/hooks/hooks.json");
    std::fs::write(&hooks, "{}").unwrap_or_else(|e| panic!("{e}"));
    for other in [Some(r#"{"name":"another"}"#), Some("ordo"), None] {
        match other {
            Some(text) => std::fs::write(&declaration, text),
            None => std::fs::remove_file(&declaration),
        }
        .unwrap_or_else(|e| panic!("{e}"));
        for args in [&["claude", "plugin"][..], &["claude", "plugin", "--check"]] {
            let o = f.run(args, "");
            assert_eq!(code(&o), 13, "{other:?}: {}", out(&o));
            assert!(
                err(&o).contains("only at the top of a clone of ordo"),
                "{}",
                err(&o)
            );
        }
        assert_eq!(std::fs::read_to_string(&hooks).ok().as_deref(), Some("{}"));
    }
}
