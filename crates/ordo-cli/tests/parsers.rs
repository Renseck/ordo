//! Parsers over the fixture streams as ordo stores them: the tty captures are read as a terminal
//! first, as a tty step's merged stream is (spec 9.3, 10.7).

use ordo_exec::normalise::{Reading, read};
use ordo_gate::parsers::ansible;
use ordo_model::ParsedValue;

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/parsers/ansible-core-2.21.4/"
);

fn normalised(name: &str) -> Vec<String> {
    let bytes = std::fs::read(format!("{DIR}{name}")).unwrap_or_else(|e| panic!("{name}: {e}"));
    let reading = match name.contains("-tty") {
        true => Reading::Terminal,
        false => Reading::Text,
    };
    let read = read(&bytes, reading);
    assert_eq!(read.unresolved, None, "{name}");
    read.lines
}

fn text(v: &ordo_gate::parsers::Values, k: &str) -> String {
    match v.get(k) {
        Some(ParsedValue::Text(t)) => t.clone(),
        other => panic!("{k}: {other:?}"),
    }
}

#[test]
fn the_tty_captures_parse_like_their_pipe_pairs() {
    for (tty, pipe) in [
        ("12-ansible-run-tty.txt", "12-ansible-run.txt"),
        ("13-ansible-rerun-tty.txt", "13-ansible-rerun.txt"),
    ] {
        let t = ansible::parse(&normalised(tty), true).unwrap_or_else(|e| panic!("{tty}: {e}"));
        let p = ansible::parse(&normalised(pipe), true).unwrap_or_else(|e| panic!("{pipe}: {e}"));
        assert_eq!(t, p, "{tty} against {pipe}");
    }
    let run = ansible::parse(&normalised("12-ansible-run-tty.txt"), false)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(text(&run, "ansible.total.changed"), "14");
}

#[test]
fn the_apply_fixtures_parse_after_normalisation() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/parsers/terraform-1.16.4/"
    );
    for (name, added) in [("01-create-apply.txt", "5"), ("05-import-apply.txt", "0")] {
        let bytes = std::fs::read(format!("{dir}{name}")).unwrap_or_else(|e| panic!("{e}"));
        let lines = ordo_exec::normalise::normalise(&bytes).lines;
        let v = ordo_gate::parsers::tfapply::parse(&lines).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&v, "tf_apply.added"), added, "{name}");
    }
}
