//! V54: what ConPTY draws for plain output, beside what the same program writes to a pipe. Each
//! case runs through [`run_pty_step`] and through [`run_step`], with a native Windows program
//! (PowerShell 7) and, when `ORDO_TEST_WSL_DISTRO` names a distro, through `wsl.exe` in it, at user
//! level and under `/tmp`. `ORDO_CAPTURE_DIR` names a folder that gets every stream, and
//! `ORDO_CAPTURE_TIMES` says how often each case runs: the drawing depends on time. Local only:
//! without `ORDO_CAPTURE_DIR` it skips and says so.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ordo_exec::env::{child_env, resolve_program};
use ordo_exec::normalise::{Reading, read};
use ordo_exec::process::{Control, End, StepSpec, run_step};
use ordo_exec::pty::{COLUMNS, Screen, run_pty_step};
use ordo_exec::redact::Rules;
use ordo_exec::stream::StepStreams;
use ordo_model::Handoff;
use ordo_model::project::FileHandoff;

/// One thing that the program does.
enum Do {
    /// One write.
    Write(String),
    /// A pause in milliseconds.
    Pause(u32),
    /// Numbered lines, each a write of its own without a pause; an empty one after every seventh.
    Flood(u32),
    /// Reads one line with echo off, then writes an empty line's end as a program does.
    Ask,
}

use Do::{Ask, Flood, Pause, Write};

struct Case {
    name: &'static str,
    does: Vec<Do>,
}

fn case(name: &'static str, does: Vec<Do>) -> Case {
    Case { name, does }
}

fn one(name: &'static str, text: impl Into<String>) -> Case {
    case(name, vec![Write(text.into())])
}

/// `n` numbered lines, every one of `empty` followed by an empty line.
fn numbered(n: usize, empty: &[usize]) -> String {
    (1..=n)
        .map(|i| match empty.contains(&i) {
            true => format!("line {i}\n\n"),
            false => format!("line {i}\n"),
        })
        .collect()
}

/// Every line of `text` a write of its own, with a pause after it.
fn slowly(text: &str, ms: u32) -> Vec<Do> {
    text.split_inclusive('\n')
        .flat_map(|l| [Write(l.to_owned()), Pause(ms)])
        .collect()
}

/// Bursts of lines and parts of lines of many lengths, with short pauses: the same ones for one
/// `seed`, but drawn at other moments each time.
fn storm(seed: u32) -> Vec<Do> {
    let mut x = seed;
    let mut next = |n: u32| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (x >> 16) % n
    };
    let mut does = Vec::new();
    for i in 0..60 {
        let mut text = String::new();
        for k in 0..next(24) {
            text.push_str(&match next(5) {
                0 => "\n".into(),
                1 => format!("\x1b[3{}mburst {i}\x1b[0m line {k}\n", 1 + next(6)),
                2 => format!("{}indented {i} {k}\n", " ".repeat(next(30) as usize)),
                3 => format!("burst {i}{}wide {k}\n", " ".repeat(next(40) as usize)),
                _ => format!("burst {i} line {k}\n"),
            });
        }
        text.push_str(&format!("part {i} "));
        does.push(Write(text));
        does.push(Pause(next(30)));
    }
    does.push(Write("\n".into()));
    does
}

const ANSIBLE: &str = concat!(
    "::gate 0123456789abcdef0123456789abcdef added=1\n",
    "\nPLAY [probe] ********************************************************************\n",
    "\nTASK [probe : a task] **********************************************************\n",
    "\x1b[0;32mok: [probe]\x1b[0m\n",
    "\nTASK [probe : another task] ****************************************************\n",
    "\x1b[0;33mchanged: [probe]\x1b[0m\n",
    "\nPLAY RECAP *********************************************************************\n",
    "\x1b[0;33mprobe\x1b[0m                      : \x1b[0;32mok=2   \x1b[0m \x1b[0;33mchanged=1   \x1b[0m ",
    "unreachable=0    failed=0    skipped=1    rescued=0    ignored=0   \n\n",
);

