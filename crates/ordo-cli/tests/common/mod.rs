//! A temporary project and state dir, and the `ordo` binary run against them. The environment is
//! set on the child only; the user's config and state dir are never read or written.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A project with one stdin executor (`sh`) and one file hand-off executor (`box`).
pub const PROJECT: &str = r#"schema = 1
id = "example"
name = "Example"

[executors.sh]
program = "sh"
args = ["-s"]
handoff = "stdin"
dialect = "sh"
os = "OS"
target = "local"
routed = false

[executors.box]
program = "sh"
args = ["{script}"]
handoff = "file"
dialect = "sh"
os = "OS"
target = "local"
routed = false
[executors.box.file]
dir = "HANDOFF"
console_dir = "HANDOFF"
ext = ".sh"

[resources]
allowed = ["host:*"]

[policy.definitions]
dirty = "refuse"
[policy.adhoc]
dirty = "flag"
[policy.approval]
max_lines = 40
[[policy.lint]]
pattern = '\|\|\s*true'
severity = "warn"
message = "'|| true' hides failures"
[[policy.forbid]]
pattern = 'sops\s+-d'
reason = "no decryption in ordo"
[policy.release]
default = "required"
"#;

/// The fixture.
pub struct Fixture {
    /// Everything lives under here.
    pub root: PathBuf,
}

impl Fixture {
    /// A fresh project at `<root>/repo` with `PROJECT`, a state dir at `<root>/state`.
    pub fn new(tag: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("ordo-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ordo = root.join("repo").join(".ordo");
        std::fs::create_dir_all(&ordo).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("config")).unwrap_or_else(|e| panic!("{e}"));
        let os = if cfg!(windows) { "windows" } else { "linux" };
        let handoff = root.join("handoff").to_string_lossy().replace('\\', "/");
        let text = PROJECT.replace("OS", os).replace("HANDOFF", &handoff);
        std::fs::write(ordo.join("project.toml"), text).unwrap_or_else(|e| panic!("{e}"));
        Fixture { root }
    }

    /// The definitions tree.
    pub fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// The project's state dir.
    pub fn project_state(&self) -> PathBuf {
        self.root.join("state").join("projects").join("example")
    }

    /// The command, with the state dir and user config redirected.
    pub fn ordo(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ordo"));
        c.args(args)
            .current_dir(self.repo())
            .env("ORDO_STATE_DIR", self.root.join("state"))
            .env("APPDATA", self.root.join("config"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env_remove("CLAUDECODE");
        c
    }

    /// Runs `ordo <args>` with `input` on stdin.
    pub fn run(&self, args: &[&str], input: &str) -> Output {
        let mut c = self.ordo(args);
        c.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap_or_else(|e| panic!("{e}"));
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(input.as_bytes());
        }
        child.wait_with_output().unwrap_or_else(|e| panic!("{e}"))
    }

    /// Writes a file under the root and returns its path.
    pub fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.root.join(name);
        std::fs::write(&p, text).unwrap_or_else(|e| panic!("{e}"));
        p
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The exit code.
pub fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

/// stdout as text.
pub fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// stderr as text.
pub fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Whether `p` exists.
pub fn exists(p: &Path) -> bool {
    p.exists()
}
