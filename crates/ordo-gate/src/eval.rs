//! Step evaluation (spec section 10.2): rc, then contract gates (each declared name exactly once),
//! then comparators after resolving references. Gates are evaluated even when rc failed.

use ordo_model::GateSpec;

use crate::compare::{Reason, Resolve, compare, resolve_gate};
use crate::contract::{Kind, Parsed};

/// One evaluated gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateOutcome {
    /// As declared.
    pub declared: GateSpec,
    /// With references resolved; `None` when one did not resolve.
    pub resolved: Option<GateSpec>,
    /// The actual value; `None` when missing or duplicated.
    pub actual: Option<String>,
    /// Why it failed; `None` when it passed.
    pub reason: Option<Reason>,
    /// The line of the value in the normalised stream.
    pub line: Option<u64>,
}

impl GateOutcome {
    /// Whether the gate passed.
    pub fn passed(&self) -> bool {
        self.reason.is_none()
    }
}

/// A step's evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepEval {
    /// Whether rc matched.
    pub rc_ok: bool,
    /// Every declared gate, in declaration order.
    pub gates: Vec<GateOutcome>,
    /// `::info` values.
    pub infos: Vec<(String, String)>,
    /// `::set` values.
    pub vars: Vec<(String, String)>,
    /// Warnings `(code, detail)`: the parser's (`foreign-nonce`) and `undeclared-gate`.
    pub warnings: Vec<(String, String)>,
    /// A `::set` value that cannot be passed on: `value-has-cr` (D21) or `value-has-nul`, with
    /// the variable's name. It fails the step.
    pub bad_value: Option<(&'static str, String)>,
}

impl StepEval {
    /// Whether the step passed: rc matched and every gate passed.
    pub fn passed(&self) -> bool {
        self.rc_ok && self.bad_value.is_none() && self.gates.iter().all(GateOutcome::passed)
    }
}

/// `self.*` from this step's contract lines; everything else from `outer`.
struct SelfScope<'a> {
    parsed: &'a Parsed,
    outer: &'a dyn Resolve,
}

impl Resolve for SelfScope<'_> {
    fn resolve(&self, path: &str) -> Option<String> {
        let single = |kind, name| match self.parsed.values(kind, name).as_slice() {
            [(v, _)] => Some((*v).to_owned()),
            _ => None,
        };
        if let Some(name) = path.strip_prefix("self.gates.") {
            return single(Kind::Gate, name);
        }
        if let Some(name) = path.strip_prefix("self.vars.") {
            return single(Kind::Set, name);
        }
        if path.starts_with("self.") {
            return None;
        }
        self.outer.resolve(path)
    }
}

/// Evaluates a step: `rc` is `None` when the process was killed or never ran.
pub fn evaluate(
    gates: &[GateSpec],
    rc_expected: i32,
    rc: Option<i32>,
    parsed: &Parsed,
    outer: &dyn Resolve,
) -> StepEval {
    let scope = SelfScope { parsed, outer };
    let outcomes = gates
        .iter()
        .map(|g| evaluate_gate(g, parsed, &scope))
        .collect();
    let mut warnings = parsed.warnings.clone();
    for line in parsed.lines.iter().filter(|l| l.kind == Kind::Gate) {
        if !gates.iter().any(|g| g.name == line.name) {
            warnings.push((
                "undeclared-gate".into(),
                format!("line {}: {} has no gate", line.line, line.name),
            ));
        }
    }
    let vars = parsed.of_kind(Kind::Set);
    let bad_value = vars.iter().find_map(|(name, value)| {
        let code = if value.contains('\r') {
            "value-has-cr"
        } else if value.contains('\0') {
            "value-has-nul"
        } else {
            return None;
        };
        Some((code, name.clone()))
    });
    StepEval {
        rc_ok: rc == Some(rc_expected),
        gates: outcomes,
        infos: parsed.of_kind(Kind::Info),
        vars,
        warnings,
        bad_value,
    }
}

