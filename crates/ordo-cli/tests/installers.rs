//! scripts/install.ps1 and scripts/install.sh (spec 15.6), with stubs for cargo and claude, and
//! temporary folders for everything that they write. install.ps1 runs on Windows, install.sh on
//! both systems.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Fixture, code, err, out};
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
        for (name, text) in match script {
            Script::Ps1 => [("cargo.ps1", CARGO_PS1), ("claude.ps1", CLAUDE_PS1)],
            Script::Sh => [("cargo", CARGO_SH), ("claude", CLAUDE_SH)],
        } {
            write(&f.root.join("stubs").join(name), text);
        }
        std::fs::create_dir_all(f.root.join("home")).unwrap_or_else(|e| panic!("{e}"));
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
                .env("PATH", format!("{};{system}\\System32", stubs.display()));
            }
            // On Windows the shell's own tools are on no PATH of the system.
            Script::Sh => {
                let path = "cd \"$1\" && PATH=$PWD:/usr/bin:/bin && export PATH && shift && exec sh \"$@\"";
                c.args(["-c", path, "sh", &slashes(&stubs)]);
                c.arg(slashes(&scripts.join("install.sh")));
            }
        }
        c.current_dir(&self.f.root)
            .env("STUB_LOG", self.f.root.join("calls"))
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
fn it_builds_only_when_asked_and_by_default_into_cargos_own_folder() {
    for i in each("install-default") {
        for options in [&[][..], &["--no-claude"]] {
            let r = i.run(options, &nothing);
            assert_eq!((r.code, r.calls.len()), (1, 0), "{}", r.said);
            assert!(r.said.contains("there is no release yet"), "{}", r.said);
        }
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
