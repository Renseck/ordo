//! Step evaluation (spec section 10.2): rc, then contract gates (each declared name exactly once),
//! then comparators after resolving references. Gates are evaluated even when rc failed. Parser
//! gates (spec 10.7, D42) are evaluated against their parser's values, or fail with
//! `parser-error` or `parser-not-run`. When the step's terminal was not followed, every gate that
//! reads it fails with `cursor-unresolved` (D193).

use std::collections::BTreeSet;

use ordo_model::{GateSpec, ParsedValue};

use crate::compare::{CURSOR_UNRESOLVED, Reason, Resolve, compare, compare_value, resolve_gate};
use crate::contract::{Kind, Parsed};
use crate::parsers::{ParserError, Values};

/// One evaluated gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateOutcome {
    /// As declared.
    pub declared: GateSpec,
    /// With references resolved; `None` when one did not resolve.
    pub resolved: Option<GateSpec>,
    /// The actual value; `None` when missing or duplicated.
    pub actual: Option<ParsedValue>,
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
    /// Pipelines (D38): a declared name missing (`set-missing`) or set more than once
    /// (`set-duplicate`), or any declared name when the terminal was not followed
    /// (`cursor-unresolved`), with the name. It fails the step.
    pub set_failure: Option<(&'static str, String)>,
    /// The values exported to later steps: blocks, every `::set` value (P0); pipelines, the
    /// declared names set exactly once (D38).
    pub exported: Vec<(String, String)>,
}

impl StepEval {
    /// Whether the step passed: rc matched and every gate passed.
    pub fn passed(&self) -> bool {
        self.rc_ok
            && self.bad_value.is_none()
            && self.set_failure.is_none()
            && self.gates.iter().all(GateOutcome::passed)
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
            _ if self.parsed.unresolved => None,
            [(v, _)] => Some((*v).to_owned()),
            _ => None,
        };
        if let Some(name) = path.strip_prefix("self.gates.") {
            return single(Kind::Gate, name);
        }
        if let Some(name) = path.strip_prefix("self.vars.") {
            return single(Kind::Set, name);
        }
        if path.starts_with("self.parsed.") {
            return self.outer.resolve(path);
        }
        if path.starts_with("self.") {
            return None;
        }
        self.outer.resolve(path)
    }

    fn resolve_set(&self, path: &str) -> Option<BTreeSet<String>> {
        self.outer.resolve_set(path)
    }
}

