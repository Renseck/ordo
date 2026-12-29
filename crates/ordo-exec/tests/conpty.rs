//! The captures of ConPTY (`tests/fixtures/conpty-26300`) give the lines of the same text on a pipe.

use ordo_exec::normalise::{Reading, read};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/conpty-26300/"
);

fn lines(name: &str, reading: Reading) -> Vec<String> {
    let bytes = std::fs::read(format!("{DIR}{name}")).unwrap_or_else(|e| panic!("{name}: {e}"));
    let read = read(&bytes, reading);
    assert_eq!(read.unresolved, None, "{name}");
    // ConPTY clears the spaces at the end of a line instead of drawing them.
    let lines = read
        .lines
        .iter()
        .map(|l| l.trim_end_matches(' ').to_owned());
    lines.collect()
}

#[test]
fn every_capture_gives_the_lines_of_its_pipe() {
    let mut seen = 0;
    for entry in std::fs::read_dir(DIR).unwrap_or_else(|e| panic!("{e}")) {
        let name = entry.unwrap_or_else(|e| panic!("{e}")).file_name();
        let name = name.to_string_lossy().into_owned();
        let Some((case, _)) = name.strip_suffix(".pty").and_then(|n| n.split_once('.')) else {
            continue;
        };
        let pipe = lines(&format!("{case}.pipe"), Reading::Text);
        assert_eq!(lines(&name, Reading::Terminal), pipe, "{name}");
        seen += 1;
    }
    assert_eq!(seen, 24);
}
