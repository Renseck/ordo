//! doctor on Claude Code (spec 14.4, D164): the rules it expects, by the settings file they
//! belong in, and what the settings files have. The files are the fixture's own.

mod common;

use std::path::PathBuf;

use common::{Fixture, code, err, out};
use serde_json::Value;

const INTERACTIVE: [&str; 8] = [
    "approve", "start", "refresh", "release", "cancel", "prune", "console", "dismiss",
];

fn doctor(f: &Fixture) -> Value {
    let o = f.run(&["doctor", "--json"], "");
    assert_eq!(code(&o), 0, "{}", err(&o));
    let v: Value = serde_json::from_str(&out(&o)).unwrap_or_else(|e| panic!("{e}"));
    v["claude"].clone()
}

/// Writes one of the settings files.
fn settings(f: &Fixture, scope: &str, text: &str) -> PathBuf {
    let path = match scope {
        "user" => f.claude_dir().join("settings.json"),
        "project" => f.repo().join(".claude/settings.json"),
        _ => f.repo().join(".claude/settings.local.json"),
    };
    let dir = path.parent().unwrap_or_else(|| panic!("{path:?}"));
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    path
}

fn rule<'a>(claude: &'a Value, group: &str, text: &str) -> &'a Value {
    let all = claude["rules"][group].as_array();
    let found = all.and_then(|a| a.iter().find(|r| r["rule"] == text));
    found.unwrap_or_else(|| panic!("no {text} in {group}: {claude:#}"))
}

/// A project that routes `ssh` through two executors.
fn routed(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let one = |name: &str, program: &str| {
        format!(
            "[executors.{name}]\nprogram = '{program}'\nargs = []\nhandoff = \"stdin\"\n\
             dialect = \"bash\"\nos = \"{os}\"\ntarget = \"remote\"\nrouted = true\n\n"
        )
    };
    let more = one("host", "ssh") + &one("db", "/usr/bin/ssh") + &one("odd", "my tool");
    f.edit_project("[resources]\n", &format!("{more}[resources]\n"));
    f
}

#[test]
fn every_command_has_its_rules_for_both_shells() {
    let f = Fixture::new("claude-rules");
    let c = doctor(&f);
    for command in INTERACTIVE {
        for tool in ["Bash", "PowerShell"] {
            let r = rule(&c, "user", &format!("{tool}(ordo {command} *)"));
            assert_eq!(r["list"], "deny");
            assert_eq!(r["state"], "missing");
        }
    }
    let r = rule(&c, "user", "Bash(ordo submit *)");
    assert_eq!(r["list"], "allow");
    let all = c["rules"]["user"].as_array().cloned().unwrap_or_default();
    assert!(!all.iter().any(|r| r["rule"] == "Bash(ordo *)"), "{c:#}");
    let denied = |r: &&Value| r["list"] == "deny" && r["for"] != "state dir";
    assert_eq!(all.iter().filter(denied).count(), 2 * INTERACTIVE.len());
    for tool in ["Read", "Edit"] {
        let of = |r: &&Value| r["rule"].as_str().is_some_and(|t| t.starts_with(tool));
        let r = all.iter().find(of).unwrap_or_else(|| panic!("{c:#}"));
        let text = r["rule"].as_str().unwrap_or_default();
        assert!(text.starts_with(&format!("{tool}(//")), "{text}");
        assert!(text.ends_with("/state/**)"), "{text}");
    }
    assert_eq!(c["rules"]["project"].as_array().map(Vec::len), Some(0));
    assert!(!f.claude_dir().exists() && !f.repo().join(".claude").exists());
}