fn cases() -> Vec<Case> {
    let around = [48, 49, 50, 51, 52, 60];
    let sixty = numbered(60, &around);
    let many = numbered(300, &[1, 10, 48, 49, 50, 51, 100, 101, 150, 200, 299, 300]);
    let long = "7".repeat(40_000);
    let wide = "w".repeat(usize::from(COLUMNS));
    let half = |before: usize, after: usize| {
        vec![
            Write(numbered(before, &[3])),
            Write("half ".into()),
            Pause(400),
            Write("a line\n".into()),
            Write(numbered(after, &[2, 55])),
        ]
    };
    vec![
        one("empty-one", "a\n\nb\n"),
        one("empty-two", "a\n\n\nb\n"),
        one("empty-ends", "\n\na\nb\n\n\n"),
        one("no-final-newline", "a\n\nb"),
        one("sixty", sixty.clone()),
        case("sixty-slow", slowly(&sixty, 15)),
        one("three-hundred", many.clone()),
        case("three-hundred-slow", slowly(&many, 5)),
        case("half-short", half(5, 5)),
        case("half-before", half(60, 5)),
        case("half-after", half(5, 60)),
        case("half-both", half(60, 70)),
        case(
            "scroll-burst",
            vec![
                Write(numbered(45, &[10])),
                Pause(200),
                Write(numbered(12, &[4, 5])),
                Pause(200),
                Write(numbered(120, &[30, 80])),
            ],
        ),
        one(
            "colour",
            "\x1b[31mred\x1b[0m plain\n\n\x1b[1;32mgreen\x1b[0m                              after\n\x1b[41m   \x1b[0m x                    \x1b[33my\x1b[0m\n",
        ),
        one(
            "spaces",
            "a                    b\nend                    \n                    c\n\n          \nd   \ne\n",
        ),
        one("indent", "abcd\n    efgh\n    \n    ijkl\n\n    mn\n"),
        one("long", format!("{long}\n\nafter\n")),
        case(
            "long-slow",
            slowly(&format!("a\n{long}\n\nafter\n\nb\n"), 60),
        ),
        one("tabs", "a\tb\n\tc\n\n\td\t\te\n"),
        one(
            "non-ascii",
            "h\u{e4}\u{20ac}\u{2713}\n\n\u{4f60}\u{597d} x\n\u{1f600} y                    z\n\ne\u{301}q\n",
        ),
        case(
            "prompt",
            vec![
                Write("before\n\n".into()),
                Ask,
                Write("\nlen\n\nafter\n".into()),
            ],
        ),
        case(
            "progress",
            vec![
                Write("start\n\n".into()),
                Write(" 10%".into()),
                Pause(60),
                Write("\r 50% half".into()),
                Pause(60),
                Write("\r100%     \n".into()),
                Write("\ndone\n".into()),
            ],
        ),
        one("ansible", ANSIBLE),
        case("ansible-slow", slowly(ANSIBLE, 40)),
        case(
            "ansible-scrolled",
            vec![Write(numbered(44, &[7])), Pause(100), Write(ANSIBLE.into())],
        ),
        one("exact", format!("a\n{wide}\n\nafter\n")),
        case("exact-slow", slowly(&format!("a\n{wide}\n\nafter\n"), 60)),
        one("exact-twice", format!("{wide}{wide}\nafter\n\nb\n")),
        case("flood", vec![Flood(1500)]),
        one("flood-one", numbered(3000, &[1, 700, 1500, 2990])),
        case("storm", storm(1)),
        case("storm-two", storm(2)),
        case("storm-long", storm(3)),
        one("control", "a\x01b\n\nc\x7fd\n"),
    ]
}

/// The script of `case` for PowerShell 7: raw bytes to the console or the pipe.
fn pwsh(case: &Case) -> String {
    let mut s = String::from(
        "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n$o = [Console]::OpenStandardOutput()\n\
         function W($h) { $b = [Convert]::FromHexString($h); $o.Write($b, 0, $b.Length); $o.Flush() }\n",
    );
    for d in &case.does {
        s.push_str(&match d {
            Write(t) => {
                let hex: String = t.bytes().map(|b| format!("{b:02x}")).collect();
                format!("W '{hex}'\n")
            }
            Flood(n) => format!(
                "foreach ($i in 1..{n}) {{ $b = [Text.Encoding]::ASCII.GetBytes(\"flood $i`n\"); $o.Write($b, 0, $b.Length); if ($i % 7 -eq 0) {{ $o.WriteByte(10) }} }}\n"
            ),
            Pause(ms) => format!("Start-Sleep -Milliseconds {ms}\n"),
            Ask => "W '70617373776f72643a20'\nif (-not [Console]::IsInputRedirected) { while ([Console]::ReadKey($true).KeyChar -ne \"`r\") {} }\n"
                .into(),
        });
    }
    s
}

