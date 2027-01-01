//! The preamble: values quoted for the executor's dialect, the contract-line helpers, the
//! executor's `init`, and a separator (spec section 8, decision D7). No value is ever templated
//! into a script.

use ordo_model::Dialect;

/// The separator between the preamble and the step script.
pub const SEPARATOR: &str = "# --- step script ---";

/// Why a preamble could not be rendered (exit 10 at submit or load).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PreambleError {
    /// A value contains NUL.
    #[error("the value of {0} contains NUL")]
    Nul(String),
    /// A value contains CR (D21).
    #[error("value-has-cr: the value of {0} contains CR")]
    Cr(String),
    /// Two names mangle to the same variable.
    #[error("{0} and {1} both become {2}")]
    Collision(String, String, String),
}

pub use ordo_model::names::mangle;

/// Why a value cannot be quoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// It contains NUL.
    Nul,
    /// It contains CR, refused in every dialect (D21): Git for Windows' bash and sh drop it
    /// even inside single quotes (V27).
    Cr,
}

/// Whether `value` may be quoted: no NUL, no CR (spec 8.2, D21).
pub fn check_value(value: &str) -> Result<(), Refused> {
    if value.contains('\0') {
        return Err(Refused::Nul);
    }
    if value.contains('\r') {
        return Err(Refused::Cr);
    }
    Ok(())
}