#[test]
fn a_routed_program_belongs_in_the_settings_of_its_project_only() {
    let f = routed("claude-routed");
    let c = doctor(&f);
    let r = rule(&c, "project", "Bash(ssh *)");
    assert_eq!(
        (&r["for"], &r["state"]),
        (&"executor db, host".into(), &"missing".into())
    );
    assert_eq!(c["rules"]["none"][0]["for"], "executor odd", "{c:#}");
    let user = c["rules"]["user"].as_array().cloned().unwrap_or_default();
    assert!(!user.iter().any(|r| r["rule"] == "Bash(ssh *)"));

    settings(&f, "user", r#"{"permissions":{"deny":["Bash(ssh *)"]}}"#);
    settings(
        &f,
        "local",
        r#"{"permissions":{"deny":["PowerShell(ssh *)"]}}"#,
    );
    let c = doctor(&f);
    let r = rule(&c, "project", "Bash(ssh *)");
    assert_eq!(r["found_in"], serde_json::json!(["user"]));
    let why = r["misplaced"].as_str().unwrap_or_default();
    assert!(why.contains("every project"), "{r}");
    let r = rule(&c, "project", "PowerShell(ssh *)");
    assert_eq!(r["found_in"], serde_json::json!(["project-local"]));
    assert!(r["misplaced"].is_null() && r["state"] == "there", "{r}");
    let text = out(&f.run(&["doctor"], ""));
    assert!(
        text.contains("WARNING: Bash(ssh *): it is in the user settings"),
        "{text}"
    );
    assert!(
        text.contains("for the settings of this project only"),
        "{text}"
    );
}

#[test]
fn a_rule_counts_only_with_its_exact_text_in_its_own_list() {
    let f = Fixture::new("claude-exact");
    settings(
        &f,
        "user",
        r#"{"permissions":{"deny":["Bash(ordo approve *)","Bash(ordo start:*)"],
            "allow":["Bash(ordo release *)","Bash(ordo wait *)"]}}"#,
    );
    let c = doctor(&f);
    let state = |text: &str| rule(&c, "user", text)["state"].clone();
    assert_eq!(state("Bash(ordo approve *)"), "there");
    assert_eq!(state("Bash(ordo wait *)"), "there");
    assert_eq!(state("PowerShell(ordo approve *)"), "missing");
    assert_eq!(state("Bash(ordo start *)"), "missing");
    assert_eq!(state("Bash(ordo release *)"), "missing");
}

