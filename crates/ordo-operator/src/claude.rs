//! What `ordo doctor` says of Claude Code (spec 14.4, D164). It reads settings files and prints
//! of them only which expected rules they have. It writes nothing, and it does not work out
//! whether another rule covers one: that would be a second copy of Claude Code's matching.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ordo_model::ProjectConfig;
use ordo_model::claude::{
    ClaudeFacts, Commands, ExpectedRule, ExpectedRules, FileState, NoRule, PluginFacts,
    PluginState, RuleList, RuleState, SettingsFile, SettingsScope,
};
use serde_json::Value;

/// The tools that run a shell command. A rule for one does not cover the other.
const SHELLS: [&str; 2] = ["Bash", "PowerShell"];

/// The folder of Claude Code's settings: `CLAUDE_CONFIG_DIR`, else `.claude` in the home
/// directory.
pub fn config_dir(var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(dir) = var("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    Some(PathBuf::from(var(home)?).join(".claude"))
}

/// Why nothing below Claude Code's folder is known.
const NO_DIR: &str = "neither CLAUDE_CONFIG_DIR nor the home directory is set";

/// What the rules are made from and compared with.
pub struct Asked<'a> {
    /// This ordo's version.
    pub version: &'a str,
    /// The commands of the command line.
    pub commands: &'a Commands,
    /// Claude Code's folder.
    pub config_dir: Option<&'a Path>,
    /// The state dir's root as resolved.
    pub state_dir: Option<&'a Path>,
    /// The project's root and config.
    pub project: Option<(&'a Path, &'a ProjectConfig)>,
}

/// doctor's field `claude`.
pub fn facts(asked: &Asked) -> ClaudeFacts {
    let user = asked.config_dir.map(|d| d.join("settings.json"));
    let mut files = vec![read(SettingsScope::User, user.as_deref())];
    if let Some((root, _)) = asked.project {
        let dir = root.join(".claude");
        for (scope, name) in [
            (SettingsScope::Project, "settings.json"),
            (SettingsScope::ProjectLocal, "settings.local.json"),
        ] {
            files.push(read(scope, Some(&dir.join(name))));
        }
    }
    let mut rules = expected(asked);
    // Only the user settings guard every project, so only they count for the first group.
    let (user, _) = files.split_at(1);
    for rule in &mut rules.user {
        rule.found_in = found(rule, &files);
        rule.state = state(rule, user);
        if rule.state == RuleState::Missing && !rule.found_in.is_empty() {
            rule.misplaced = Some("it is only in the settings of this project".to_owned());
        }
    }
    for rule in &mut rules.project {
        rule.found_in = found(rule, &files);
        rule.state = state(rule, &files);
        if rule.found_in.contains(&SettingsScope::User) {
            let why = "it is in the user settings, where it blocks this program in every project";
            rule.misplaced = Some(why.to_owned());
        }
    }
    ClaudeFacts {
        settings: files.into_iter().map(|f| f.told).collect(),
        rules,
        plugin: plugin(asked.config_dir, asked.version),
        sandbox: sandbox().to_owned(),
        not_seen: "managed settings, --settings, and a rule that says the same in other words"
            .to_owned(),
    }
}

fn expected(asked: &Asked) -> ExpectedRules {
    let mut out = ExpectedRules::default();
    let of = |c: &str| format!("command {c}");
    for c in &asked.commands.interactive {
        shell(&mut out.user, RuleList::Deny, &format!("ordo {c}"), &of(c));
    }
    match asked.state_dir.map(absolute) {
        None => out.none.push(NoRule {
            of: "state dir".to_owned(),
            why: "it is not known".to_owned(),
        }),
        Some(Err(why)) => out.none.push(NoRule {
            of: "state dir".to_owned(),
            why,
        }),
        Some(Ok(dir)) => {
            for tool in ["Read", "Edit"] {
                let text = format!("{tool}({dir}/**)");
                out.user.push(rule(RuleList::Deny, text, "state dir"));
            }
        }
    }
    for c in &asked.commands.safe {
        shell(&mut out.user, RuleList::Allow, &format!("ordo {c}"), &of(c));
    }
    if let Some((_, config)) = asked.project {
        routed(&mut out, config);
    }
    out
}

/// The routed executors' programs; executors with the same one share its rules.
fn routed(out: &mut ExpectedRules, config: &ProjectConfig) {
    let mut programs: Vec<(String, Vec<&str>)> = Vec::new();
    for (name, e) in config.executors.iter().filter(|(_, e)| e.routed) {
        let program = match program(&e.program) {
            Ok(program) => program,
            Err(why) => {
                let of = format!("executor {name}");
                out.none.push(NoRule { of, why });
                continue;
            }
        };
        match programs.iter_mut().find(|(p, _)| *p == program) {
            Some((_, names)) => names.push(name),
            None => programs.push((program, vec![name])),
        }
    }
    for (program, names) in programs {
        let of = format!("executor {}", names.join(", "));
        shell(&mut out.project, RuleList::Deny, &program, &of);
    }
}