/// The script of `case` for bash. A write of more than a line goes through a file and `cat`, so it
/// is one write.
fn bash(case: &Case) -> String {
    let mut s = String::from("f=$(mktemp /tmp/ordo-v54-XXXXXX)\ntrap 'rm -f \"$f\"' EXIT\n");
    for d in &case.does {
        s.push_str(&match d {
            Write(t) => {
                let octal: String = t
                    .bytes()
                    .map(|b| match b {
                        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b' ' => char::from(b).to_string(),
                        _ => format!("\\{b:03o}"),
                    })
                    .collect();
                format!("printf '{octal}' > \"$f\"; cat \"$f\"\n")
            }
            Flood(n) => format!(
                "for ((i = 1; i <= {n}; i++)); do echo \"flood $i\"; ((i % 7)) || echo; done\n"
            ),
            Pause(ms) => format!("sleep {}.{:03}\n", ms / 1000, ms % 1000),
            Ask => "stty -echo 2>/dev/null\nprintf 'password: '\n[ -t 0 ] && IFS= read -r pw\nstty echo 2>/dev/null\n"
                .into(),
        });
    }
    s
}

struct Quiet;

impl Control for Quiet {
    fn cancel_requested(&mut self) -> bool {
        false
    }
    fn now(&self) -> String {
        "t".into()
    }
}

/// Types a password once the program asks.
#[derive(Default)]
struct Typist {
    shown: Vec<u8>,
    typed: bool,
}

impl Screen for Typist {
    fn show(&mut self, bytes: &[u8]) {
        self.shown.extend_from_slice(bytes);
    }
    fn keys(&mut self) -> Option<Vec<u8>> {
        let asked = String::from_utf8_lossy(&self.shown).contains("password:");
        (asked && !std::mem::replace(&mut self.typed, asked)).then(|| b"typed\r".to_vec())
    }
}

/// Who runs the cases.
struct Runner {
    name: &'static str,
    program: PathBuf,
    args: Vec<String>,
    file: FileHandoff,
    script: fn(&Case) -> String,
}

fn program(name: &str) -> PathBuf {
    let path = std::env::var("PATH").ok();
    let ext = std::env::var("PATHEXT").ok();
    resolve_program(name, path.as_deref(), ext.as_deref())
        .unwrap_or_else(|| panic!("{name} does not resolve"))
}

fn native(dir: &Path) -> Runner {
    let dir = dir.join("handoff").to_string_lossy().into_owned();
    Runner {
        name: "native",
        program: program("pwsh"),
        args: ["-NoProfile", "-File", "{script}"].map(Into::into).into(),
        file: FileHandoff {
            dir: dir.clone(),
            console_dir: dir,
            ext: ".ps1".into(),
            encoding: None,
        },
        script: pwsh,
    }
}

