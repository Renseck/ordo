//! scripts/install.ps1 and scripts/install.sh (spec 15.6), with stubs for cargo, claude, curl and
//! uname, and temporary folders for everything that they write. install.ps1 runs on Windows,
//! install.sh on both systems.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Fixture, code, err, exists, out};
use ordo_exec::process::sha256_hex;
use ordo_exec::shells::{Shell, for_test};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Script {
    Ps1,
    Sh,
}

/// The stub of a tool logs its call. cargo's puts a file where the binary goes; claude's looks
/// whether binary and marketplace are there when it is called.
const CARGO_PS1: &str = r#"Add-Content $env:STUB_LOG "cargo $args"
if ($env:STUB_CARGO) { exit $env:STUB_CARGO }
$bin = Join-Path $args[$args.IndexOf('--root') + 1] 'bin'
$null = New-Item -ItemType Directory -Force $bin
Set-Content (Join-Path $bin 'ordo.exe') 'stub'
exit 0
"#;
const CLAUDE_PS1: &str = r#"$text = "claude $args"
if ("$args" -match 'marketplace add') {
    $text += "; binary $(Test-Path (Join-Path (Split-Path $args[3]) 'ordo.exe')); marketplace $(Test-Path (Join-Path $args[3] '.claude-plugin/marketplace.json'))"
}
Add-Content $env:STUB_LOG $text
if ($env:STUB_CLAUDE -and "$args" -match $env:STUB_CLAUDE) { exit 7 }
exit 0
"#;
const CARGO_SH: &str = r#"#!/bin/sh
echo "cargo $*" >>"$STUB_LOG"
[ -z "${STUB_CARGO:-}" ] || exit "$STUB_CARGO"
while [ "$1" != --root ]; do shift; done
mkdir -p "$2/bin"
echo stub >"$2/bin/ordo"
"#;
const CLAUDE_SH: &str = r#"#!/bin/sh
text="claude $*"
case "$*" in *'marketplace add'*)
    binary=False; [ ! -f "$4/../ordo" ] || binary=True
    there=False; [ ! -f "$4/.claude-plugin/marketplace.json" ] || there=True
    text="$text; binary $binary; marketplace $there" ;;
esac
echo "$text" >>"$STUB_LOG"
case "$*" in *"${STUB_CLAUDE:-nothing}"*) exit 7 ;; esac
"#;

/// curl's stub gives a file of the folder `release` for an address of the release, and nothing else.
const CURL_PS1: &str = r#"Add-Content $env:STUB_LOG "curl $args"
if ($env:STUB_CURL -and "$args" -match $env:STUB_CURL) { exit 22 }
$file = Join-Path $env:STUB_FILES (Split-Path $args[-1] -Leaf)
if (-not (Test-Path $file)) { exit 22 }
Copy-Item $file $args[$args.IndexOf('--output') + 1]
exit 0
"#;
const CURL_SH: &str = r#"#!/bin/sh
echo "curl $*" >>"$STUB_LOG"
case "$*" in *"${STUB_CURL:-nothing}"*) exit 22 ;; esac
while [ "$1" != --output ]; do shift; done
[ -f "$STUB_FILES/${3##*/}" ] || exit 22
cp "$STUB_FILES/${3##*/}" "$2"
"#;
const UNAME_SH: &str = r#"#!/bin/sh
case "$1" in -s) echo Linux ;; *) echo "${STUB_MACHINE:-x86_64}" ;; esac
"#;

struct Install {
    f: Fixture,
    script: Script,
    shell: PathBuf,
}

/// The installers that can run here.
fn each(tag: &str) -> Vec<Install> {
    let mut all = vec![(Script::Sh, Shell::Sh)];
    if cfg!(windows) {
        all.push((Script::Ps1, Shell::Pwsh));
    }
    let one = |(script, shell)| {
        let shell = for_test(shell)?;
        let f = Fixture::new(&format!("{tag}-{script:?}"));
        let stubs: &[_] = match script {
            Script::Ps1 => &[
                ("cargo.ps1", CARGO_PS1),
                ("claude.ps1", CLAUDE_PS1),
                ("curl.ps1", CURL_PS1),
            ],
            Script::Sh => &[
                ("cargo", CARGO_SH),
                ("claude", CLAUDE_SH),
                ("curl", CURL_SH),
                ("uname", UNAME_SH),
            ],
        };
        for (name, text) in stubs {
            write(&f.root.join("stubs").join(name), text);
        }
        for dir in ["home", "tmp"] {
            std::fs::create_dir_all(f.root.join(dir)).unwrap_or_else(|e| panic!("{e}"));
        }
        Some(Install { f, script, shell })
    };
    all.into_iter().filter_map(one).collect()
}