fn rule(list: RuleList, rule: String, of: &str) -> ExpectedRule {
    ExpectedRule {
        list,
        rule,
        of: of.to_owned(),
        state: RuleState::NotKnown,
        found_in: Vec::new(),
        misplaced: None,
    }
}

/// `<command>` for both shell tools; the form with ` *` also matches it without arguments.
fn shell(out: &mut Vec<ExpectedRule>, list: RuleList, command: &str, of: &str) {
    for tool in SHELLS {
        out.push(rule(list, format!("{tool}({command} *)"), of));
    }
}

/// The name that a shell calls `program` by, when a rule can hold it literally.
fn program(program: &str) -> Result<String, String> {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let stem = name
        .len()
        .checked_sub(4)
        .and_then(|at| name.split_at_checked(at));
    let name = match stem {
        Some((stem, ext)) if ext.eq_ignore_ascii_case(".exe") => stem,
        _ => name,
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
    if name.is_empty() || !name.chars().all(plain) {
        return Err("its program's name has a character that means something in a rule".to_owned());
    }
    Ok(name.to_owned())
}

/// `dir` as an absolute path in a rule (V15): `//c/Users/...` for a drive, `//home/...` else.
fn absolute(dir: &Path) -> Result<String, String> {
    let text = dir.to_str().ok_or("its path is not Unicode")?;
    let path = if cfg!(windows) {
        windows(text)?
    } else {
        text.strip_prefix('/')
            .ok_or("its path is not absolute")?
            .to_owned()
    };
    let path = path.trim_end_matches('/');
    let special = |c: char| "*?[]{}()!#\\\"".contains(c) || c.is_control();
    if path.contains(special) {
        return Err("its path has a character that means something in a rule".to_owned());
    }
    if path.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return Err("its path is not written out".to_owned());
    }
    Ok(format!("//{path}"))
}

/// `C:\a\b` as `c/a/b`.
fn windows(text: &str) -> Result<String, String> {
    let text = text.replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    if text.starts_with("//") || text.starts_with("UNC/") {
        return Err(
            "it is on the network, and the form of a rule for that is not known".to_owned(),
        );
    }
    let (drive, rest) = text.split_once(":/").ok_or("its path is not absolute")?;
    if rest.trim_matches('/').is_empty() {
        return Err("it is a whole drive".to_owned());
    }
    let mut letters = drive.chars();
    match (letters.next(), letters.next()) {
        (Some(d), None) if d.is_ascii_alphabetic() => {
            Ok(format!("{}/{rest}", d.to_ascii_lowercase()))
        }
        _ => Err("its path is not absolute".to_owned()),
    }
}

/// A settings file with its two lists.
struct Settings {
    told: SettingsFile,
    deny: Vec<String>,
    allow: Vec<String>,
}

fn read(scope: SettingsScope, path: Option<&Path>) -> Settings {
    let mut out = Settings {
        told: SettingsFile {
            scope,
            path: path.map(|p| p.display().to_string()),
            state: FileState::Read,
            why: None,
        },
        deny: Vec::new(),
        allow: Vec::new(),
    };
    let Some(path) = path else {
        out.told.state = FileState::NotKnown;
        out.told.why = Some(NO_DIR.to_owned());
        return out;
    };
    match json_file(path).and_then(|json| json.map(|j| lists(&j)).transpose()) {
        Ok(Some((deny, allow))) => (out.deny, out.allow) = (deny, allow),
        Ok(None) => out.told.state = FileState::Absent,
        Err(why) => {
            out.told.state = FileState::NotKnown;
            out.told.why = Some(why);
        }
    }
    out
}

/// The JSON of a file; `None` when there is no such file. An error tells a position, never
/// what is in the file.
pub(crate) fn json_file(path: &Path) -> Result<Option<Value>, String> {
    let gone =
        |e: &std::io::Error| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
    match std::fs::metadata(path) {
        // A link to nowhere is there: what it was to hold is not known.
        Err(e) if gone(&e) && std::fs::symlink_metadata(path).is_err() => return Ok(None),
        Err(e) => return Err(format!("it cannot be read: {e}")),
        // A pipe could keep the reading waiting for ever.
        Ok(m) if !m.is_file() => return Err("it is not a file".to_owned()),
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(|e| format!("it cannot be read: {e}"))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("it is not JSON: line {} column {}", e.line(), e.column()))
}