#[test]
fn a_file_that_cannot_be_used_makes_a_rule_not_known_never_there_or_missing() {
    let f = routed("claude-unknown");
    let there = r#"{"permissions":{"deny":["Bash(ordo approve *)"]}}"#;
    let user = settings(&f, "user", there);
    settings(&f, "local", r#"{"permissions":{"deny":["Bash(ssh *)"]}}"#);
    for bad in [
        "",
        "{",
        "// hush-1\n{}",
        "[]",
        r#"{"permissions":{"deny":"hush-1"}}"#,
    ] {
        settings(&f, "project", bad);
        let c = doctor(&f);
        let file = &c["settings"][1];
        assert_eq!(file["state"], "not-known", "{bad:?}: {file}");
        assert!(file["why"].is_string(), "{file}");
        // What another file has is there all the same.
        assert_eq!(rule(&c, "project", "Bash(ssh *)")["state"], "there");
        let r = rule(&c, "project", "PowerShell(ssh *)");
        assert_eq!(r["state"], "not-known");
        // The project's files do not count for the rules of the user settings.
        assert_eq!(rule(&c, "user", "Bash(ordo approve *)")["state"], "there");
        assert_eq!(rule(&c, "user", "Bash(ordo start *)")["state"], "missing");
        assert!(!c.to_string().contains("hush-1"), "{c}");
        let text = out(&f.run(&["doctor"], ""));
        assert!(
            text.contains("NOT KNOWN: ") && !text.contains("hush-1"),
            "{text}"
        );
        let warning = "WARNING: whether 1 deny rules are there is not known";
        assert!(text.contains(warning), "{text}");
    }
    settings(&f, "project", "{}");
    // A folder where the file should be cannot be read either.
    std::fs::remove_file(&user).unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir(&user).unwrap_or_else(|e| panic!("{e}"));
    let c = doctor(&f);
    assert_eq!(c["settings"][0]["state"], "not-known", "{c:#}");
    assert_eq!(
        rule(&c, "user", "Bash(ordo approve *)")["state"],
        "not-known"
    );
}

#[test]
fn nothing_of_a_settings_file_is_told_but_the_expected_rules_and_nothing_is_written() {
    let f = Fixture::new("claude-quiet");
    let text = r#"{"env":{"TOKEN":"hush-1"},"permissions":{"deny":["Bash(hush-2 *)"]}}"#;
    let path = settings(&f, "user", text);
    let all = out(&f.run(&["doctor"], "")) + &out(&f.run(&["doctor", "--json"], ""));
    assert!(!all.contains("hush-"), "{all}");
    let now = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(now, text);
}

#[test]
fn the_lines_to_copy_are_a_json_list_and_missing_rules_do_not_change_the_exit_code() {
    let f = Fixture::new("claude-copy");
    let o = f.run(&["doctor"], "");
    assert_eq!(code(&o), 0);
    let text = out(&o);
    let title = "for the user settings, permissions.deny, missing (18):\n";
    let (_, after) = text.split_once(title).unwrap_or_else(|| panic!("{text}"));
    let list: Vec<&str> = after.lines().take(18).collect();
    let list: Vec<String> = serde_json::from_str(&format!("[{}]", list.join("\n")))
        .unwrap_or_else(|e| panic!("{e}: {list:?}"));
    assert!(list.contains(&"Bash(ordo approve *)".to_owned()));
    assert!(
        text.contains("WARNING: 18 deny rules are missing"),
        "{text}"
    );
    settings(
        &f,
        "user",
        &serde_json::json!({"permissions": {"deny": list}}).to_string(),
    );
    let text = out(&f.run(&["doctor"], ""));
    assert!(!text.contains("deny rules are missing"), "{text}");
    assert!(text.contains("permissions.deny, there (18)\n"), "{text}");
}

/// The lines of doctor on the rules (D189): one for a group that is there, and what is to be done in full.
#[test]
fn rules_that_are_there_are_one_line_and_the_others_are_written_out() {
    let f = routed("claude-short");
    let c = doctor(&f);
    let of = |group: &str, list: &str| -> Vec<String> {
        let all = c["rules"][group].as_array().cloned().unwrap_or_default();
        let of = all.iter().filter(|r| r["list"] == list);
        of.filter_map(|r| r["rule"].as_str().map(str::to_owned))
            .collect()
    };
    let (deny, allow) = (of("user", "deny"), of("user", "allow"));
    let write = |deny: &[String]| {
        let text = serde_json::json!({"permissions": {"deny": deny, "allow": allow}});
        settings(&f, "user", &text.to_string());
    };
    let rules = |text: &str| -> Vec<String> {
        let all = text.lines().map(str::trim);
        let rule = |l: &&str| l.starts_with("\"") && l.contains('(');
        all.filter(rule).map(str::to_owned).collect()
    };
    let project = serde_json::json!({"permissions": {"deny": of("project", "deny")}});
    settings(&f, "local", &project.to_string());
    write(&deny);
    let text = out(&f.run(&["doctor"], ""));
    assert_eq!(rules(&text), Vec::<String>::new(), "{text}");
    for line in [
        format!(
            "  for the user settings, permissions.deny, there ({})",
            deny.len()
        ),
        format!(
            "  for the user settings, permissions.allow, there ({})",
            allow.len()
        ),
        "  for the settings of this project only, permissions.deny, there (2)".to_owned(),
    ] {
        assert_eq!(
            text.lines().filter(|l| **l == line).count(),
            1,
            "{line}:\n{text}"
        );
    }
    // The JSON has them all.
    let now = doctor(&f)["rules"]["user"].as_array().map(Vec::len);
    assert_eq!(now, Some(deny.len() + allow.len()));

    write(&deny[1..]);
    let text = out(&f.run(&["doctor"], ""));
    assert_eq!(rules(&text), [format!("\"{}\"", deny[0])], "{text}");
    assert!(text.contains("permissions.deny, missing (1):\n"), "{text}");
    assert!(text.contains(&format!("permissions.deny, there ({})\n", deny.len() - 1)));

    settings(&f, "user", "{");
    let text = out(&f.run(&["doctor"], ""));
    assert_eq!(rules(&text).len(), deny.len() + allow.len(), "{text}");
}

#[test]
fn without_a_project_only_the_user_settings_are_looked_at() {
    let f = Fixture::new("claude-alone");
    std::fs::remove_file(f.repo().join(".ordo/project.toml")).unwrap_or_else(|e| panic!("{e}"));
    let c = doctor(&f);
    assert_eq!(c["settings"].as_array().map(Vec::len), Some(1));
    assert_eq!(rule(&c, "user", "Bash(ordo approve *)")["state"], "missing");
}

#[test]
fn the_plugin_and_its_version_are_told_or_that_they_are_not_known() {
    let f = Fixture::new("claude-plugin");
    let version = env!("CARGO_PKG_VERSION");
    let text = |f: &Fixture| out(&f.run(&["doctor"], ""));
    assert_eq!(doctor(&f)["plugin"]["state"], "not-installed");

    let list = f.claude_dir().join("plugins/installed_plugins.json");
    let dir = f.claude_dir().join("plugins");
    std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    let write = |text: &str| std::fs::write(&list, text).unwrap_or_else(|e| panic!("{e}"));
    let of = |version: &str| {
        let entry = serde_json::json!([{"scope": "user", "version": version}]);
        serde_json::json!({"version": 2, "plugins": {"ordo@ordo": entry}}).to_string()
    };
    write(&of(version));
    let plugin = doctor(&f)["plugin"].clone();
    assert_eq!(
        (&plugin["state"], &plugin["same_version"]),
        (&"installed".into(), &true.into())
    );
    assert!(text(&f).contains(&format!("plugin: {version} is installed")));

    write(&of("99.0.0"));
    assert_eq!(doctor(&f)["plugin"]["same_version"], false);
    let told = text(&f);
    let warning = format!("WARNING: plugin: 99.0.0 is installed, and this ordo is {version}");
    assert!(told.contains(&warning), "{told}");

    for bad in ["", "[]", r#"{"version":3,"plugins":{}}"#] {
        write(bad);
        let plugin = doctor(&f)["plugin"].clone();
        assert_eq!(plugin["state"], "not-known", "{bad:?}: {plugin}");
        assert!(plugin["why"].is_string() && plugin["same_version"].is_null());
        assert!(text(&f).contains("plugin: NOT KNOWN: "));
    }
}

#[test]
fn the_sandbox_is_told_per_system() {
    let f = Fixture::new("claude-sandbox");
    let sandbox = doctor(&f)["sandbox"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if cfg!(windows) {
        assert!(sandbox.starts_with("none"), "{sandbox}");
    } else {
        assert_eq!(sandbox, "not looked at");
    }
}

#[test]
fn executors_tells_which_are_routed() {
    let f = routed("claude-executors");
    let v: Value = serde_json::from_str(&out(&f.run(&["executors", "--json"], "")))
        .unwrap_or_else(|e| panic!("{e}"));
    let all = v["executors"].as_array().cloned().unwrap_or_default();
    let routed = all.iter().filter(|e| e["routed"] == true);
    let names: Vec<_> = routed.filter_map(|e| e["name"].as_str()).collect();
    assert_eq!(names, ["db", "host", "odd"]);
    let text = out(&f.run(&["executors"], ""));
    assert_eq!(
        text.lines().filter(|l| l.contains(" routed")).count(),
        3,
        "{text}"
    );
}

/// Every other project has no guard then, so the rule is not "there".
#[test]
fn a_rule_for_the_user_settings_does_not_count_in_the_files_of_one_project() {
    let f = Fixture::new("claude-only-project");
    let both = r#"{"permissions":{"deny":["Bash(ordo approve *)"],"allow":["Bash(ordo wait *)"]}}"#;
    let rules = ["Bash(ordo approve *)", "Bash(ordo wait *)"];
    let only = "it is only in the settings of this project";
    for scope in ["project", "local"] {
        let path = settings(&f, scope, both);
        // No user settings, and then some without the rules.
        for user in [None, Some("{}")] {
            user.map(|text| settings(&f, "user", text));
            let c = doctor(&f);
            let text = out(&f.run(&["doctor"], ""));
            for r in rules {
                let found = rule(&c, "user", r);
                assert_eq!(
                    (&found["state"], &found["misplaced"]),
                    (&"missing".into(), &only.into())
                );
                assert_ne!(found["found_in"], serde_json::json!([]));
                assert!(text.contains(&format!("{r}: {only}")), "{text}");
            }
            assert!(
                text.contains("WARNING: 18 deny rules are missing"),
                "{text}"
            );
        }
        // The user settings are not known, so neither is the rule, wherever else it is.
        settings(&f, "user", "{");
        let c = doctor(&f);
        for r in rules {
            let found = rule(&c, "user", r);
            assert_eq!(found["state"], "not-known", "{found}");
            assert!(found["misplaced"].is_null(), "{found}");
        }
        assert!(!out(&f.run(&["doctor"], "")).contains(only));
        // Both have it.
        let user = settings(&f, "user", both);
        let c = doctor(&f);
        for r in rules {
            let found = rule(&c, "user", r);
            assert_eq!(found["state"], "there", "{found}");
            assert!(found["misplaced"].is_null(), "{found}");
        }
        for path in [path, user] {
            std::fs::remove_file(path).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// Runs the block of docs/cli.md that adds the rules, with `answer` at its question.
fn add_rules(f: &Fixture, answer: &str) -> Option<String> {
    use std::process::Stdio;
    let pwsh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Pwsh)?;
    let doc = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/cli.md");
    let doc = std::fs::read_to_string(doc).unwrap_or_else(|e| panic!("{e}"));
    let block = doc
        .split_once("```powershell\n")
        .and_then(|(_, t)| t.split_once("\n```"));
    let (block, _) = block.unwrap_or_else(|| panic!("docs/cli.md has no block"));
    let script = f.file("rules.ps1", block);
    // What the fixture gives to ordo itself, for the ordo that the block starts.
    let ordo = f.ordo(&[]);
    let mut path = vec![PathBuf::from(env!("CARGO_BIN_EXE_ordo"))];
    path[0].pop();
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut c = std::process::Command::new(pwsh);
    c.args(["-NoProfile", "-File"])
        .arg(script)
        .current_dir(f.repo());
    for (name, value) in ordo.get_envs() {
        match value {
            Some(value) => c.env(name, value),
            None => c.env_remove(name),
        };
    }
    c.env(
        "PATH",
        std::env::join_paths(path).unwrap_or_else(|e| panic!("{e}")),
    )
    .env("NO_COLOR", "1")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap_or_else(|e| panic!("{e}"));
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(format!("{answer}\n").as_bytes());
    }
    let o = child.wait_with_output().unwrap_or_else(|e| panic!("{e}"));
    Some(out(&o) + &err(&o))
}

#[test]
fn the_block_of_the_documentation_adds_what_is_missing_and_nothing_else() {
    let f = routed("claude-block");
    let mine = r#"{"model": "a+b", "since": "2026-12-28T10:00:00Z", "permissions": {"allow": ["Bash(ls *)"], "ask": []}}"#;
    let user = settings(&f, "user", mine);
    let local = f.repo().join(".claude/settings.local.json");
    let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p:?}: {e}"));

    let Some(said) = add_rules(&f, "no") else {
        return;
    };
    assert!(said.contains("Nothing was changed"), "{said}");
    assert!(said.contains("deny: Bash(ordo approve *)"), "{said}");
    assert!(read(&user) == mine && !local.exists(), "{said}");

    let said = add_rules(&f, "yes").unwrap_or_default();
    assert!(said.contains("Done: 0 rules are missing now"), "{said}");
    let c = doctor(&f);
    for group in ["user", "project"] {
        let all = c["rules"][group].as_array().cloned().unwrap_or_default();
        assert!(
            !all.is_empty() && all.iter().all(|r| r["state"] == "there"),
            "{all:#?}"
        );
        assert!(all.iter().all(|r| r["misplaced"].is_null()), "{all:#?}");
    }
    let text = read(&user);
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(v["model"], "a+b");
    assert_eq!(v["since"], "2026-12-28T10:00:00Z");
    assert_eq!(v["permissions"]["allow"][0], "Bash(ls *)");
    assert_eq!(v["permissions"]["ask"], serde_json::json!([]));
    assert!(text.contains("a+b"), "{text}");
    let dir = std::fs::read_dir(f.claude_dir()).unwrap_or_else(|e| panic!("{e}"));
    let kept = dir
        .filter_map(|e| e.ok())
        .find(|e| e.path().extension().is_some_and(|x| x == "bak"));
    assert_eq!(
        read(&kept.unwrap_or_else(|| panic!("no copy")).path()),
        mine
    );

    let said = add_rules(&f, "yes").unwrap_or_default();
    assert!(said.contains("Every rule is there"), "{said}");
    assert_eq!(read(&user), text);

    // A file that is no JSON is left alone, and so is everything else.
    settings(&f, "user", "{ // mine\n}");
    let said = add_rules(&f, "yes").unwrap_or_default();
    assert!(said.contains("cannot be read"), "{said}");
    assert_eq!(read(&user), "{ // mine\n}");
}
