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
        let context = list(&json["contextLines"]);
        let rules = Rules {
            context: context.ok_or_else(|| bad("contextLines is no list of lines"))?,
            plan: json["planRule"].as_str().map(str::to_owned),
        };
        let mut all = rules.context.iter().chain(&rules.plan);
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
        self.context
            .iter()
            .map(fill)
            .chain(self.plan.clone())
            .collect()
    }
}

/// Printable ASCII without backticks: the lines go into plans as they are.
fn plain(line: &str) -> bool {
    line.bytes()
        .all(|b| (b' '..=b'~').contains(&b) && b != b'`')
}

/// The rules of this ordo.
pub(crate) fn load() -> Result<Rules, String> {
    Rules::parse(EMBEDDED)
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
        ] {
            assert!(Rules::parse(text).is_err(), "{text}");
        }
    }
}