/// `permissions.deny` and `permissions.allow`; one that is not there is empty.
fn lists(json: &Value) -> Result<(Vec<String>, Vec<String>), String> {
    let top = json.as_object().ok_or("its top level is no object")?;
    let Some(permissions) = top.get("permissions") else {
        return Ok((Vec::new(), Vec::new()));
    };
    let permissions = permissions.as_object().ok_or("permissions is no object")?;
    let list = |name: &str| {
        let Some(all) = permissions.get(name) else {
            return Ok(Vec::new());
        };
        let texts = all.as_array().map(|a| a.iter().map(Value::as_str));
        let texts: Option<Vec<_>> = texts.and_then(Iterator::collect);
        let texts = texts.ok_or_else(|| format!("permissions.{name} is no list of texts"))?;
        Ok::<_, String>(texts.into_iter().map(str::to_owned).collect())
    };
    Ok((list("deny")?, list("allow")?))
}

/// The files that have the rule.
fn found(rule: &ExpectedRule, files: &[Settings]) -> Vec<SettingsScope> {
    let has = |f: &&Settings| match rule.list {
        RuleList::Deny => f.deny.contains(&rule.rule),
        RuleList::Allow => f.allow.contains(&rule.rule),
    };
    files.iter().filter(has).map(|f| f.told.scope).collect()
}

/// Whether one of `files`, those that count for the rule, has it.
fn state(rule: &ExpectedRule, files: &[Settings]) -> RuleState {
    let not_known = files.iter().any(|f| f.told.state == FileState::NotKnown);
    match (found(rule, files).is_empty(), not_known) {
        (false, _) => RuleState::There,
        (true, true) => RuleState::NotKnown,
        (true, false) => RuleState::Missing,
    }
}

/// The plugin as Claude Code lists it: `<name>@<marketplace>`.
const PLUGIN: &str = "ordo@ordo";

/// Whether Claude Code's list of plugins has ordo's, and in which versions (V51).
fn plugin(config_dir: Option<&Path>, version: &str) -> PluginFacts {
    let path = config_dir.map(|d| d.join("plugins").join("installed_plugins.json"));
    let mut out = PluginFacts {
        list: path.as_ref().map(|p| p.display().to_string()),
        state: PluginState::NotKnown,
        versions: Vec::new(),
        same_version: None,
        why: None,
    };
    let Some(path) = path else {
        out.why = Some(NO_DIR.to_owned());
        return out;
    };
    match json_file(&path).and_then(|json| json.map_or(Ok(Vec::new()), |j| versions(&j))) {
        Ok(versions) if versions.is_empty() => out.state = PluginState::NotInstalled,
        Ok(versions) => {
            out.state = PluginState::Installed;
            out.same_version = Some(versions.iter().all(|v| v == version));
            out.versions = versions;
        }
        Err(why) => out.why = Some(why),
    }
    out
}

/// The versions of ordo's plugin in the list: one per installation, none when it is not there.
/// Two forms are known: `{"version": 2, "plugins": {<id>: [{"version": ..}, ..]}}`, and before
/// it a single object per id, with or without `plugins` around them.
fn versions(json: &Value) -> Result<Vec<String>, String> {
    let other =
        |what: &str| format!("Claude Code's list of plugins has a form that is not known: {what}");
    let top = json
        .as_object()
        .ok_or_else(|| other("its top level is no object"))?;
    if let Some(v) = top.get("version")
        && !matches!(v.as_u64(), Some(1 | 2))
    {
        return Err(other("its version is neither 1 nor 2"));
    }
    let plugins = match top.get("plugins") {
        Some(p) => p.as_object().ok_or_else(|| other("plugins is no object"))?,
        None if top.contains_key("version") => return Err(other("it has no plugins")),
        None => top,
    };
    let Some(ours) = plugins.get(PLUGIN) else {
        // Entries of another form say nothing about ours either.
        let known = plugins.values().all(|p| p.is_array() || p.is_object());
        return if known {
            Ok(Vec::new())
        } else {
            Err(other("an entry is no list"))
        };
    };
    let one = std::slice::from_ref(ours);
    let all = ours.as_array().map_or(one, Vec::as_slice);
    if all.is_empty() {
        return Err(other("the entry of ordo is empty"));
    }
    let of = |p: &Value| p.get("version").and_then(Value::as_str).map(str::to_owned);
    let versions: Option<Vec<String>> = all.iter().map(of).collect();
    versions.ok_or_else(|| other("the entry of ordo has no version"))
}

