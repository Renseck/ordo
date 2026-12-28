//! `.ordo/project.toml` of this repository, with which ordo is used to build ordo (D181): it is
//! valid, it names no user and no machine, and its executor takes a script of several lines and
//! ends at the first error.

mod common;

use std::path::Path;

use common::{Fixture, code, err};

fn text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.ordo/project.toml");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"))
}

#[test]
fn the_project_file_is_valid_and_names_no_machine() {
    let f = Fixture::new("own-valid");
    let text = text();
    let o = f.run(&["validate", "-", "--kind", "project"], &text);
    assert_eq!(code(&o), 0, "{}", err(&o));
    for place in ["Users\\", "Users/", "/home/", ":\\", ":/"] {
        assert!(!text.contains(place), "{place}");
    }
    for name in ["TOKEN", "SECRET", "PASSWORD", "_PAT"] {
        assert!(!text.contains(name), "{name}");
    }
}

#[cfg(windows)]
mod executor {
    use common::{document_hash, record, submit};
    use ordo_exec::shells::{Shell, for_test};

    use super::*;

    /// The fixture with this repository's project file on `main`; only the id is the fixture's.
    fn project(tag: &str) -> Option<Fixture> {
        for_test(Shell::Pwsh)?;
        let f = Fixture::new(tag);
        let own = text();
        assert!(own.contains("id = \"ordo\"\n"));
        let own = own.replace("id = \"ordo\"\n", "id = \"example\"\n");
        f.put(".ordo/project.toml", &own);
        f.commit_all();
        Some(f)
    }

    /// `approve`, with a token in the environment of the operator client.
    fn approve(f: &Fixture, id: &str) -> u32 {
        let token = [("GITHUB_TOKEN", "made-up")];
        let mut pty = f.pty_of(&["approve", id], 2000, 50, &token);
        let text = pty.expect("approve: type the first 8 hex digits");
        pty.type_line(&document_hash(&text)[..8]);
        pty.wait()
    }

    fn block(script: &str, gates: &str) -> String {
        let script = serde_json::Value::from(script);
        format!(
            r#"{{"schema":1,"kind":"block","title":"own","executor":"pwsh","script":{script},"gates":[{gates}]}}"#
        )
    }

    #[test]
    fn a_script_of_several_lines_runs_whole_and_sees_no_token() {
        let Some(f) = project("own-lines") else {
            return;
        };
        // With `-Command -` neither the function nor the block after it would run.
        let script = "function Get-Sum([int[]]$All) {\n    $sum = 0\n    foreach ($n in $All) {\n\
                      \x20       $sum += $n\n    }\n\n    $sum\n}\nif ($true) {\n\
                      \x20   ordo_gate sum (Get-Sum 1, 2, 4)\n}\nelse {\n    'never'\n}\n\
                      ordo_gate word 'één'\n\
                      ordo_gate token \"[$env:GITHUB_TOKEN]\"\n\
                      ordo_gate appdata ([bool]$env:APPDATA)";
        let gates = r#"{"name":"sum","eq":"7"},{"name":"word","eq":"één"},
            {"name":"token","eq":"[]"},{"name":"appdata","eq":"True"}"#;
        let id = submit(&f, &block(script, gates));
        let exit = approve(&f, &id);
        let r = record(&f);
        assert_eq!((exit, &r["state"]), (0, &"succeeded".into()), "{r}");
    }

    #[test]
    fn an_error_ends_the_step_and_fails_it() {
        let Some(f) = project("own-error") else {
            return;
        };
        for wrong in [
            "git no-such-command",
            "Get-Item ./none-such",
            "throw 'mine'",
            "if ($true) {",
        ] {
            let _ = std::fs::remove_dir_all(f.root.join("state"));
            let script = format!("ordo_gate before 1\n{wrong}\nordo_gate after 1");
            let gates = r#"{"name":"before","eq":"1"},{"name":"after","eq":"1"}"#;
            let id = submit(&f, &block(&script, gates));
            let exit = approve(&f, &id);
            let r = record(&f);
            assert_eq!((exit, &r["state"]), (1, &"failed".into()), "{wrong}: {r}");
            let step = &r["steps"][0];
            assert_eq!(step["rc"], 1, "{wrong}: {step}");
            assert_ne!(step["gates"][1]["result"], "pass", "{wrong}: {step}");
        }
    }
}
