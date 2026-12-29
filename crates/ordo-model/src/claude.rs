//! What `ordo doctor` says of Claude Code (spec 14.4, D164): the permission rules that ordo
//! expects, in two groups by the settings file they belong in, and which files have them.

use schemars::JsonSchema;
use serde::Serialize;

/// The top-level commands by agent mode, as the command line declares them (spec 13.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commands {
    /// Those an agent may run.
    pub safe: Vec<String>,
    /// Those only the human runs.
    pub interactive: Vec<String>,
}

/// The list of `permissions` that a rule belongs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuleList {
    /// `permissions.deny`.
    Deny,
    /// `permissions.allow`.
    Allow,
}

impl RuleList {
    /// Its name in a settings file.
    pub fn as_str(self) -> &'static str {
        match self {
            RuleList::Deny => "deny",
            RuleList::Allow => "allow",
        }
    }
}

/// Whether a rule is in a settings file that counts for it: the user's for the rules that belong
/// there, each of them for the rules of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuleState {
    /// Such a file has exactly this text.
    There,
    /// Every such file was read, and none has it.
    Missing,
    /// No such file that was read has it, and one could not be read.
    NotKnown,
}

/// A settings file of Claude Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsScope {
    /// The user's.
    User,
    /// The project's, in its repository.
    Project,
    /// The project's on this PC.
    ProjectLocal,
}

impl SettingsScope {
    /// Its name.
    pub fn as_str(self) -> &'static str {
        match self {
            SettingsScope::User => "user",
            SettingsScope::Project => "project",
            SettingsScope::ProjectLocal => "project-local",
        }
    }
}

/// What reading a settings file gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum FileState {
    /// It was read.
    Read,
    /// There is no such file, so it has no rules.
    Absent,
    /// It could not be read or has a form that is not known.
    NotKnown,
}

/// A settings file and what reading it gave; never what is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SettingsFile {
    /// Whose it is.
    pub scope: SettingsScope,
    /// Its path; `None` when that is not known.
    pub path: Option<String>,
    /// What reading it gave.
    pub state: FileState,
    /// Why it is not known.
    pub why: Option<String>,
}

/// A rule that ordo expects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ExpectedRule {
    /// Its list.
    pub list: RuleList,
    /// Its exact text.
    pub rule: String,
    /// What it is for: a command, the state dir, or executors by name.
    #[serde(rename = "for")]
    pub of: String,
    /// Whether a settings file that counts for it has it.
    pub state: RuleState,
    /// Every file that has it, also one that does not count for it.
    pub found_in: Vec<SettingsScope>,
    /// What is wrong with where it was found.
    pub misplaced: Option<String>,
}

/// Something that ordo has no rule for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoRule {
    /// What it would be for.
    #[serde(rename = "for")]
    pub of: String,
    /// Why there is none.
    pub why: String,
}

/// The rules by the settings file they belong in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ExpectedRules {
    /// For the user settings.
    pub user: Vec<ExpectedRule>,
    /// For the settings of this project only.
    pub project: Vec<ExpectedRule>,
    /// What has no rule.
    pub none: Vec<NoRule>,
}

/// Whether ordo's plugin is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PluginState {
    /// Claude Code's list has it.
    Installed,
    /// The list does not have it, or there is no list.
    NotInstalled,
    /// The list cannot be read or has a form that is not known.
    NotKnown,
}

/// ordo's plugin in Claude Code's list of installed plugins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PluginFacts {
    /// The list's path; `None` when that is not known.
    pub list: Option<String>,
    /// Whether it is there.
    pub state: PluginState,
    /// The version of each installation.
    pub versions: Vec<String>,
    /// Whether all of them are of this ordo's version; `None` without one.
    pub same_version: Option<bool>,
    /// Why it is not known.
    pub why: Option<String>,
}

impl PluginFacts {
    /// As doctor prints it.
    fn line(&self, version: &str) -> String {
        let list = self.list.as_deref().unwrap_or("(path not known)");
        let installed = self.versions.join(", ");
        match (self.state, self.same_version) {
            (PluginState::Installed, Some(false)) => {
                format!("WARNING: plugin: {installed} is installed, and this ordo is {version}")
            }
            (PluginState::Installed, _) => format!("plugin: {installed} is installed"),
            (PluginState::NotInstalled, _) => format!("plugin: not installed ({list} has none)"),
            (PluginState::NotKnown, _) => {
                let why = self.why.as_deref().unwrap_or("no reason is known");
                format!("plugin: NOT KNOWN: {why} ({list})")
            }
        }
    }
}