fn wsl(distro: &str) -> Runner {
    let dir = format!("/tmp/ordo-v54-{}", std::process::id());
    in_distro(distro, &["mkdir", "-p", &dir]);
    Runner {
        name: "wsl",
        program: program("wsl.exe"),
        args: ["-d", distro, "-e", "bash", "{script}"]
            .map(Into::into)
            .into(),
        file: FileHandoff {
            console_dir: format!(r"\\wsl.localhost\{distro}{}", dir.replace('/', r"\")),
            dir,
            ext: ".sh".into(),
            encoding: None,
        },
        script: bash,
    }
}

fn in_distro(distro: &str, argv: &[&str]) {
    let out = Command::new("wsl.exe")
        .args(["-d", distro, "-e"])
        .args(argv)
        .output()
        .unwrap_or_else(|e| panic!("wsl.exe: {e}"));
    assert!(out.status.success(), "{argv:?}: {out:?}");
}

/// The stream of one run of `case`: the terminal's with `tty`, else the pipe's.
fn stream(runner: &Runner, case: &Case, dir: &Path, tty: bool) -> Vec<u8> {
    let lookup = |k: &str| std::env::var(k).ok();
    let spec = StepSpec {
        program: runner.program.clone(),
        args: runner.args.clone(),
        handoff: Handoff::File,
        file: Some(runner.file.clone()),
        run_id: format!("r-{}-{tty}", case.name),
        step_n: 1,
        parser: None,
        env: child_env(None, &lookup),
        cwd: None,
        text: (runner.script)(case),
        timeout: Some(Duration::from_secs(60)),
    };
    let mut streams =
        StepStreams::create(&dir.join("step"), Rules::default()).unwrap_or_else(|e| panic!("{e}"));
    let run = match tty {
        true => run_pty_step(
            &spec,
            &mut streams,
            &mut Quiet,
            Some(&mut Typist::default()),
        ),
        false => run_step(&spec, &mut streams, &mut Quiet),
    };
    assert_eq!(run.end, End::Exited, "{} {}", runner.name, case.name);
    assert_eq!(run.rc, Some(0), "{} {}", runner.name, case.name);
    streams.stdout().to_vec()
}

fn capture(runner: &Runner, dir: &Path, to: &Path, times: u32) {
    let only = std::env::var("ORDO_CAPTURE_CASE").ok();
    for case in cases() {
        if only.as_ref().is_some_and(|o| o != case.name) {
            continue;
        }
        let save = |bytes: &[u8], kind: &str| {
            let name = format!("{}.{}.{kind}", case.name, runner.name);
            std::fs::write(to.join(name), bytes).unwrap_or_else(|e| panic!("{e}"));
        };
        let pipe = stream(runner, &case, dir, false);
        save(&pipe, "pipe");
        for k in 1..=times {
            let pty = stream(runner, &case, dir, true);
            save(&pty, &format!("{k}.pty"));
            same(&case, &pty, &pipe);
        }
        println!("{} {}: {times} times", runner.name, case.name);
    }
}

/// The terminal's stream gives the lines of the pipe, but for spaces at their end. The console turns
/// tabs into cells and drops control characters, so those two cases have no pipe to agree with.
fn same(case: &Case, pty: &[u8], pipe: &[u8]) {
    let read = read(pty, Reading::Terminal);
    let name = case.name;
    assert_eq!(
        read.unresolved,
        None,
        "{name}: {:?}",
        String::from_utf8_lossy(pty)
    );
    if matches!(name, "tabs" | "control") {
        return;
    }
    let trimmed = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .map(|l| l.trim_end_matches(' ').to_owned())
            .collect()
    };
    let pipe = self::read(pipe, Reading::Text);
    assert!(
        trimmed(&read.lines) == trimmed(&pipe.lines),
        "{name}: {:?}",
        String::from_utf8_lossy(pty)
    );
}

fn captures(test: &str) -> Option<(PathBuf, PathBuf, u32)> {
    let Some(to) = std::env::var_os("ORDO_CAPTURE_DIR") else {
        println!("{test}: skipped: ORDO_CAPTURE_DIR names no folder (V54 is local only)");
        return None;
    };
    let times = std::env::var("ORDO_CAPTURE_TIMES").ok();
    let times = times.and_then(|t| t.parse().ok()).unwrap_or(5);
    let dir = std::env::temp_dir().join(format!("ordo-v54-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    Some((dir, PathBuf::from(to), times))
}

#[test]
fn v54_native() {
    let Some((dir, to, times)) = captures("v54_native") else {
        return;
    };
    capture(&native(&dir), &dir, &to, times);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v54_wsl() {
    let Some((dir, to, times)) = captures("v54_wsl") else {
        return;
    };
    let distro = std::env::var("ORDO_TEST_WSL_DISTRO").unwrap_or_default();
    if distro.is_empty() {
        println!("v54_wsl: skipped: ORDO_TEST_WSL_DISTRO does not name a WSL distro");
        return;
    }
    let runner = wsl(&distro);
    capture(&runner, &dir, &to, times);
    in_distro(&distro, &["rm", "-rf", &runner.file.dir]);
    let _ = std::fs::remove_dir_all(&dir);
}
