//! A pipeline step's text in two parts (D28): the static text the human approves at run start,
//! with one placeholder line per run-time assignment (`ORDO_NONCE` and each declared
//! `ORDO_VAR_<STEP>_<NAME>`), and the final text made at step start by filling only those lines.
//! The template is kept as parts in memory, so filling cannot change anything else of the
//! approved text.

use ordo_model::Dialect;
use ordo_model::names::var_name;

use crate::preamble::{PreambleError, Refused, SEPARATOR, Values, assign, helpers, mangle};

/// A run-time assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// `ORDO_NONCE`, made at step start.
    Nonce,
    /// `ORDO_VAR_<STEP>_<NAME>`, a declared `::set` value of an earlier step.
    Var {
        /// The source step's id.
        step: String,
        /// The declared name.
        name: String,
    },
}

impl Slot {
    /// The variable the slot assigns.
    pub fn var(&self) -> String {
        match self {
            Slot::Nonce => "ORDO_NONCE".into(),
            Slot::Var { step, name } => var_name(step, name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Slot(Slot),
}

/// What a var slot receives at step start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fill {
    /// The value, quoted for the dialect.
    Value(String),
    /// The source step never ran: the line becomes a comment saying so (D28).
    NotRun,
    /// The source step ran but did not set the name (it failed): the line becomes a comment
    /// saying so.
    NotSet,
}

/// A step text with placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    dialect: Dialect,
    parts: Vec<Part>,
}

/// A slot that was not assigned at fill time, for the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unassigned {
    /// The variable.
    pub var: String,
    /// The comment line written instead.
    pub line: String,
}

fn label_error(label: &str, r: Refused) -> PreambleError {
    match r {
        Refused::Nul => PreambleError::Nul(label.to_owned()),
        Refused::Cr => PreambleError::Cr(label.to_owned()),
    }
}

/// The line that clears an unassigned variable.
fn clear(dialect: Dialect, var: &str) -> String {
    match dialect {
        Dialect::Bash | Dialect::Sh => format!("unset {var}"),
        Dialect::Pwsh => format!("Remove-Item Env:{var} -ErrorAction Ignore"),
    }
}

impl Template {
    /// The template of a step. `values` carries the static assignments (`nonce` and `vars`
    /// are ignored); `slots` names the declared vars this step receives, as (step, name).
    pub fn new(
        dialect: Dialect,
        values: &Values,
        slots: &[(String, String)],
        init: Option<&str>,
        script: &str,
    ) -> Result<Template, PreambleError> {
        Template::build(dialect, values, slots, init, script, true)
    }

    /// The template of a parser script (D82): as a step's, without the `ORDO_NONCE` slot.
    pub fn parser(
        dialect: Dialect,
        values: &Values,
        slots: &[(String, String)],
        init: Option<&str>,
        script: &str,
    ) -> Result<Template, PreambleError> {
        Template::build(dialect, values, slots, init, script, false)
    }