/// doctor's field `claude`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ClaudeFacts {
    /// The settings files that were looked at.
    pub settings: Vec<SettingsFile>,
    /// The rules.
    pub rules: ExpectedRules,
    /// ordo's plugin.
    pub plugin: PluginFacts,
    /// Claude Code's sandbox on this system.
    pub sandbox: String,
    /// What this check does not see.
    pub not_seen: String,
}

/// Which rules [`ClaudeFacts::lines`] writes out (D189).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// Those that are missing or not known; the number of the others.
    ToDo,
    /// Every rule.
    All,
}

impl ClaudeFacts {
    /// How many deny rules have this state.
    pub fn denies(&self, state: RuleState) -> usize {
        let all = self.rules.user.iter().chain(&self.rules.project);
        all.filter(|r| r.list == RuleList::Deny && r.state == state)
            .count()
    }

    /// As doctor of the ordo `version` prints it: what to copy as the lines of a JSON list.
    pub fn lines(&self, version: &str, written: Written) -> Vec<String> {
        let mut out = vec!["claude code:".to_owned()];
        for f in &self.settings {
            let path = f.path.as_deref().unwrap_or("(path not known)");
            let state = match f.state {
                FileState::Read => "read".to_owned(),
                FileState::Absent => "there is no such file".to_owned(),
                FileState::NotKnown => {
                    let why = f.why.as_deref().unwrap_or("no reason is known");
                    format!("NOT KNOWN: {why}")
                }
            };
            out.push(format!("  {} settings: {path}: {state}", f.scope.as_str()));
        }
        group(&mut out, "for the user settings", &self.rules.user, written);
        let of = "for the settings of this project only";
        group(&mut out, of, &self.rules.project, written);
        for n in &self.rules.none {
            out.push(format!("  no rule for {}: {}", n.of, n.why));
        }
        let missing = self.denies(RuleState::Missing);
        if missing > 0 {
            out.push(format!("  WARNING: {missing} deny rules are missing"));
        }
        let not_known = self.denies(RuleState::NotKnown);
        if not_known > 0 {
            out.push(format!(
                "  WARNING: whether {not_known} deny rules are there is not known"
            ));
        }
        out.push(format!("  not looked at: {}", self.not_seen));
        out.push(format!("  {}", self.plugin.line(version)));
        out.push(format!("  sandbox: {}", self.sandbox));
        out
    }
}

fn group(out: &mut Vec<String>, title: &str, rules: &[ExpectedRule], written: Written) {
    for list in [RuleList::Deny, RuleList::Allow] {
        for (state, word) in [
            (RuleState::Missing, "missing"),
            (RuleState::NotKnown, "not known whether they are there"),
            (RuleState::There, "there"),
        ] {
            let of = |r: &&ExpectedRule| r.list == list && r.state == state;
            let some: Vec<_> = rules.iter().filter(of).collect();
            if some.is_empty() {
                continue;
            }
            let (n, list) = (some.len(), list.as_str());
            if state == RuleState::There && written == Written::ToDo {
                out.push(format!("  {title}, permissions.{list}, {word} ({n})"));
                warnings(out, &some);
                continue;
            }
            out.push(format!("  {title}, permissions.{list}, {word} ({n}):"));
            for (i, r) in some.iter().enumerate() {
                let comma = if i + 1 < n { "," } else { "" };
                let text = serde_json::Value::from(r.rule.as_str());
                out.push(format!("    {text}{comma}"));
            }
            notes(out, &some);
        }
    }
}

/// What the lines to copy leave out: the executors, and where a rule was found.
fn notes(out: &mut Vec<String>, rules: &[&ExpectedRule]) {
    for r in rules {
        if r.of.starts_with("executor") {
            out.push(format!("    {} is for {}", r.rule, r.of));
        }
        warnings(out, &[r]);
    }
}

fn warnings(out: &mut Vec<String>, rules: &[&ExpectedRule]) {
    for r in rules {
        if let Some(why) = &r.misplaced {
            out.push(format!("    WARNING: {}: {why}", r.rule));
        }
    }
}
