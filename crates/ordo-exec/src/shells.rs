//! Locating bash, sh and pwsh on this machine (used by tests and `ordo doctor`).
//!
//! Provenance: copied from planrun (https://github.com/Renseck/planrun),
//! `crates/planrun-exec/src/shell/bash.rs` (`locate`, `git_bash`) and
//! `crates/planrun-exec/src/shell/pwsh.rs` (`locate`), commit
//! c24f4398580b0840412904d7d6337959a7f13b58 (planrun v0.4.3 is e9d40aee70368aefc93bc5c2afeef427319d2a25).
//! Adapted: `sh` added (Git for Windows' `usr\bin\sh.exe` beside `bash.exe`; `/bin/sh` elsewhere);
//! errors are plain strings; no session dialects. A fix needed here and in planrun triggers a
//! shared crate (D2).

use std::path::PathBuf;
use std::process::{Command, Output};

/// How much of a shell's stderr a message has, in characters.
const STDERR: usize = 300;

/// A shell ordo can quote for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// GNU bash.
    Bash,
    /// POSIX sh.
    Sh,
    /// PowerShell 7.
    Pwsh,
    /// Windows PowerShell 5.1 (`powershell.exe`), dialect pwsh; Windows only.
    WindowsPowerShell,
}

/// Finds `shell`; `Err` says why it is unavailable.
pub fn locate(shell: Shell) -> Result<PathBuf, String> {
    match shell {
        Shell::Bash => locate_bash(),
        Shell::Sh => locate_sh(),
        Shell::Pwsh => locate_pwsh(),
        Shell::WindowsPowerShell => locate_windows_powershell(),
    }
}

/// Windows: `<root>\usr\bin\bash.exe`, where `<root>` is the first of `git --exec-path` and its
/// parents (at most four levels up) that has one; checked with `uname -s`, which must report
/// MINGW or MSYS. Elsewhere: `bash` from `PATH`, checked with `$BASH_VERSION`.
fn locate_bash() -> Result<PathBuf, String> {
    let program = if cfg!(windows) {
        git_usr_bin("bash.exe")?
    } else {
        PathBuf::from("bash")
    };
    let check = if cfg!(windows) {
        "PATH=/usr/bin:$PATH uname -s"
    } else {
        "echo \"$BASH_VERSION\""
    };
    let out = Command::new(&program)
        .args(["--noprofile", "--norc", "-c", check])
        .output()
        .map_err(|e| format!("{} did not start: {e}", program.display()))?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let accepted = if cfg!(windows) {
        said.starts_with("MINGW") || said.starts_with("MSYS")
    } else {
        !said.is_empty()
    };
    if !out.status.success() || !accepted {
        return Err(format!(
            "{} answered {said:?} to `{check}`",
            program.display()
        ));
    }
    Ok(program)
}

fn locate_sh() -> Result<PathBuf, String> {
    let program = if cfg!(windows) {
        git_usr_bin("sh.exe")?
    } else {
        PathBuf::from("/bin/sh")
    };
    let out = Command::new(&program)
        .args(["-c", "echo ok"])
        .output()
        .map_err(|e| format!("{} did not start: {e}", program.display()))?;
    if !out.status.success() || String::from_utf8_lossy(&out.stdout).trim() != "ok" {
        return Err(format!("{} did not answer `echo ok`", program.display()));
    }
    Ok(program)
}

fn git_usr_bin(exe: &str) -> Result<PathBuf, String> {
    let out = Command::new("git")
        .arg("--exec-path")
        .output()
        .map_err(|e| format!("`git --exec-path` did not run: {e}"))?;
    let exec_path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    exec_path
        .ancestors()
        .take(5)
        .map(|dir| dir.join("usr").join("bin").join(exe))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("no usr\\bin\\{exe} at or above {}", exec_path.display()))
}