    fn build(
        dialect: Dialect,
        values: &Values,
        slots: &[(String, String)],
        init: Option<&str>,
        script: &str,
        nonce: bool,
    ) -> Result<Template, PreambleError> {
        let mut entries: Vec<(String, String, Option<String>)> = vec![
            (
                "run id".into(),
                "ORDO_RUN_ID".into(),
                Some(values.run_id.clone()),
            ),
            (
                "step id".into(),
                "ORDO_STEP_ID".into(),
                Some(values.step_id.clone()),
            ),
        ];
        if nonce {
            entries.push(("nonce".into(), "ORDO_NONCE".into(), None));
        }
        if let Some(a) = &values.artifacts {
            entries.push(("artifacts".into(), "ORDO_ARTIFACTS".into(), Some(a.clone())));
        }
        for (name, path) in &values.artifact_paths {
            let var = format!("ORDO_ARTIFACT_{}", mangle(name));
            entries.push((format!("artifact {name}"), var, Some(path.clone())));
        }
        for (name, value) in &values.inputs {
            let var = format!("ORDO_INPUT_{}", mangle(name));
            entries.push((format!("input {name}"), var, Some(value.clone())));
        }
        for (step, name) in slots {
            entries.push((
                format!("variable {step}.{name}"),
                var_name(step, name),
                None,
            ));
        }
        for (i, (label, var, _)) in entries.iter().enumerate() {
            if let Some((other, _, _)) = entries[..i].iter().find(|(_, v, _)| v == var) {
                return Err(PreambleError::Collision(
                    other.clone(),
                    label.clone(),
                    var.clone(),
                ));
            }
        }
        let mut parts = Vec::new();
        let mut slot_vars = slots.iter();
        for (label, var, value) in &entries {
            let part = match value {
                Some(v) => {
                    let line = assign(dialect, var, v).map_err(|r| label_error(label, r))?;
                    Part::Text(format!("{line}\n"))
                }
                None if var == "ORDO_NONCE" => Part::Slot(Slot::Nonce),
                None => match slot_vars.next() {
                    Some((step, name)) => Part::Slot(Slot::Var {
                        step: step.clone(),
                        name: name.clone(),
                    }),
                    None => continue,
                },
            };
            parts.push(part);
        }
        let mut tail = String::new();
        tail.push_str(helpers(dialect));
        tail.push('\n');
        if let Some(init) = init {
            tail.push_str(init);
            if !init.ends_with('\n') {
                tail.push('\n');
            }
        }
        tail.push_str(SEPARATOR);
        tail.push('\n');
        tail.push_str(script);
        if !script.ends_with('\n') {
            tail.push('\n');
        }
        parts.push(Part::Text(tail));
        Ok(Template { dialect, parts })
    }

