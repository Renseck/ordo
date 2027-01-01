//! The lexers over whole scripts: those of `tests/syntax`, each with the marks that a human has
//! read, and the scripts of this repository. For bash, what the lexer calls a comment is compared
//! with what bash itself leaves out (D209, V58). Bash prints what is between backquotes as it was,
//! so the corpus has no comment there; `tests/sh.rs` has that case.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ordo_model::Dialect;

use super::super::{Kind, sh};
use super::marked;
use crate::shells::{self, Shell};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The scripts of `tests/syntax/<folder>`, by name, each with its text.
pub(super) fn scripts(folder: &str, extension: &str) -> Vec<(PathBuf, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/syntax")
        .join(folder);
    let entries = std::fs::read_dir(&folder).unwrap_or_else(|e| panic!("{folder:?}: {e}"));
    let mut paths: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
    paths.retain(|p| p.extension().is_some_and(|x| x == extension));
    paths.sort();
    assert!(!paths.is_empty(), "{folder:?} has no .{extension}");
    paths
        .into_iter()
        .map(|p| (read(&p), p))
        .map(|(t, p)| (p, t))
        .collect()
}

pub(super) fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path:?}: {e}"))
}

/// Every script reads as the file beside it says, which has the marks of [`marked`]. A human has
/// read those files: they are the check of the strings, for which bash has no answer.
pub(super) fn reads_as_marked(folder: &str, extension: &str, dialect: Dialect) {
    for (path, text) in scripts(folder, extension) {
        let expected = read(&path.with_extension("marked"));
        assert_eq!(marked(dialect, &text), expected, "{path:?}");
    }
}

#[test]
fn the_scripts_of_the_corpus_read_as_their_marked_files_say() {
    reads_as_marked("bash", "sh", Dialect::Bash);
    reads_as_marked("sh", "sh", Dialect::Sh);
}

/// `text` without what the lexer calls a comment, and how many comments that were.
fn without_comments(text: &str, bash: bool) -> (String, usize) {
    let mut out = Vec::new();
    let (mut from, mut comments) = (0, 0);
    for (end, kind) in sh::spans(text, bash) {
        if kind == Kind::Comment {
            comments += 1;
        } else {
            out.extend_from_slice(&text.as_bytes()[from..end]);
        }
        from = end;
    }
    (String::from_utf8(out).unwrap(), comments)
}

/// `script` as bash prints it when it is the body of a function: without its comments, and with
/// the bodies of its heredocs. Nothing of it runs. `posix`: as bash reads a script for `sh`.
fn printed(bash: &Path, script: &str, posix: bool) -> String {
    let dir = std::env::temp_dir().join(format!(
        "ordo-syntax-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f.sh");
    std::fs::write(&path, format!("f() {{\n{script}\n}}\ndeclare -f f\n")).unwrap();
    let out = Command::new(bash)
        .args(["--noprofile", "--norc"])
        .args(posix.then_some("--posix"))
        .arg(&path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}\n{script}");
    String::from_utf8(out.stdout).unwrap()
}

/// The step text of a block as ordo makes it, with a script behind the preamble.
fn step_text(dialect: Dialect) -> String {
    let values = crate::preamble::Values {
        run_id: "r-1".into(),
        step_id: "it's".into(),
        nonce: "abc".into(),
        inputs: vec![("NAME".into(), "a # b".into())],
        ..Default::default()
    };
    let init = "# the init of the executor\nexport LC_ALL=C # as the project says\n";
    let preamble = crate::preamble::render(dialect, &values, Some(init)).unwrap();
    crate::preamble::step_text(&preamble, "echo \"$ORDO_INPUT_NAME\" # the script\n")
}

#[test]
fn what_the_lexer_calls_a_comment_is_one_for_bash_v58() {
    let Some(bash) = shells::for_test(Shell::Bash) else {
        return;
    };
    // The check sees a wrong comment: without `#b` the function is another one.
    let print = |text: &str| printed(&bash, text, false);
    assert_eq!(print("echo a # b"), print("echo a "));
    assert_ne!(print("echo a#b"), print("echo a"));
    let mut texts = vec![
        (read(&repository().join("scripts/install.sh")), false),
        (step_text(Dialect::Bash), true),
        (step_text(Dialect::Sh), false),
    ];
    texts.extend(scripts("bash", "sh").into_iter().map(|(_, t)| (t, true)));
    texts.extend(scripts("sh", "sh").into_iter().map(|(_, t)| (t, false)));
    for (text, is_bash) in texts {
        let (without, comments) = without_comments(&text, is_bash);
        assert!(comments > 0, "no comment in:\n{text}");
        let print = |text: &str| printed(&bash, text, !is_bash);
        assert_eq!(print(&text), print(&without), "{text}");
    }
}