fn sandbox() -> &'static str {
    if cfg!(windows) {
        "none: Claude Code has no sandbox on native Windows"
    } else {
        "not looked at"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_dir_has_the_absolute_form_of_a_rule_or_none() {
        let known: &[(&str, &str)] = if cfg!(windows) {
            &[
                (
                    r"C:\Users\u\AppData\Local\ordo",
                    "//c/Users/u/AppData/Local/ordo",
                ),
                (r"D:\with space\ordo\", "//d/with space/ordo"),
                ("e:/ordo", "//e/ordo"),
                (r"\\?\C:\ordo", "//c/ordo"),
            ]
        } else {
            &[
                ("/home/u/.local/state/ordo", "//home/u/.local/state/ordo"),
                ("/mnt/c/with space/ordo/", "//mnt/c/with space/ordo"),
            ]
        };
        for (dir, rule) in known {
            assert_eq!(absolute(Path::new(dir)).as_deref(), Ok(*rule), "{dir}");
        }
        let none: &[&str] = if cfg!(windows) {
            &[
                r"\\server\share\ordo",
                r"\\?\UNC\server\share",
                r"ordo\state",
                r"\ordo",
                "C:ordo",
                r"C:\a (x86)\ordo",
                r"C:\a[1]\ordo",
                r"C:\a\..\ordo",
                r"C:\",
            ]
        } else {
            &[
                "ordo/state",
                "/a*/ordo",
                "/a (b)/ordo",
                r"/a\b",
                "/a/../b",
                "/",
            ]
        };
        for dir in none {
            assert!(absolute(Path::new(dir)).is_err(), "{dir}");
        }
    }

    #[test]
    fn a_program_is_named_as_a_shell_calls_it_or_not_at_all() {
        for (given, name) in [
            ("ssh", "ssh"),
            ("ssh.exe", "ssh"),
            (r"C:\Windows\System32\OpenSSH\SSH.EXE", "SSH"),
            ("/usr/bin/ssh", "ssh"),
            ("run-it.cmd", "run-it.cmd"),
        ] {
            assert_eq!(program(given).as_deref(), Ok(name), "{given}");
        }
        for given in ["", "/usr/bin/", "my tool.exe", "a*", "a(b)", "é.exe", "é"] {
            assert!(program(given).is_err(), "{given}");
        }
    }

    #[test]
    fn a_settings_file_of_another_form_is_not_known_and_never_empty() {
        let json = |t: &str| serde_json::from_str::<Value>(t).unwrap_or_else(|e| panic!("{e}"));
        let none = Ok((Vec::new(), Vec::new()));
        for empty in [
            "{}",
            r#"{"permissions":{}}"#,
            r#"{"permissions":{"deny":[]}}"#,
        ] {
            assert_eq!(lists(&json(empty)), none, "{empty}");
        }
        for other in [
            "[]",
            "null",
            r#""deny""#,
            r#"{"permissions":[]}"#,
            r#"{"permissions":null}"#,
            r#"{"permissions":{"deny":"Bash(ordo approve *)"}}"#,
            r#"{"permissions":{"deny":null}}"#,
            r#"{"permissions":{"deny":["a",1]}}"#,
            r#"{"permissions":{"deny":[],"allow":{}}}"#,
        ] {
            assert!(lists(&json(other)).is_err(), "{other}");
        }
    }

    #[test]
    fn a_list_of_plugins_of_another_form_is_not_known_and_never_not_installed() {
        let json = |t: &str| serde_json::from_str::<Value>(t).unwrap_or_else(|e| panic!("{e}"));
        for (text, all) in [
            (
                r#"{"version":2,"plugins":{"ordo@ordo":[{"version":"0.1.0"}]}}"#,
                vec!["0.1.0"],
            ),
            (
                r#"{"version":2,"plugins":{"ordo@ordo":[{"version":"1.0.0"},{"version":"2.0.0"}]}}"#,
                vec!["1.0.0", "2.0.0"],
            ),
            (
                r#"{"version":1,"plugins":{"ordo@ordo":{"version":"0.1.0"}}}"#,
                vec!["0.1.0"],
            ),
            (r#"{"ordo@ordo":{"version":"0.1.0"}}"#, vec!["0.1.0"]),
            (r#"{"version":2,"plugins":{}}"#, vec![]),
            (r#"{"version":2,"plugins":{"a@b":[]}}"#, vec![]),
            ("{}", vec![]),
        ] {
            let all: Vec<String> = all.into_iter().map(str::to_owned).collect();
            assert_eq!(versions(&json(text)), Ok(all), "{text}");
        }
        for text in [
            "[]",
            "null",
            r#"{"version":3,"plugins":{"ordo@ordo":[{"version":"0.1.0"}]}}"#,
            r#"{"version":"2","plugins":{}}"#,
            r#"{"version":2}"#,
            r#"{"version":2,"plugins":[]}"#,
            r#"{"version":2,"plugins":{"ordo@ordo":[]}}"#,
            r#"{"version":2,"plugins":{"ordo@ordo":[{}]}}"#,
            r#"{"version":2,"plugins":{"ordo@ordo":"0.1.0"}}"#,
            r#"{"installed":["ordo@ordo"],"count":1}"#,
        ] {
            assert!(versions(&json(text)).is_err(), "{text}");
        }
    }
}