    /// The slots, in order.
    pub fn slots(&self) -> Vec<&Slot> {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Slot(s) => Some(s),
                Part::Text(_) => None,
            })
            .collect()
    }

    /// The static text the human approves: each slot is a placeholder line naming the
    /// variable, without a value.
    pub fn static_text(&self) -> String {
        let mut text = String::new();
        for part in &self.parts {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Slot(Slot::Nonce) => text.push_str("# ORDO_NONCE: assigned at step start\n"),
                Part::Slot(s @ Slot::Var { step, .. }) => {
                    text.push_str(&format!(
                        "# {}: assigned at step start from step {step}\n",
                        s.var()
                    ));
                }
            }
        }
        text
    }

    /// The final text: the nonce, and each var slot filled by `fill(step, name)`. Only the
    /// placeholder lines change. Returns the text and the slots left unassigned.
    pub fn fill(
        &self,
        nonce: &str,
        fill: &dyn Fn(&str, &str) -> Fill,
    ) -> Result<(String, Vec<Unassigned>), PreambleError> {
        let mut text = String::new();
        let mut unassigned = Vec::new();
        for part in &self.parts {
            let line = match part {
                Part::Text(t) => {
                    text.push_str(t);
                    continue;
                }
                Part::Slot(Slot::Nonce) => assign(self.dialect, "ORDO_NONCE", nonce)
                    .map_err(|r| label_error("nonce", r))?,
                Part::Slot(s @ Slot::Var { step, name }) => {
                    let var = s.var();
                    let comment = match fill(step, name) {
                        Fill::Value(v) => {
                            let label = format!("variable {step}.{name}");
                            text.push_str(
                                &assign(self.dialect, &var, &v)
                                    .map_err(|r| label_error(&label, r))?,
                            );
                            text.push('\n');
                            continue;
                        }
                        Fill::NotRun => format!("# {var}: step {step} did not run"),
                        Fill::NotSet => format!("# {var}: step {step} did not set it"),
                    };
                    unassigned.push(Unassigned {
                        var: var.clone(),
                        line: comment.clone(),
                    });
                    // The comment, then a line that clears the variable, so nothing inherited
                    // from the environment stands in for it (D28).
                    format!("{comment}\n{}", clear(self.dialect, &var))
                }
            };
            text.push_str(&line);
            text.push('\n');
        }
        Ok((text, unassigned))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preamble::{render, step_text};

    fn values() -> Values {
        Values {
            run_id: "r-1".into(),
            step_id: "apply".into(),
            nonce: String::new(),
            artifacts: None,
            artifact_paths: Vec::new(),
            inputs: vec![("stack".into(), "net".into())],
            vars: Vec::new(),
        }
    }

    fn slots() -> Vec<(String, String)> {
        vec![
            ("check".into(), "before".into()),
            ("check".into(), "n".into()),
        ]
    }

    #[test]
    fn filled_with_every_value_it_equals_the_block_rendering() {
        for dialect in [Dialect::Bash, Dialect::Sh, Dialect::Pwsh] {
            let t = Template::new(dialect, &values(), &slots(), Some("init x"), "echo hi")
                .unwrap_or_else(|e| panic!("{e}"));
            let (filled, unassigned) = t
                .fill("abc123", &|_, name| Fill::Value(format!("v-{name}'q")))
                .unwrap_or_else(|e| panic!("{e}"));
            assert!(unassigned.is_empty());
            let mut v = values();
            v.nonce = "abc123".into();
            v.vars = slots()
                .into_iter()
                .map(|(s, n)| (s, n.clone(), format!("v-{n}'q")))
                .collect();
            let block = render(dialect, &v, Some("init x")).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(filled, step_text(&block, "echo hi"), "{dialect:?}");
        }
    }

    #[test]
    fn a_parser_template_has_the_step_slots_but_no_nonce_d82() {
        let t = Template::parser(
            Dialect::Sh,
            &values(),
            &slots(),
            None,
            "terraform show -json x",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(!t.slots().contains(&&Slot::Nonce));
        assert_eq!(t.slots().len(), 2);
        let (text, _) = t
            .fill("unused", &|_, _| Fill::Value("v".into()))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!text.contains("ORDO_NONCE="), "{text}");
        assert!(text.contains("export ORDO_INPUT_STACK='net'"), "{text}");
    }

    #[test]
    fn the_static_text_has_placeholders_and_filling_changes_only_them() {
        let t = Template::new(Dialect::Bash, &values(), &slots(), None, "echo hi")
            .unwrap_or_else(|e| panic!("{e}"));
        let fixed = t.static_text();
        assert!(fixed.contains("# ORDO_NONCE: assigned at step start\n"));
        assert!(
            fixed.contains("# ORDO_VAR_CHECK_BEFORE: assigned at step start from step check\n")
        );
        assert!(!fixed.contains("export ORDO_NONCE"));
        let (filled, unassigned) = t
            .fill("n0", &|_, name| {
                if name == "n" {
                    Fill::NotRun
                } else {
                    Fill::Value("x".into())
                }
            })
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            filled.contains("# ORDO_VAR_CHECK_N: step check did not run\nunset ORDO_VAR_CHECK_N\n")
        );
        assert_eq!(unassigned.len(), 1);
        let static_lines: Vec<&str> = fixed.lines().collect();
        let filled_lines: Vec<&str> = filled
            .lines()
            .filter(|l| *l != "unset ORDO_VAR_CHECK_N")
            .collect();
        assert_eq!(static_lines.len(), filled_lines.len());
        let changed: Vec<usize> = static_lines
            .iter()
            .zip(&filled_lines)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(changed.len(), 3, "only the three placeholder lines change");
    }

    #[test]
    fn an_unassigned_slot_clears_its_variable_in_every_dialect() {
        for (dialect, line) in [
            (Dialect::Sh, "unset ORDO_VAR_CHECK_N"),
            (Dialect::Bash, "unset ORDO_VAR_CHECK_N"),
            (
                Dialect::Pwsh,
                "Remove-Item Env:ORDO_VAR_CHECK_N -ErrorAction Ignore",
            ),
        ] {
            let t = Template::new(dialect, &values(), &slots(), None, "true")
                .unwrap_or_else(|e| panic!("{e}"));
            let (filled, _) = t
                .fill("n0", &|_, name| {
                    if name == "n" {
                        Fill::NotSet
                    } else {
                        Fill::Value("x".into())
                    }
                })
                .unwrap_or_else(|e| panic!("{e}"));
            let want = format!("# ORDO_VAR_CHECK_N: step check did not set it\n{line}\n");
            assert!(filled.contains(&want), "{dialect:?}:\n{filled}");
        }
    }

    #[test]
    fn a_value_with_cr_is_refused_and_collisions_are_errors() {
        let t = Template::new(Dialect::Sh, &values(), &slots(), None, "true")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(t.fill("n", &|_, _| Fill::Value("a\rb".into())).is_err());
        let clash = vec![("a-b".into(), "c".into()), ("a".into(), "b.c".into())];
        assert!(Template::new(Dialect::Sh, &values(), &clash, None, "true").is_err());
    }
}
