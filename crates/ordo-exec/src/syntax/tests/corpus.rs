//! The lexers over whole scripts: those of `tests/syntax`, each with the marks that a human has
//! read, and the scripts of this repository. For bash, what the lexer calls a comment is compared
//! with what bash itself leaves out (D209, V58). Bash prints what is between backquotes as it was,
//! so the corpus has no comment there; `tests/sh.rs` has that case.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ordo_model::Dialect;

use super::super::{Kind, pwsh, sh};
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
    reads_as_marked("pwsh", "ps1", Dialect::Pwsh);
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

/// Prints, per file, the comments and the strings that PowerShell's own tokenizer finds, as
/// `C <from> <to>` and `S <from> <to>` in bytes of UTF-8. The tokens inside a double-quoted
/// string are looked at too.
const TOKENS: &str = r#"
param([Parameter(ValueFromRemainingArguments)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
function Walk($tokens) {
    foreach ($t in $tokens) {
        $t
        if ($t -is [System.Management.Automation.Language.StringExpandableToken] -and $t.NestedTokens) { Walk $t.NestedTokens }
    }
}
foreach ($p in $Paths) {
    $text = [IO.File]::ReadAllText($p)
    $tokens = $null; $errors = $null
    $null = [System.Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)
    "F $($errors.Count)"
    foreach ($t in Walk $tokens) {
        $kind = switch -Regex ("$($t.Kind)") { '^Comment$' { 'C' } '^(HereString|String)(Literal|Expandable)$' { 'S' } }
        if (-not $kind) { continue }
        $from = [Text.Encoding]::UTF8.GetByteCount($text.Substring(0, $t.Extent.StartOffset))
        $to = [Text.Encoding]::UTF8.GetByteCount($text.Substring(0, $t.Extent.EndOffset))
        "$kind $from $to"
    }
}
"#;

/// What PowerShell says of one file: its comments and its strings, as ranges of bytes.
#[derive(Default)]
struct Tokens {
    comments: Vec<(usize, usize)>,
    strings: Vec<(usize, usize)>,
}

/// PowerShell's tokens of every file of `paths`, in their order. One start of `pwsh` for all.
fn tokens(pwsh: &Path, paths: &[PathBuf]) -> Vec<Tokens> {
    let dir = std::env::temp_dir().join(format!("ordo-syntax-pwsh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("tokens.ps1");
    std::fs::write(&script, TOKENS).unwrap();
    let out = Command::new(pwsh)
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(&script)
        .args(paths)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let mut all: Vec<Tokens> = Vec::new();
    for line in String::from_utf8(out.stdout).unwrap().lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let number = |n: usize| words[n].parse::<usize>().unwrap();
        match words[0] {
            // PowerShell must read the file without an error, or its tokens say little.
            "F" => {
                assert_eq!(words[1], "0", "{:?} has errors", paths[all.len()]);
                all.push(Tokens::default());
            }
            "C" => all
                .last_mut()
                .unwrap()
                .comments
                .push((number(1), number(2))),
            "S" => all.last_mut().unwrap().strings.push((number(1), number(2))),
            other => panic!("{other}: {line}"),
        }
    }
    assert_eq!(all.len(), paths.len(), "{stderr}");
    all
}

/// The ranges of `kind` that the lexer finds in `text`.
fn ranges(text: &str, kind: Kind) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    for (end, k) in pwsh::spans(text) {
        if k == kind {
            out.push((from, end));
        }
        from = end;
    }
    out
}

/// The line of `text` that has the byte `at`, for a message.
fn line_at(text: &str, at: usize) -> String {
    let from = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = text[from..].lines().next().unwrap_or_default();
    format!(
        "byte {at}, line {}: {line}",
        text[..at].matches('\n').count() + 1
    )
}

/// The scripts of this repository, and those of the corpus.
fn powershell_files() -> Vec<PathBuf> {
    let own = [
        "tools/dev.ps1",
        "tools/release.ps1",
        "tools/ci-tests.ps1",
        "scripts/install.ps1",
        ".claude/hooks/guard.ps1",
        "crates/ordo-cli/tests/common/threads.ps1",
        "claude-kit/tools/kit.ps1",
        "claude-kit/tools/kit-eval.ps1",
        "claude-kit/tools/kit-build.ps1",
        "claude-kit/runtime-a/hooks/lib/common.ps1",
    ];
    let mut paths: Vec<PathBuf> = own.iter().map(|p| repository().join(p)).collect();
    paths.extend(scripts("pwsh", "ps1").into_iter().map(|(p, _)| p));
    paths
}

#[test]
fn the_comments_and_strings_of_the_lexer_are_those_of_powershell() {
    let Some(program) = shells::for_test(Shell::Pwsh) else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("ordo-syntax-step-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let step = dir.join("step.ps1");
    std::fs::write(&step, step_text(Dialect::Pwsh)).unwrap();
    let mut paths = powershell_files();
    paths.push(step);
    let all = tokens(&program, &paths);
    let mut comments = 0;
    for (path, theirs) in paths.iter().zip(all) {
        // PowerShell reads a file without its byte order mark.
        let text = read(path);
        let text = text.trim_start_matches('\u{feff}');
        let ours = ranges(text, Kind::Comment);
        for pair in ours.iter().zip(&theirs.comments) {
            assert_eq!(
                pair.0,
                pair.1,
                "{path:?}: {}",
                line_at(text, pair.0.0.min(pair.1.0))
            );
        }
        assert_eq!(ours.len(), theirs.comments.len(), "{path:?}");
        comments += ours.len();
        // Every string of PowerShell begins and ends as a string of the lexer, and the lexer has
        // no string outside one of PowerShell.
        let strings = ranges(text, Kind::String);
        let is_string = |at: usize| strings.iter().any(|(a, b)| (*a..*b).contains(&at));
        for (a, b) in &theirs.strings {
            assert!(
                is_string(*a) && is_string(b - 1),
                "{path:?}: {}",
                line_at(text, *a)
            );
        }
        for (a, b) in &strings {
            let inside = theirs.strings.iter().any(|(x, y)| x <= a && b <= y);
            assert!(inside, "{path:?}: {}", line_at(text, *a));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(comments > 100, "{comments}");
}