/// What a parser produced for its gates.
#[derive(Debug, Clone, Copy)]
pub enum ParserRun<'a> {
    /// Its values.
    Values(&'a Values),
    /// It failed: every gate fails with `parser-error`.
    Failed(&'a ParserError),
    /// It did not run (D42): every gate fails with `parser-not-run`.
    NotRun,
    /// It would have read a terminal that was not followed (D193): every gate fails with
    /// `cursor-unresolved`.
    Unresolved,
}

/// Evaluates one parser's gates. References resolve like a contract gate's: `self.gates` and
/// `self.vars` from the step's contract lines, everything else (`self.parsed` included) from
/// `outer`. A name the parser did not expose fails with `missing`.
pub fn evaluate_parser_gates(
    gates: &[GateSpec],
    run: ParserRun,
    parsed: &Parsed,
    outer: &dyn Resolve,
) -> Vec<GateOutcome> {
    let scope = SelfScope { parsed, outer };
    gates
        .iter()
        .map(|gate| {
            let resolved = resolve_gate(gate, &scope);
            let fail = |actual: Option<ParsedValue>, reason| GateOutcome {
                declared: gate.clone(),
                resolved: resolved.clone(),
                actual,
                reason: Some(reason),
                line: None,
            };
            let values = match run {
                ParserRun::Values(v) => v,
                ParserRun::Failed(_) => return fail(None, Reason::ParserError),
                ParserRun::NotRun => return fail(None, Reason::ParserNotRun),
                ParserRun::Unresolved => return fail(None, Reason::CursorUnresolved),
            };
            let Some(value) = values.get(&gate.name) else {
                return fail(None, Reason::Missing);
            };
            let Some(r) = &resolved else {
                return fail(Some(value.clone()), Reason::UnresolvedReference);
            };
            GateOutcome {
                declared: gate.clone(),
                resolved: resolved.clone(),
                actual: Some(value.clone()),
                reason: compare_value(r, value).err(),
                line: None,
            }
        })
        .collect()
}

/// Evaluates a block's step: `rc` is `None` when the process was killed or never ran. Every
/// `::set` line is a var (P0, spec 7.3).
pub fn evaluate(
    gates: &[GateSpec],
    rc_expected: i32,
    rc: Option<i32>,
    parsed: &Parsed,
    outer: &dyn Resolve,
) -> StepEval {
    evaluate_step(gates, rc_expected, rc, parsed, outer, None)
}

/// Evaluates a step. `sets` is a pipeline step's declared names (D38): each must be set exactly
/// once; an undeclared `::set` is a warning, recorded but not exported. `None` is a block.
pub fn evaluate_step(
    gates: &[GateSpec],
    rc_expected: i32,
    rc: Option<i32>,
    parsed: &Parsed,
    outer: &dyn Resolve,
    sets: Option<&[String]>,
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
    let mut set_failure = None;
    let exported = match sets {
        _ if parsed.unresolved => {
            let first = sets.and_then(<[String]>::first);
            set_failure = first.map(|name| (CURSOR_UNRESOLVED, name.clone()));
            Vec::new()
        }
        None => vars.clone(),
        Some(declared) => {
            for (name, _) in &vars {
                if !declared.iter().any(|d| d == name) {
                    warnings.push(("undeclared-set".into(), format!("::set {name}")));
                }
            }
            let mut exported = Vec::new();
            for name in declared {
                match parsed.values(Kind::Set, name).as_slice() {
                    [(v, _)] => exported.push((name.clone(), (*v).to_owned())),
                    [] => {
                        set_failure.get_or_insert(("set-missing", name.clone()));
                    }
                    _ => {
                        set_failure.get_or_insert(("set-duplicate", name.clone()));
                    }
                }
            }
            exported
        }
    };
    // A value with CR or NUL fails its own step and is never exported (D28, D67).
    let (exported, refused): (Vec<_>, Vec<_>) = exported
        .into_iter()
        .partition(|(_, v)| !v.contains('\r') && !v.contains('\0'));
    for (name, _) in refused {
        warnings.push(("var-not-exported".into(), format!("::set {name}")));
    }
    StepEval {
        rc_ok: rc == Some(rc_expected),
        gates: outcomes,
        infos: parsed.of_kind(Kind::Info),
        vars,
        warnings,
        bad_value,
        set_failure,
        exported,
    }
}

fn evaluate_gate(gate: &GateSpec, parsed: &Parsed, scope: &dyn Resolve) -> GateOutcome {
    let found = parsed.values(Kind::Gate, &gate.name);
    let resolved = resolve_gate(gate, scope);
    let fail = |actual: Option<String>, line, reason| GateOutcome {
        declared: gate.clone(),
        resolved: resolved.clone(),
        actual: actual.map(ParsedValue::Text),
        reason: Some(reason),
        line,
    };
    if parsed.unresolved {
        return fail(None, None, Reason::CursorUnresolved);
    }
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
        actual: Some(ParsedValue::Text(value)),
        reason,
        line: Some(line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::parse;

    #[test]
    fn declared_sets_must_occur_once_and_undeclared_ones_are_not_exported() {
        let lines: Vec<String> = ["::set n a=1", "::set n b=2", "::set n b=3", "::set n x=9"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let parsed = parse(&lines, "n");
        let declared = vec!["a".to_owned()];
        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&declared));
        assert_eq!(e.exported, [("a".to_owned(), "1".to_owned())]);
        assert!(e.set_failure.is_none());
        let undeclared: Vec<&str> = e
            .warnings
            .iter()
            .filter(|w| w.0 == "undeclared-set")
            .map(|w| w.1.as_str())
            .collect();
        assert_eq!(undeclared, ["::set b", "::set b", "::set x"]);
        let two = vec!["b".to_owned()];
        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&two));
        assert_eq!(e.set_failure, Some(("set-duplicate", "b".to_owned())));
        assert!(!e.passed());
        let none = vec!["c".to_owned()];
        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&none));
        assert_eq!(e.set_failure, Some(("set-missing", "c".to_owned())));
        let block = evaluate(&[], 0, Some(0), &parsed, &Outer);
        assert_eq!(block.exported.len(), 4);
        assert!(block.set_failure.is_none());
    }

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
    fn a_set_value_with_cr_or_nul_is_never_exported() {
        let lines: Vec<String> = ["::set n v=a\rb", "::set n w=ok"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let parsed = parse(&lines, "n");
        let declared = vec!["v".to_owned(), "w".to_owned()];
        let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, Some(&declared));
        assert_eq!(e.exported, [("w".to_owned(), "ok".to_owned())]);
        assert!(
            e.warnings
                .iter()
                .any(|w| w == &("var-not-exported".to_owned(), "::set v".to_owned()))
        );
        assert!(!e.passed());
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
    fn nothing_of_a_terminal_that_was_not_followed_counts_d193() {
        let lines: Vec<String> = ["::gate n a=1", "::set n v=2"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let mut parsed = parse(&lines, "n");
        parsed.unresolved = true;
        let gates = [
            gate(r#"{"name":"a","ne":"0","waivable":true}"#),
            gate(r#"{"name":"b","eq":"1"}"#),
        ];
        let sets = ["v".to_owned()];
        let e = evaluate_step(&gates, 0, Some(0), &parsed, &Outer, Some(&sets));
        assert_eq!(reasons(&e), [Some("cursor-unresolved"); 2]);
        assert!(e.gates.iter().all(|g| g.actual.is_none()));
        assert_eq!(e.set_failure, Some(("cursor-unresolved", "v".to_owned())));
        assert!(e.rc_ok && e.exported.is_empty() && !e.passed());
        // A block, or a step that declares none, only loses the value.
        for sets in [None, Some(&[][..])] {
            let e = evaluate_step(&[], 0, Some(0), &parsed, &Outer, sets);
            assert!(e.passed() && e.exported.is_empty());
        }
        // A parser script has a pipe of its own, but it cannot refer to what the terminal showed.
        let values = Values::from([("n".to_owned(), ParsedValue::Text("1".into()))]);
        let gates = [
            gate(r#"{"name":"n","eq":"1"}"#),
            gate(r#"{"name":"n","eq":"${self.gates.a}"}"#),
        ];
        let of = |run| -> Vec<_> {
            let outcomes = evaluate_parser_gates(&gates, run, &parsed, &Outer);
            outcomes
                .iter()
                .map(|g| g.reason.map(Reason::code))
                .collect()
        };
        assert_eq!(
            of(ParserRun::Values(&values)),
            [None, Some("unresolved-reference")]
        );
        assert_eq!(of(ParserRun::Unresolved), [Some("cursor-unresolved"); 2]);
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