/// `value` as a single-quoted literal of `dialect`. bash and sh: each `'` becomes `'\''`. pwsh:
/// each of `'` U+2018 U+2019 U+201A U+201B is doubled (V23). NUL and CR are refused (D21).
pub fn quote(dialect: Dialect, value: &str) -> Result<String, Refused> {
    check_value(value)?;
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for c in value.chars() {
        match (dialect, c) {
            (Dialect::Bash | Dialect::Sh, '\'') => out.push_str("'\\''"),
            (Dialect::Pwsh, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') => {
                out.push(c);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('\'');
    Ok(out)
}

/// One assignment: `export NAME='v'` or `$env:NAME = 'v'`.
pub(crate) fn assign(dialect: Dialect, var: &str, value: &str) -> Result<String, Refused> {
    let q = quote(dialect, value)?;
    Ok(match dialect {
        Dialect::Bash | Dialect::Sh => format!("export {var}={q}"),
        Dialect::Pwsh => format!("$env:{var} = {q}"),
    })
}

const BASH_HELPERS: &str = r#"ordo__emit() { case "$2" in (*[!a-z0-9_.]*|'') printf 'ordo: bad name %s\n' "$2" >&2; return 2;; esac
  case "$3" in (*$'\n'*) printf 'ordo: newline in value of %s\n' "$2" >&2; return 2;; esac
  case "$2" in ([a-z]*) ;; (*) printf 'ordo: bad name %s\n' "$2" >&2; return 2;; esac
  printf '::%s %s %s=%s\n' "$1" "$ORDO_NONCE" "$2" "$3"; }
ordo_gate() { ordo__emit gate "$1" "$2"; }
ordo_info() { ordo__emit info "$1" "$2"; }
ordo_set()  { ordo__emit set  "$1" "$2"; }"#;

const SH_HELPERS: &str = "ordo__emit() { case \"$2\" in (*[!a-z0-9_.]*|'') printf 'ordo: bad name %s\\n' \"$2\" >&2; return 2;; esac
  case \"$3\" in (*'
'*) printf 'ordo: newline in value of %s\\n' \"$2\" >&2; return 2;; esac
  case \"$2\" in ([a-z]*) ;; (*) printf 'ordo: bad name %s\\n' \"$2\" >&2; return 2;; esac
  printf '::%s %s %s=%s\\n' \"$1\" \"$ORDO_NONCE\" \"$2\" \"$3\"; }
ordo_gate() { ordo__emit gate \"$1\" \"$2\"; }
ordo_info() { ordo__emit info \"$1\" \"$2\"; }
ordo_set()  { ordo__emit set  \"$1\" \"$2\"; }";

/// pwsh: UTF-8 without a BOM on stdout first, so a non-ASCII contract value reaches ordo as
/// UTF-8 in PowerShell 7 and Windows PowerShell 5.1 alike (V30), then the helpers.
const PWSH_HELPERS: &str = r#"[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
function ordo__emit([string]$Kind, [string]$Name, [string]$Value) {
  if ($Name -cnotmatch '^[a-z][a-z0-9_.]*$') { throw "ordo: bad name $Name" }
  if ($Value.Contains("`n")) { throw "ordo: newline in value of $Name" }
  [Console]::Out.WriteLine("::$Kind $env:ORDO_NONCE $Name=$Value")
}
function ordo_gate([string]$Name, [string]$Value) { ordo__emit gate $Name $Value }
function ordo_info([string]$Name, [string]$Value) { ordo__emit info $Name $Value }
function ordo_set([string]$Name, [string]$Value) { ordo__emit set $Name $Value }"#;

/// The helper functions of `dialect` (spec section 8.3).
pub fn helpers(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Bash => BASH_HELPERS,
        Dialect::Sh => SH_HELPERS,
        Dialect::Pwsh => PWSH_HELPERS,
    }
}

/// The per-step values of a preamble.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values {
    /// `ORDO_RUN_ID`.
    pub run_id: String,
    /// `ORDO_STEP_ID`.
    pub step_id: String,
    /// `ORDO_NONCE`.
    pub nonce: String,
    /// `ORDO_ARTIFACTS`, when the executor has artifacts.
    pub artifacts: Option<String>,
    /// `ORDO_ARTIFACT_<NAME>`: name and path in the executor namespace.
    pub artifact_paths: Vec<(String, String)>,
    /// `ORDO_INPUT_<NAME>`.
    pub inputs: Vec<(String, String)>,
    /// `ORDO_VAR_<STEP>_<NAME>`: step, name, value.
    pub vars: Vec<(String, String, String)>,
}

/// Renders the preamble: assignments, helpers, `init`, separator; each line ends with `\n`.
pub fn render(
    dialect: Dialect,
    values: &Values,
    init: Option<&str>,
) -> Result<String, PreambleError> {
    let mut vars: Vec<(String, String, String)> = vec![
        ("run id".into(), "ORDO_RUN_ID".into(), values.run_id.clone()),
        (
            "step id".into(),
            "ORDO_STEP_ID".into(),
            values.step_id.clone(),
        ),
        ("nonce".into(), "ORDO_NONCE".into(), values.nonce.clone()),
    ];
    if let Some(a) = &values.artifacts {
        vars.push(("artifacts".into(), "ORDO_ARTIFACTS".into(), a.clone()));
    }
    for (name, path) in &values.artifact_paths {
        let var = format!("ORDO_ARTIFACT_{}", mangle(name));
        vars.push((format!("artifact {name}"), var, path.clone()));
    }
    for (name, value) in &values.inputs {
        let var = format!("ORDO_INPUT_{}", mangle(name));
        vars.push((format!("input {name}"), var, value.clone()));
    }
    for (step, name, value) in &values.vars {
        let var = format!("ORDO_VAR_{}_{}", mangle(step), mangle(name));
        vars.push((format!("variable {step}.{name}"), var, value.clone()));
    }
    for (i, (label, var, _)) in vars.iter().enumerate() {
        if let Some((other, _, _)) = vars[..i].iter().find(|(_, v, _)| v == var) {
            return Err(PreambleError::Collision(
                other.clone(),
                label.clone(),
                var.clone(),
            ));
        }
    }
    let mut text = String::new();
    for (label, var, value) in &vars {
        let line = assign(dialect, var, value).map_err(|r| match r {
            Refused::Nul => PreambleError::Nul(label.clone()),
            Refused::Cr => PreambleError::Cr(label.clone()),
        })?;
        text.push_str(&line);
        text.push('\n');
    }
    text.push_str(helpers(dialect));
    text.push('\n');
    if let Some(init) = init {
        text.push_str(init);
        if !init.ends_with('\n') {
            text.push('\n');
        }
    }
    text.push_str(SEPARATOR);
    text.push('\n');
    Ok(text)
}

/// How many lines of a step text come before its script: those up to the first separator, which
/// is where [`crate::template::Template::from_static`] looks for the script too. 0 for a text
/// without a separator.
pub fn lines_before_the_script(step_text: &str) -> usize {
    let separator = format!("{SEPARATOR}\n");
    let Some(at) = step_text.find(&separator) else {
        return 0;
    };
    step_text[..at + separator.len()].matches('\n').count()
}

/// The step text: preamble plus script, with a final newline.
pub fn step_text(preamble: &str, script: &str) -> String {
    let mut text = String::with_capacity(preamble.len() + script.len() + 1);
    text.push_str(preamble);
    text.push_str(script);
    if !script.ends_with('\n') {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use proptest::prelude::*;

    use super::*;
    use crate::shells::{self, Shell};

    #[test]
    fn names_mangle_and_collisions_are_refused() {
        assert_eq!(mangle("net-1.a_b"), "NET_1_A_B");
        let values = Values {
            inputs: vec![("a-b".into(), "1".into()), ("a.b".into(), "2".into())],
            ..Values::default()
        };
        let e = render(Dialect::Bash, &values, None);
        assert!(matches!(e, Err(PreambleError::Collision(..))));
    }

    #[test]
    fn nul_is_refused_and_quotes_are_escaped_per_dialect() {
        assert_eq!(quote(Dialect::Sh, "a\0b"), Err(Refused::Nul));
        assert_eq!(quote(Dialect::Bash, "it's").as_deref(), Ok("'it'\\''s'"));
        assert_eq!(
            quote(Dialect::Pwsh, "a'\u{2019}b").as_deref(),
            Ok("'a''\u{2019}\u{2019}b'")
        );
        let values = Values {
            nonce: "x\0".into(),
            ..Values::default()
        };
        assert_eq!(
            render(Dialect::Sh, &values, None),
            Err(PreambleError::Nul("nonce".into()))
        );
    }

    #[test]
    fn the_preamble_has_assignments_helpers_init_and_the_separator_in_order() {
        let values = Values {
            run_id: "r-1".into(),
            step_id: "s".into(),
            nonce: "n".into(),
            ..Values::default()
        };
        let text = render(Dialect::Bash, &values, Some("echo init")).unwrap_or_default();
        let at = |needle: &str| text.find(needle).unwrap_or(usize::MAX);
        assert!(at("export ORDO_RUN_ID='r-1'") < at("ordo__emit()"));
        assert!(at("ordo__emit()") < at("echo init\n"));
        assert!(at("echo init\n") < at(SEPARATOR));
        assert!(text.ends_with(&format!("{SEPARATOR}\n")));
    }

    /// Runs `script` in `shell` through a temp file and returns its stdout.
    fn run(shell: Shell, program: &std::path::Path, script: &str) -> Vec<u8> {
        let dir = std::env::temp_dir().join(format!(
            "ordo-quote-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let powershell = matches!(shell, Shell::Pwsh | Shell::WindowsPowerShell);
        let ext = if powershell { "ps1" } else { "sh" };
        let path = dir.join(format!("t.{ext}"));
        let mut bytes = script.as_bytes().to_vec();
        if powershell {
            bytes.splice(0..0, [0xEF, 0xBB, 0xBF]);
        }
        std::fs::write(&path, bytes).unwrap_or_else(|e| panic!("{e}"));
        let mut cmd = Command::new(program);
        match shell {
            Shell::Pwsh | Shell::WindowsPowerShell => {
                cmd.args(["-NoProfile", "-NonInteractive", "-File"])
            }
            Shell::Bash => cmd.args(["--noprofile", "--norc"]),
            Shell::Sh => &mut cmd,
        };
        let out = cmd
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The value's UTF-8 bytes in hex, printed by the shell itself, so the console's output
    /// encoding cannot alter the comparison. The script sets its own PATH: Git for Windows'
    /// `od` and `tr` are in its `usr\bin`, which the caller's PATH need not contain.
    fn echo_back(shell: Shell, program: &std::path::Path, value: &str) -> String {
        let (dialect, print) = match shell {
            Shell::Bash => (
                Dialect::Bash,
                "PATH=/usr/bin:/bin:$PATH; printf '%s' \"$V\" | od -An -v -tx1 | tr -d ' \\n'",
            ),
            Shell::Sh => (
                Dialect::Sh,
                "PATH=/usr/bin:/bin:$PATH; printf '%s' \"$V\" | od -An -v -tx1 | tr -d ' \\n'",
            ),
            Shell::Pwsh | Shell::WindowsPowerShell => (
                Dialect::Pwsh,
                "[Console]::Out.Write(([Text.Encoding]::UTF8.GetBytes($env:V) | ForEach-Object { $_.ToString('x2') }) -join '')",
            ),
        };
        let line = assign(dialect, "V", value).unwrap_or_else(|e| panic!("{e:?}"));
        let script = format!("{line}\n{print}\n");
        String::from_utf8_lossy(&run(shell, program, &script))
            .trim()
            .to_owned()
    }

    /// Arbitrary values without NUL or CR, the two characters quoting refuses (D21).
    fn value_strategy() -> impl Strategy<Value = String> {
        let pieces = prop_oneof![
            Just("'".to_owned()),
            Just("\u{2018}\u{2019}\u{201A}\u{201B}".to_owned()),
            Just("\"$HOME`$(id)\\".to_owned()),
            Just("\n\t ".to_owned()),
            Just("!*?[]{}~#;&|<>".to_owned()),
            "[^\u{0}]{0,6}",
        ];
        proptest::collection::vec(pieces, 0..6).prop_map(|v| v.concat().replace('\r', ""))
    }

    fn round_trips(shell: Shell, cases: u32) {
        let Some(program) = shells::for_test(shell) else {
            return;
        };
        let config = ProptestConfig {
            cases,
            failure_persistence: None,
            ..ProptestConfig::default()
        };
        let mut runner = proptest::test_runner::TestRunner::new(config);
        let result = runner.run(&value_strategy(), |value| {
            let got = echo_back(shell, &program, &value);
            prop_assert_eq!(got, hex(value.as_bytes()), "value {:?}", value);
            Ok(())
        });
        if let Err(e) = result {
            panic!("{shell:?}: {e}");
        }
        std::io::stderr().flush().ok();
    }

    /// The escape behind V27 and D21: on Windows, Git for Windows' bash drops a CR inside a
    /// single-quoted literal, so quoting refuses CR for every dialect.
    #[cfg(windows)]
    #[test]
    fn msys_bash_strips_cr_inside_single_quotes() {
        let Some(program) = shells::for_test(Shell::Bash) else {
            return;
        };
        let script = "PATH=/usr/bin:/bin:$PATH\nexport V='a\rb'\nprintf '%s' \"$V\" | od -An -v -tx1 | tr -d ' \\n'\n";
        let got = String::from_utf8_lossy(&run(Shell::Bash, &program, script))
            .trim()
            .to_owned();
        assert_eq!(got, "6162");
    }

    fn refuses_cr(dialect: Dialect) {
        assert_eq!(quote(dialect, "a\rb"), Err(Refused::Cr));
        assert_eq!(quote(dialect, "a\r\nb"), Err(Refused::Cr));
        assert!(quote(dialect, "a\nb").is_ok());
        let values = Values {
            inputs: vec![("x".into(), "1\r".into())],
            ..Values::default()
        };
        assert_eq!(
            render(dialect, &values, None),
            Err(PreambleError::Cr("input x".into()))
        );
    }

    #[test]
    fn bash_refuses_cr() {
        refuses_cr(Dialect::Bash);
    }

    #[test]
    fn sh_refuses_cr() {
        refuses_cr(Dialect::Sh);
    }

    #[test]
    fn pwsh_refuses_cr() {
        refuses_cr(Dialect::Pwsh);
    }

    #[test]
    fn bash_quoting_round_trips() {
        round_trips(Shell::Bash, 48);
    }

    #[test]
    fn sh_quoting_round_trips() {
        round_trips(Shell::Sh, 48);
    }

    /// The script's line 1 is the line behind the first separator, with or without an init.
    #[test]
    fn the_lines_before_the_script_are_those_of_the_preamble() {
        let values = Values {
            run_id: "r".into(),
            step_id: "s".into(),
            nonce: "abc".into(),
            ..Values::default()
        };
        for dialect in [Dialect::Bash, Dialect::Sh, Dialect::Pwsh] {
            let bare = render(dialect, &values, None).unwrap_or_default();
            let init = render(dialect, &values, Some("one\ntwo")).unwrap_or_default();
            let lines = bare.lines().count();
            assert!(lines > 3 && bare.ends_with(&format!("{SEPARATOR}\n")));
            // A separator in the script is the script's own line.
            let script = format!("echo x\n{SEPARATOR}\necho y");
            assert_eq!(lines_before_the_script(&step_text(&bare, &script)), lines);
            assert_eq!(
                lines_before_the_script(&step_text(&init, &script)),
                lines + 2
            );
        }
        assert_eq!(lines_before_the_script("echo x\n"), 0);
        assert_eq!(lines_before_the_script(""), 0);
    }

    #[test]
    fn pwsh_quoting_round_trips() {
        round_trips(Shell::Pwsh, 24);
    }

    /// A non-ASCII gate value built at run time (so the script file's encoding plays no part)
    /// reaches stdout as UTF-8 (V30).
    fn non_ascii_gate_value_is_utf8(shell: Shell) {
        let Some(program) = shells::for_test(shell) else {
            return;
        };
        let values = Values {
            run_id: "r".into(),
            step_id: "s".into(),
            nonce: "abc".into(),
            ..Values::default()
        };
        let preamble = render(Dialect::Pwsh, &values, None).unwrap_or_default();
        let script = "ordo_gate v ('h' + [char]0x00E4 + [char]0x20AC + [char]0x2713)\n";
        let out = run(shell, &program, &step_text(&preamble, script));
        let text = String::from_utf8(out).unwrap_or_else(|e| panic!("{shell:?}: {e}"));
        assert_eq!(
            text.trim_end(),
            "::gate abc v=h\u{e4}\u{20ac}\u{2713}",
            "{shell:?}"
        );
    }

    #[test]
    fn pwsh_7_writes_non_ascii_gate_values_as_utf8() {
        non_ascii_gate_value_is_utf8(Shell::Pwsh);
    }

    #[cfg(windows)]
    #[test]
    fn windows_powershell_writes_non_ascii_gate_values_as_utf8() {
        non_ascii_gate_value_is_utf8(Shell::WindowsPowerShell);
    }

    #[test]
    fn helpers_emit_contract_lines_and_refuse_bad_names_and_newlines() {
        for (shell, dialect) in [
            (Shell::Bash, Dialect::Bash),
            (Shell::Sh, Dialect::Sh),
            (Shell::Pwsh, Dialect::Pwsh),
        ] {
            let Some(program) = shells::for_test(shell) else {
                continue;
            };
            let values = Values {
                run_id: "r".into(),
                step_id: "s".into(),
                nonce: "abc".into(),
                ..Values::default()
            };
            let preamble = render(dialect, &values, None).unwrap_or_default();
            let script = match dialect {
                Dialect::Pwsh => {
                    "ordo_gate free_b '12 GB'\ntry { ordo_gate Bad 1 } catch { 'refused' }\ntry { ordo_info x \"a`nb\" } catch { 'refused' }\n"
                }
                _ => {
                    "ordo_gate free_b '12 GB'\nordo_gate Bad 1 2>/dev/null || echo refused\nordo_info x 'a\nb' 2>/dev/null || echo refused\n"
                }
            };
            let out = run(shell, &program, &step_text(&preamble, script));
            let text = String::from_utf8_lossy(&out).replace("\r\n", "\n");
            assert_eq!(
                text, "::gate abc free_b=12 GB\nrefused\nrefused\n",
                "{shell:?}"
            );
        }
    }
}