fn write(path: &Path, text: &str) {
    let dir = path.parent().unwrap_or_else(|| panic!("{path:?}"));
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(path, mode).unwrap_or_else(|e| panic!("{e}"));
    }
}

fn repository() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Without `\\?\`, which the shells do not take.
    let dir = dir.canonicalize().unwrap_or_else(|e| panic!("{e}"));
    PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"))
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The result of one run: the exit code, what it said, and the calls of the stubs.
struct Ran {
    code: i32,
    said: String,
    calls: Vec<String>,
}

impl Install {
    fn root(&self) -> PathBuf {
        self.f.root.join("root")
    }

    fn market(&self) -> PathBuf {
        self.root().join("bin/ordo-claude-marketplace")
    }

    fn command(&self) -> Command {
        let (scripts, stubs) = (repository().join("scripts"), self.f.root.join("stubs"));
        let mut c = Command::new(&self.shell);
        match self.script {
            Script::Ps1 => {
                let system = std::env::var("SystemRoot").unwrap_or_default();
                c.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-File",
                ])
                .arg(scripts.join("install.ps1"))
                .env("PATH", format!("{};{system}\\System32", stubs.display()))
                .env("TMP", self.f.root.join("tmp"))
                .env("TEMP", self.f.root.join("tmp"))
                .env("LOCALAPPDATA", self.f.root.join("home/local"));
            }
            // On Windows the shell's own tools are on no PATH of the system.
            Script::Sh => {
                let path = "cd \"$1\" && PATH=$PWD:/usr/bin:/bin && export PATH && shift && exec sh \"$@\"";
                c.args(["-c", path, "sh", &slashes(&stubs)]);
                c.arg(slashes(&scripts.join("install.sh")))
                    .env("TMPDIR", slashes(&self.f.root.join("tmp")))
                    .env("SHELL", "/bin/bash");
            }
        }
        c.current_dir(&self.f.root)
            .env("STUB_LOG", self.f.root.join("calls"))
            .env("STUB_FILES", slashes(&self.f.root.join("release")))
            .env("USERPROFILE", self.f.root.join("home"))
            .env("HOME", slashes(&self.f.root.join("home")))
            .env("CLAUDE_CONFIG_DIR", self.f.claude_dir());
        for name in ["CARGO_HOME", "CARGO_INSTALL_ROOT", "CLAUDECODE"] {
            c.env_remove(name);
        }
        c
    }

    /// The options, spelled for install.sh.
    fn run(&self, options: &[&str], more: &dyn Fn(&mut Command)) -> Ran {
        let mut c = self.command();
        for o in options {
            match (self.script, *o) {
                (Script::Ps1, "--from-source") => c.arg("-FromSource"),
                (Script::Ps1, "--version") => c.arg("-Version"),
                (Script::Ps1, "--no-claude") => c.arg("-NoClaude"),
                (Script::Ps1, "--root") => c.arg("-Root"),
                (Script::Sh, o) => c.arg(o.replace('\\', "/")),
                (Script::Ps1, o) => c.arg(o),
            };
        }
        more(&mut c);
        let log = self.f.root.join("calls");
        let _ = std::fs::remove_file(&log);
        let o = c.output().unwrap_or_else(|e| panic!("{e}"));
        let calls = std::fs::read_to_string(&log).unwrap_or_default();
        Ran {
            code: code(&o),
            said: out(&o) + &err(&o),
            calls: calls.lines().map(|l| l.trim().to_owned()).collect(),
        }
    }

    fn install(&self, more: &dyn Fn(&mut Command)) -> Ran {
        let root = self.root().to_string_lossy().into_owned();
        self.run(&["--from-source", "--root", &root], more)
    }
}

fn nothing(_: &mut Command) {}

/// The version that the binary of a made release says it has.
const OURS: &str = env!("CARGO_PKG_VERSION");

/// A release `version`: what curl's stub finds.
impl Install {
    fn archive(&self, version: &str) -> String {
        match self.script {
            Script::Ps1 => format!("ordo-v{version}-x86_64-pc-windows-msvc.zip"),
            Script::Sh => format!("ordo-v{version}-x86_64-unknown-linux-musl.tar.gz"),
        }
    }

    fn release(&self, version: &str) {
        let files = self.f.root.join("release");
        let archive = self.archive(version);
        let name = archive.trim_end_matches(".tar.gz").trim_end_matches(".zip");
        let top = files.join(name);
        let mut c = Command::new(&self.shell);
        match self.script {
            Script::Ps1 => {
                write(&top.join("LICENSE"), "x");
                std::fs::copy(env!("CARGO_BIN_EXE_ordo"), top.join("ordo.exe"))
                    .unwrap_or_else(|e| panic!("{e}"));
                let zip = "[IO.Compression.ZipFile]::CreateFromDirectory($env:TOP, \"$env:TOP.zip\", 'NoCompression', $true)";
                c.args(["-NoProfile", "-NonInteractive", "-Command", zip]);
            }
            Script::Sh => {
                write(
                    &top.join("ordo"),
                    &format!("#!/bin/sh\necho 'ordo {OURS}'\n"),
                );
                let tar = "PATH=/usr/bin:/bin:$PATH; tar -czf \"$1.tar.gz\" \"$1\"";
                c.args(["-c", tar, "sh", name]);
            }
        }
        let o = c.current_dir(&files).env("TOP", &top).output();
        let o = o.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(code(&o), 0, "{}", err(&o));
        let bytes = std::fs::read(files.join(&archive)).unwrap_or_else(|e| panic!("{e}"));
        let other = format!("{}  record.json\n", "0".repeat(64));
        self.sums(&format!("{}  {archive}\n{other}", sha256_hex(&bytes)));
    }

    fn sums(&self, text: &str) {
        write(&self.f.root.join("release/SHA256SUMS"), text);
    }

    fn binary(&self) -> PathBuf {
        let name = match self.script {
            Script::Ps1 => "ordo.exe",
            Script::Sh => "ordo",
        };
        self.root().join("bin").join(name)
    }

    fn install_release(&self, version: &str, more: &dyn Fn(&mut Command)) -> Ran {
        let root = self.root().to_string_lossy().into_owned();
        self.run(&["--version", version, "--root", &root], more)
    }

    /// Nothing is left of a run but what it installed.
    fn clean(&self, said: &str) {
        let left = |dir: PathBuf| std::fs::read_dir(dir).map_or(0, Iterator::count);
        assert_eq!(left(self.f.root.join("tmp")), 0, "{said}");
        assert!(left(self.root().join("bin")) <= 1, "{said}");
    }
}

#[test]
fn the_binary_goes_first_then_the_plugin_from_a_copy_beside_it() {
    for i in each("install") {
        let r = i.install(&nothing);
        assert_eq!(r.code, 0, "{}", r.said);
        assert_eq!(r.calls.len(), 4, "{:?}: {:#?}", i.script, r.calls);
        assert!(r.calls[0].starts_with("cargo install --locked --force --path "));
        assert_eq!(r.calls[1], "claude plugin marketplace remove ordo");
        assert!(
            r.calls[2].starts_with("claude plugin marketplace add "),
            "{}",
            r.calls[2]
        );
        assert!(
            r.calls[2].contains("ordo-claude-marketplace; binary True; marketplace True"),
            "{}",
            r.calls[2]
        );
        assert_eq!(r.calls[3], "claude plugin install ordo@ordo");
        for name in [
            ".claude-plugin/marketplace.json",
            "claude-plugin/rules.json",
            "claude-plugin/hooks/hooks.json",
            "claude-plugin/.claude-plugin/plugin.json",
            "claude-plugin/skills/ordo/SKILL.md",
        ] {
            let of = |dir: PathBuf| {
                std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
            };
            assert!(of(i.market()) == of(repository()), "{name}");
        }
        assert!(r.said.contains("(CLAUDE_CONFIG_DIR)"), "{}", r.said);
        assert_eq!(r.said.matches("to take it out: ").count(), 2, "{}", r.said);
        assert!(r.said.contains("run `ordo doctor`"), "{}", r.said);
        // The script itself wrote nothing for Claude Code.
        assert!(!i.f.claude_dir().exists() && !i.f.root.join("home/.claude").exists());

        // Again: what an older copy had is gone.
        write(&i.market().join("claude-plugin/old.json"), "{}");
        let r = i.install(&nothing);
        assert_eq!((r.code, r.calls.len()), (0, 4), "{}", r.said);
        assert!(!i.market().join("claude-plugin/old.json").exists());
    }
}

#[test]
fn without_claude_or_when_asked_there_is_only_the_binary() {
    for i in each("install-binary") {
        let root = i.root().to_string_lossy().into_owned();
        let r = i.run(&["--from-source", "--root", &root, "--no-claude"], &nothing);
        assert_eq!((r.code, r.calls.len()), (0, 1), "{}", r.said);
        assert!(r.said.contains("no plugin, as asked"), "{}", r.said);

        for name in ["claude", "claude.ps1"] {
            let _ = std::fs::remove_file(i.f.root.join("stubs").join(name));
        }
        let r = i.install(&nothing);
        assert_eq!((r.code, r.calls.len()), (0, 1), "{}", r.said);
        assert!(r.said.contains("claude is not on PATH"), "{}", r.said);
        assert!(i.root().join("bin").is_dir() && !i.market().exists());
    }
}

#[test]
fn a_build_that_fails_ends_it_before_the_plugin() {
    for i in each("install-red") {
        let r = i.install(&|c| {
            c.env("STUB_CARGO", "101");
        });
        assert_eq!((r.code, r.calls.len()), (1, 1), "{}", r.said);
        assert!(r.said.contains("nothing else was done"), "{}", r.said);
    }
}

#[test]
fn a_plugin_that_cannot_be_registered_is_a_warning() {
    for i in each("install-warn") {
        for (fails, calls) in [("marketplace add", 3), ("plugin install", 4)] {
            let r = i.install(&|c| {
                c.env("STUB_CLAUDE", fails);
            });
            assert_eq!((r.code, r.calls.len()), (0, calls), "{fails}: {}", r.said);
            assert!(
                r.said
                    .contains("WARNING: ordo: the plugin is not registered"),
                "{}",
                r.said
            );
            assert!(!r.said.contains("ordo: registered"), "{}", r.said);
        }
        // A folder that is not ordo's is left as it is.
        std::fs::remove_dir_all(i.market()).unwrap_or_else(|e| panic!("{e}"));
        write(&i.market().join("mine.txt"), "x");
        let r = i.install(&nothing);
        assert_eq!((r.code, r.calls.len()), (0, 1), "{}", r.said);
        assert!(r.said.contains("left alone"), "{}", r.said);
        assert!(i.market().join("mine.txt").is_file());
    }
}

#[test]
fn a_clone_goes_by_default_into_cargos_own_folder() {
    for i in each("install-default") {
        let r = i.run(&["--from-source"], &|c| {
            c.env_remove("CLAUDE_CONFIG_DIR");
        });
        assert_eq!(r.code, 0, "{}", r.said);
        assert!(
            i.f.root
                .join("home/.cargo/bin/ordo-claude-marketplace")
                .is_dir(),
            "{}",
            r.said
        );
        assert!(r.said.contains("(the normal one)"), "{}", r.said);
        let own = i.f.root.join("own");
        let r = i.run(&["--from-source", "--no-claude"], &|c| {
            c.env("CARGO_HOME", slashes(&own));
        });
        assert_eq!((r.code, own.join("bin").is_dir()), (0, true), "{}", r.said);
    }
}

#[test]
fn it_wants_one_named_release_or_the_clone() {
    for i in each("install-choice") {
        for (options, why) in [
            (&[][..], "give one of the two"),
            (&["--no-claude"][..], "give one of the two"),
            (
                &["--version", "1.0.0", "--from-source"][..],
                "give one of the two",
            ),
            (&["--version", "v1.0.0"][..], "is no version"),
            (&["--version", "1.0"][..], "is no version"),
            (&["--version", "latest"][..], "is no version"),
            (&["--version", "1.0.0/../x"][..], "is no version"),
        ] {
            let r = i.run(options, &nothing);
            assert_eq!((r.code, r.calls.len()), (1, 0), "{options:?}: {}", r.said);
            assert!(r.said.contains(why), "{options:?}: {}", r.said);
        }
    }
}

#[test]
fn a_release_is_checked_put_in_place_and_then_its_plugin() {
    for i in each("install-release") {
        i.release(OURS);
        write(&i.binary(), "the old one");
        let r = i.install_release(OURS, &nothing);
        assert_eq!(r.code, 0, "{}", r.said);
        assert_eq!(r.calls.len(), 5, "{:#?}", r.calls);
        let from = format!("https://github.com/Renseck/ordo/releases/download/v{OURS}");
        for (call, file) in r.calls.iter().zip([&i.archive(OURS), "SHA256SUMS"]) {
            assert!(call.starts_with("curl --disable --fail "), "{call}");
            assert!(
                call.contains("--proto =https --proto-redir =https"),
                "{call}"
            );
            assert!(call.ends_with(&format!(" {from}/{file}")), "{call}");
        }
        assert_eq!(r.calls[2], "claude plugin marketplace remove ordo");
        let add = format!("claude plugin marketplace add Renseck/ordo#v{OURS}");
        assert!(r.calls[3].starts_with(&add), "{}", r.calls[3]);
        assert_eq!(r.calls[4], "claude plugin install ordo@ordo");
        // Without the profile of the user, whose modules can write on stdout.
        let (options, call) = match i.script {
            Script::Ps1 => (
                &["-NoProfile", "-NonInteractive", "-Command"][..],
                format!("& '{}' --version", i.binary().display()),
            ),
            Script::Sh => (&["-c"][..], format!("'{}' --version", slashes(&i.binary()))),
        };
        let o = Command::new(&i.shell).args(options).arg(&call).output();
        let o = o.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out(&o).trim(), format!("ordo {OURS}"), "{}", err(&o));
        assert!(!exists(&i.market()), "{}", r.said);
        i.clean(&r.said);
        // It is on no PATH here, and the way to put it there is printed.
        assert!(r.said.contains("is not on PATH"), "{}", r.said);
        let way = match i.script {
            Script::Ps1 => "SetEnvironmentVariable('Path', '",
            Script::Sh => ">> ~/.bashrc",
        };
        assert_eq!(r.said.matches(way).count(), 1, "{}", r.said);
        assert!(!i.f.claude_dir().exists(), "{}", r.said);
        for other in [".claude", ".cargo", ".local", ".bashrc", "local/Programs"] {
            assert!(!exists(&i.f.root.join("home").join(other)), "{other}");
        }
    }
}

#[test]
fn a_release_goes_by_default_into_a_folder_that_needs_no_cargo() {
    for i in each("install-place") {
        i.release(OURS);
        let r = i.run(&["--version", OURS, "--no-claude"], &nothing);
        assert_eq!((r.code, r.calls.len()), (0, 2), "{}", r.said);
        let at = match i.script {
            Script::Ps1 => "home/local/Programs/ordo/bin/ordo.exe",
            Script::Sh => "home/.local/bin/ordo",
        };
        assert!(i.f.root.join(at).is_file(), "{}", r.said);
    }
}

#[test]
fn a_release_that_is_not_right_changes_nothing() {
    for i in each("install-wrong") {
        write(&i.binary(), "the old one");
        let refused = |version: &str, why: &str, more: &dyn Fn(&mut Command)| {
            let r = i.install_release(version, more);
            assert_eq!(r.code, 1, "{why}: {}", r.said);
            assert!(r.said.contains(why), "{why}: {}", r.said);
            assert!(
                r.said.contains("nothing was installed or changed"),
                "{}",
                r.said
            );
            assert!(
                !r.calls.iter().any(|c| c.starts_with("claude")),
                "{:?}",
                r.calls
            );
            let there = std::fs::read_to_string(i.binary()).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(there, "the old one", "{why}");
            i.clean(&r.said);
        };
        refused(OURS, "the download of ", &nothing);
        // The binary says OURS, whatever its release is called.
        i.release("9.9.9");
        refused("9.9.9", "expected 'ordo 9.9.9'", &nothing);

        i.release(OURS);
        let archive = i.archive(OURS);
        let sums = i.f.root.join("release/SHA256SUMS");
        let right = std::fs::read_to_string(&sums).unwrap_or_else(|e| panic!("{e}"));
        let line = right.lines().next().unwrap_or_default();
        for file in ["zip", "tar.gz", "SHA256SUMS"]
            .iter()
            .filter(|e| **e == "SHA256SUMS" || archive.ends_with(**e))
        {
            refused(OURS, "the download of ", &|c| {
                c.env("STUB_CURL", file);
            });
        }
        let wrong = "0".repeat(64);
        for (text, why) in [
            (
                format!("{wrong}  {archive}\n"),
                "does not have the checksum",
            ),
            (String::new(), "has 0 lines"),
            (format!("{wrong}  x-{archive}\n"), "has 0 lines"),
            (format!("{line}\n{line}\n"), "has 2 lines"),
            (format!("{line}\n{wrong} *{archive}\n"), "has 2 lines"),
        ] {
            i.sums(&text);
            refused(OURS, why, &nothing);
        }
        std::fs::remove_file(&sums).unwrap_or_else(|e| panic!("{e}"));
        refused(OURS, "SHA256SUMS", &nothing);
        // The checksum is right, and the file is no archive.
        write(&i.f.root.join("release").join(&archive), "no archive");
        i.sums(&format!("{}  {archive}\n", sha256_hex(b"no archive")));
        refused(OURS, "cannot be unpacked", &nothing);
    }
}

#[test]
fn a_plugin_that_fails_leaves_the_release_and_names_the_commands() {
    for i in each("install-half") {
        i.release(OURS);
        for (fails, calls) in [("marketplace add", 4), ("plugin install", 5)] {
            let r = i.install_release(OURS, &|c| {
                c.env("STUB_CLAUDE", fails);
            });
            assert_eq!((r.code, r.calls.len()), (0, calls), "{fails}: {}", r.said);
            assert!(
                r.said.contains("the plugin is not registered"),
                "{}",
                r.said
            );
            let hand = format!(
                "claude plugin marketplace remove ordo; claude plugin marketplace add \
                 'Renseck/ordo#v{OURS}'; claude plugin install ordo@ordo"
            );
            assert!(r.said.contains(&hand), "{}", r.said);
            assert!(i.binary().is_file());
        }
    }
}

#[test]
fn another_ordo_that_comes_first_is_told_with_the_way_out() {
    for i in each("install-second") {
        i.release(OURS);
        let other = match i.script {
            Script::Ps1 => "stubs/ordo.exe",
            Script::Sh => "stubs/ordo",
        };
        write(&i.f.root.join(other), "#!/bin/sh\n");
        let r = i.install_release(OURS, &nothing);
        assert_eq!(r.code, 0, "{}", r.said);
        assert!(r.said.contains("comes before"), "{}", r.said);
        assert!(r.said.contains("puts the new one first"), "{}", r.said);
    }
}

#[test]
fn install_sh_has_a_release_for_one_kind_of_machine() {
    for i in each("install-machine") {
        if i.script != Script::Sh {
            continue;
        }
        let r = i.install_release(OURS, &|c| {
            c.env("STUB_MACHINE", "aarch64");
        });
        assert_eq!((r.code, r.calls.len()), (1, 0), "{}", r.said);
        assert!(r.said.contains("Linux on x86_64 only"), "{}", r.said);
    }
}

/// Windows does not let a program be replaced while it runs.
#[cfg(windows)]
#[test]
fn an_ordo_that_runs_stays_and_the_message_says_what_to_close() {
    for i in each("install-busy") {
        if i.script != Script::Ps1 {
            continue;
        }
        i.release(OURS);
        write(&i.binary(), "");
        std::fs::copy(env!("CARGO_BIN_EXE_ordo"), i.binary()).unwrap_or_else(|e| panic!("{e}"));
        // It reads its input until that ends.
        let mut running = Command::new(i.binary())
            .args(["validate", "-"])
            .env("ORDO_STATE_DIR", i.f.root.join("state"))
            .current_dir(i.f.repo())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        let r = i.install_release(OURS, &nothing);
        let lived = running.try_wait().unwrap_or_else(|e| panic!("{e}"));
        assert!(lived.is_none(), "it ran all the time: {lived:?}");
        assert_eq!(r.code, 1, "{}", r.said);
        assert!(
            r.said.contains("Close every ordo that is running"),
            "{}",
            r.said
        );
        assert!(
            !r.calls.iter().any(|c| c.starts_with("claude")),
            "{:?}",
            r.calls
        );
        i.clean(&r.said);
        drop(running.stdin.take());
        let _ = running.wait();
        let r = i.install_release(OURS, &nothing);
        assert_eq!(r.code, 0, "{}", r.said);
    }
}