/// `pwsh` from `PATH`, when it is PowerShell 7 or later; Windows PowerShell 5.1 is
/// `powershell.exe` and never used.
fn locate_pwsh() -> Result<PathBuf, String> {
    let out = Command::new("pwsh")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$PSVersionTable.PSVersion.Major",
        ])
        .output()
        .map_err(|e| format!("`pwsh` did not start: {e}"))?;
    let major = String::from_utf8_lossy(&out.stdout).trim().parse::<u32>();
    match major {
        Ok(major) if out.status.success() && major >= 7 => Ok(PathBuf::from("pwsh")),
        Ok(major) => Err(format!("PowerShell {major} is older than 7")),
        Err(_) => Err(no_version("pwsh", &out)),
    }
}

/// `powershell.exe` from `PATH`, when it reports major version 5 (Windows only).
fn locate_windows_powershell() -> Result<PathBuf, String> {
    if !cfg!(windows) {
        return Err("Windows PowerShell exists on Windows only".to_owned());
    }
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$PSVersionTable.PSVersion.Major",
        ])
        .output()
        .map_err(|e| format!("`powershell.exe` did not start: {e}"))?;
    let major = String::from_utf8_lossy(&out.stdout).trim().parse::<u32>();
    match major {
        Ok(5) if out.status.success() => Ok(PathBuf::from("powershell.exe")),
        Ok(major) => Err(format!("powershell.exe reported version {major}, not 5")),
        Err(_) => Err(no_version("powershell.exe", &out)),
    }
}

/// Why `program` gave no version: how it ended and the start of its stderr, with control characters
/// escaped. Only [`for_test`] prints it; `ordo doctor` drops the reason (D204).
fn no_version(program: &str, out: &Output) -> String {
    let stderr = crate::visible::field(String::from_utf8_lossy(&out.stderr).trim());
    let start: String = stderr.chars().take(STDERR).collect();
    format!(
        "`{program}` did not report its version ({}); stderr: \"{start}\"",
        out.status
    )
}

/// For tests: the shell's path, or `None` after printing why it is skipped. With
/// `ORDO_REQUIRE_SHELLS=1` a missing shell panics instead.
pub fn for_test(shell: Shell) -> Option<PathBuf> {
    match locate(shell) {
        Ok(p) => Some(p),
        Err(why) if std::env::var("ORDO_REQUIRE_SHELLS").as_deref() == Ok("1") => {
            panic!("{shell:?} is required (ORDO_REQUIRE_SHELLS=1): {why}")
        }
        Err(why) => {
            eprintln!("skipped: {shell:?} unavailable: {why}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{ExitStatus, Output};

    #[cfg(unix)]
    fn ended_with_3() -> (ExitStatus, &'static str) {
        use std::os::unix::process::ExitStatusExt;
        (ExitStatus::from_raw(3 << 8), "exit status: 3")
    }

    #[cfg(windows)]
    fn ended_with_3() -> (ExitStatus, &'static str) {
        use std::os::windows::process::ExitStatusExt;
        (ExitStatus::from_raw(3), "exit code: 3")
    }

    #[test]
    fn a_shell_without_a_version_tells_how_it_ended_and_the_start_of_its_stderr_d204() {
        let (status, ended) = ended_with_3();
        let told = |stderr: &[u8]| {
            let out = Output {
                status,
                stdout: Vec::new(),
                stderr: stderr.to_vec(),
            };
            super::no_version("pwsh", &out)
        };
        let head = format!("`pwsh` did not report its version ({ended}); stderr: ");
        assert_eq!(told(b""), format!("{head}\"\""));
        assert_eq!(
            told(b"\x1b[31mno\r\nmemory\n"),
            format!("{head}\"\\x1b[31mno\\r\\nmemory\"")
        );
        assert_eq!(
            told("\u{e9}".repeat(301).as_bytes()),
            format!("{head}\"{}\"", "\u{e9}".repeat(300))
        );
    }
}
