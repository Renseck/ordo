//! `claude-plugin/rules.json`, compiled in: what the hooks say (spec 15.3, 15.5), so the text and
//! the binary have one version.

use ordo_model::claude::Commands;
use serde_json::Value;

const EMBEDDED: &str = include_str!("../../../../claude-plugin/rules.json");

/// The parts of the rules that ordo's two hooks use.
#[derive(Debug)]
pub(crate) struct Rules {
    context: Vec<String>,
    plan: Option<String>,
    planning: Vec<String>,
    nudge: Vec<String>,
    /// Lines of the kit's fixture, after the plan rule.
    #[cfg(feature = "conformance")]
    after: Vec<String>,
}

impl Rules {
    fn parse(text: &str) -> Result<Rules, String> {
        let bad = |what: &str| format!("the hook rules: {what}");
        let json: Value = serde_json::from_str(text).map_err(|e| bad(&e.to_string()))?;
        let list = |of: &Value| -> Option<Vec<String>> {
            let one = |v: &Value| v.as_str().map(str::to_owned);
            match of {
                Value::Null => Some(Vec::new()),
                _ => of.as_array()?.iter().map(one).collect(),
            }
        };
        let lines = |name: &str, of: &Value| {
            list(of).ok_or_else(|| bad(&format!("{name} is no list of lines")))
        };
        let rules = Rules {
            context: lines("contextLines", &json["contextLines"])?,
            plan: json["planRule"].as_str().map(str::to_owned),
            planning: lines("planningSkills", &json["planningSkills"])?,
            nudge: lines("skillNudge", &json["skillNudge"]["lines"])?,
            #[cfg(feature = "conformance")]
            after: Vec::new(),
        };
        let all = rules.context.iter().chain(&rules.plan);
        let mut all = all.chain(&rules.nudge);
        match all.find(|l| !plain(l)) {
            Some(line) => Err(bad(&format!("not plain ASCII without backticks: {line}"))),
            None => Ok(rules),
        }
    }

    /// The lines that a session starts with, for the ordo `version` with these commands.
    pub(crate) fn session(&self, version: &str, commands: &Commands) -> Vec<String> {
        let interactive = commands.interactive.join(", ");
        let fill = |l: &String| {
            l.replace("{version}", version)
                .replace("{interactive}", &interactive)
        };
        let lines = self.context.iter().map(fill).chain(self.plan.clone());
        #[cfg(feature = "conformance")]
        let lines = lines.chain(self.after.iter().map(fill));
        lines.collect()
    }

    /// Whether `skill` writes plans.
    pub(crate) fn plans(&self, skill: &str) -> bool {
        self.planning.iter().any(|s| s == skill)
    }

    /// The lines for a skill that writes plans.
    pub(crate) fn nudge(&self) -> Vec<String> {
        self.plan.iter().chain(&self.nudge).cloned().collect()
    }

    /// The rules of this ordo.
    pub(crate) fn load() -> Result<Rules, String> {
        #[cfg(feature = "conformance")]
        if let Some(rules) = fixture() {
            return rules;
        }
        Rules::parse(EMBEDDED)
    }
}

/// Printable ASCII without backticks: the lines go into plans as they are.
fn plain(line: &str) -> bool {
    line.bytes()
        .all(|b| (b' '..=b'~').contains(&b) && b != b'`')
}

/// The rules that `ORDO_HOOK_RULES` names, for the kit's conformance cases. Their `contextHints`
/// and the project's line are texts of the kit's fixture.
#[cfg(feature = "conformance")]
fn fixture() -> Option<Result<Rules, String>> {
    let path = std::env::var_os("ORDO_HOOK_RULES").filter(|v| !v.is_empty())?;
    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
    let rules = read.and_then(|text| Rules::parse(&text)).map(|mut rules| {
        rules.after = vec![
            "fixcmd (safe): Fixture hint.".to_owned(),
            "Project line for {version}.".to_owned(),
        ];
        rules
    });
    Some(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_starts_with_seven_plain_lines_and_every_interactive_command() {
        let lines = crate::claude::lines().unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(lines.len(), 7, "{lines:#?}");
        assert!(lines.iter().all(|l| plain(l) && !l.contains(['{', '}'])));
        assert!(lines[0].starts_with(concat!("ordo ", env!("CARGO_PKG_VERSION"), " is ")));
        let interactive = crate::claude::commands().interactive;
        assert!(interactive.len() > 7, "{interactive:?}");
        assert!(lines[1].contains(&format!("({})", interactive.join(", "))));
        assert!(lines[6].starts_with("Plans the user executes"));
    }

    #[test]
    fn rules_of_another_form_are_refused() {
        for text in [
            "",
            r#"{"contextLines":"a"}"#,
            r#"{"contextLines":[1]}"#,
            r#"{"contextLines":["use `x`"]}"#,
            r#"{"planRule":"caf\u00e9"}"#,
            r#"{"contextLines":["a\nb"]}"#,
            r#"{"planningSkills":"a"}"#,
            r#"{"skillNudge":{"lines":["`"]}}"#,
        ] {
            assert!(Rules::parse(text).is_err(), "{text}");
        }
    }
}