fn evaluate_gate(gate: &GateSpec, parsed: &Parsed, scope: &dyn Resolve) -> GateOutcome {
    let found = parsed.values(Kind::Gate, &gate.name);
    let resolved = resolve_gate(gate, scope);
    let fail = |actual: Option<String>, line, reason| GateOutcome {
        declared: gate.clone(),
        resolved: resolved.clone(),
        actual,
        reason: Some(reason),
        line,
    };
    let (value, line) = match found.as_slice() {
        [] => return fail(None, None, Reason::Missing),
        [(v, l)] => ((*v).to_owned(), *l),
        [_, (_, l), ..] => return fail(None, Some(*l), Reason::Duplicate),
    };
    let Some(r) = &resolved else {
        return fail(Some(value), Some(line), Reason::UnresolvedReference);
    };
    let reason = compare(r, &value).err();
    GateOutcome {
        declared: gate.clone(),
        resolved: resolved.clone(),
        actual: Some(value),
        reason,
        line: Some(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::parse;

    struct Outer;

    impl Resolve for Outer {
        fn resolve(&self, path: &str) -> Option<String> {
            (path == "step.started_at").then(|| "2026-12-19T00:00:00Z".to_owned())
        }
    }

    fn gate(json: &str) -> GateSpec {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    fn eval(lines: &[&str], gates: &[GateSpec], rc: Option<i32>) -> StepEval {
        let lines: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
        evaluate(gates, 0, rc, &parse(&lines, "n"), &Outer)
    }

    fn reasons(e: &StepEval) -> Vec<Option<&'static str>> {
        e.gates.iter().map(|g| g.reason.map(Reason::code)).collect()
    }

    #[test]
    fn a_set_value_with_cr_or_nul_fails_the_step() {
        let cr = eval(&["::set n v=a\rb"], &[], Some(0));
        assert_eq!(cr.bad_value, Some(("value-has-cr", "v".to_owned())));
        assert!(!cr.passed());
        let nul = eval(&["::set n w=a\0b"], &[], Some(0));
        assert_eq!(nul.bad_value, Some(("value-has-nul", "w".to_owned())));
        let fine = eval(&["::set n v=a b"], &[], Some(0));
        assert!(fine.bad_value.is_none() && fine.passed());
    }

    #[test]
    fn rc_and_every_gate_must_pass_and_gates_are_evaluated_on_a_failed_rc() {
        let gates = [gate(r#"{"name":"avail","int":{"ge":10}}"#)];
        let ok = eval(&["::gate n avail=12"], &gates, Some(0));
        assert!(ok.passed());
        let bad_rc = eval(&["::gate n avail=12"], &gates, Some(1));
        assert!(!bad_rc.passed());
        assert_eq!(reasons(&bad_rc), [None]);
        let killed = eval(&[], &gates, None);
        assert!(!killed.rc_ok);
        assert_eq!(reasons(&killed), [Some("missing")]);
    }

    #[test]
    fn missing_duplicate_and_undeclared_values() {
        let gates = [
            gate(r#"{"name":"a","eq":"1"}"#),
            gate(r#"{"name":"b","eq":"1"}"#),
        ];
        let e = eval(
            &["::gate n a=1", "::gate n a=1", "::gate n c=1"],
            &gates,
            Some(0),
        );
        assert_eq!(reasons(&e), [Some("duplicate"), Some("missing")]);
        assert_eq!(e.warnings.len(), 1);
        assert_eq!(e.warnings[0].0, "undeclared-gate");
    }

    #[test]
    fn self_and_outer_references_resolve_and_unresolved_fails() {
        let gates = [
            gate(r#"{"name":"after","set":{"superset":"${self.gates.before}"}}"#),
            gate(r#"{"name":"stamp","time":{"ge":"${step.started_at}"}}"#),
            gate(r#"{"name":"v","eq":"${self.vars.x}"}"#),
            gate(r#"{"name":"w","eq":"${steps.p.rc}"}"#),
        ];
        let lines = [
            "::gate n before=a b",
            "::gate n after=a b c",
            "::gate n stamp=2026-12-19T00:00:01Z",
            "::set n x=7",
            "::gate n v=7",
            "::gate n w=0",
        ];
        let e = eval(&lines, &gates, Some(0));
        assert_eq!(
            reasons(&e),
            [None, None, None, Some("unresolved-reference")]
        );
        assert_eq!(e.vars, [("x".to_owned(), "7".to_owned())]);
        assert_eq!(e.warnings.len(), 1, "before is undeclared");
    }
}
