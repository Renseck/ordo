//! References over a run's state (spec 10.4, D39): inputs, earlier steps' recorded gate values,
//! exported vars, parser values and rc, and the console clock. Only passed or waived gates
//! resolve, so no reference resolves to a failing value. A parser set resolves only as a set
//! (D78).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ordo_model::{GateSpec, ParsedValue};

use crate::compare::{Resolve, resolve_gate};

/// What a finished step exposes to later references.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepValues {
    /// Actual values of the gates that passed or were waived.
    pub gates: BTreeMap<String, String>,
    /// The gates among them that were waived.
    pub waived: BTreeSet<String>,
    /// Exported `::set` values (declared names set exactly once, D38).
    pub vars: BTreeMap<String, String>,
    /// The values its parsers exposed, gated or not (spec 10.4), unredacted.
    pub parsed: BTreeMap<String, ParsedValue>,
    /// The step's rc, when its process exited.
    pub rc: Option<i32>,
}

/// A run's reference scope for one step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunRefs {
    /// Inputs, rendered.
    pub inputs: BTreeMap<String, String>,
    /// Earlier steps by id.
    pub steps: BTreeMap<String, StepValues>,
    /// `run.started_at`: the console clock, RFC 3339 UTC.
    pub run_started_at: Option<String>,
    /// `step.started_at`: the console clock at this step's start.
    pub step_started_at: Option<String>,
}

impl Resolve for RunRefs {
    fn resolve(&self, path: &str) -> Option<String> {
        match path {
            "run.started_at" => return self.run_started_at.clone(),
            "step.started_at" => return self.step_started_at.clone(),
            _ => {}
        }
        if let Some(n) = path.strip_prefix("inputs.") {
            return self.inputs.get(n).cloned();
        }
        let rest = path.strip_prefix("steps.")?;
        let (id, member) = rest.split_once('.')?;
        let step = self.steps.get(id)?;
        if member == "rc" {
            return step.rc.map(|rc| rc.to_string());
        }
        if let Some(n) = member.strip_prefix("gates.") {
            return step.gates.get(n).cloned();
        }
        if let Some(n) = member.strip_prefix("vars.") {
            return step.vars.get(n).cloned();
        }
        if let Some(n) = member.strip_prefix("parsed.") {
            return step.parsed.get(n)?.as_text().map(str::to_owned);
        }
        None
    }

    fn resolve_set(&self, path: &str) -> Option<BTreeSet<String>> {
        let (id, n) = path.strip_prefix("steps.")?.split_once(".parsed.")?;
        match self.steps.get(id)?.parsed.get(n)? {
            ParsedValue::Set(s) => Some(s.clone()),
            ParsedValue::Text(_) => None,
        }
    }
}

/// A step's own parser values (`self.parsed.<n>`) over an outer scope.
pub struct WithParsed<'a> {
    /// This step's parser values.
    pub parsed: &'a BTreeMap<String, ParsedValue>,
    /// Everything else.
    pub outer: &'a dyn Resolve,
}

impl Resolve for WithParsed<'_> {
    fn resolve(&self, path: &str) -> Option<String> {
        match path.strip_prefix("self.parsed.") {
            Some(n) => self.parsed.get(n)?.as_text().map(str::to_owned),
            None => self.outer.resolve(path),
        }
    }

    fn resolve_set(&self, path: &str) -> Option<BTreeSet<String>> {
        match path.strip_prefix("self.parsed.") {
            Some(n) => match self.parsed.get(n)? {
                ParsedValue::Set(s) => Some(s.clone()),
                ParsedValue::Text(_) => None,
            },
            None => self.outer.resolve_set(path),
        }
    }
}

struct Paths(RefCell<Vec<String>>);

impl Resolve for Paths {
    fn resolve(&self, path: &str) -> Option<String> {
        self.0.borrow_mut().push(path.to_owned());
        Some(String::new())
    }
}

/// The `${...}` paths of a gate's operands.
pub fn paths(gate: &GateSpec) -> Vec<String> {
    let found = Paths(RefCell::new(Vec::new()));
    let _ = resolve_gate(gate, &found);
    found.0.into_inner()
}

impl RunRefs {
    /// Whether a gate's operands reference a gate that was waived (record `input_waived`).
    pub fn input_waived(&self, gate: &GateSpec) -> bool {
        paths(gate).iter().any(|p| {
            let Some(rest) = p.strip_prefix("steps.") else {
                return false;
            };
            let Some((id, member)) = rest.split_once('.') else {
                return false;
            };
            let Some(n) = member.strip_prefix("gates.") else {
                return false;
            };
            self.steps.get(id).is_some_and(|s| s.waived.contains(n))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::substitute;

    fn refs() -> RunRefs {
        let mut check = StepValues {
            rc: Some(0),
            ..StepValues::default()
        };
        check.gates.insert("before".into(), "a b".into());
        check.waived.insert("before".into());
        check
            .vars
            .insert("start".into(), "2026-12-19T10:00:00Z".into());
        RunRefs {
            inputs: BTreeMap::from([("prune".to_owned(), "a".to_owned())]),
            steps: BTreeMap::from([("check".to_owned(), check)]),
            run_started_at: Some("2026-12-19T09:00:00Z".into()),
            step_started_at: None,
        }
    }

    #[test]
    fn references_resolve_over_the_run_and_unknown_ones_do_not() {
        let r = refs();
        assert_eq!(
            substitute("${steps.check.gates.before}|${steps.check.vars.start}|${steps.check.rc}|${inputs.prune}|${run.started_at}", &r).as_deref(),
            Some("a b|2026-12-19T10:00:00Z|0|a|2026-12-19T09:00:00Z")
        );
        for missing in [
            "${steps.check.gates.after}",
            "${steps.other.rc}",
            "${step.started_at}",
            "${steps.check.parsed.tf.add}",
            "${inputs.x}",
        ] {
            assert_eq!(substitute(missing, &r), None, "{missing}");
        }
    }

    #[test]
    fn a_reference_to_a_waived_gate_is_marked() {
        let g: GateSpec = serde_json::from_str(
            r#"{"name":"after","set":{"superset":"${steps.check.gates.before}"}}"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(refs().input_waived(&g));
        let plain: GateSpec = serde_json::from_str(r#"{"name":"x","eq":"${inputs.prune}"}"#)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!refs().input_waived(&plain));
    }
}
