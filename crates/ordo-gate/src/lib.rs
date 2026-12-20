//! ordo-gate: contract-line parsing, comparators, references and step evaluation (spec section
//! 10, decision D8) and the closed parser set (section 10.7).

pub mod compare;
pub mod contract;
pub mod eval;
pub mod parsers;
pub mod refs;

use ordo_model::pipeline::ParserKind;
use ordo_model::{GateSpec, SetOperand};

/// Name prefixes reserved for parsers; contract gates may not use them.
pub const RESERVED_PREFIXES: &[&str] = &["ansible.", "tf.", "tf_apply."];

/// Checks a contract gate's declaration (spec sections 6.8 and 7.2): name grammar, no reserved
/// prefix, exactly one comparator, one or two bounds, one set key, regexes that compile.
pub fn check_contract_gate(gate: &GateSpec) -> Result<(), String> {
    let name = &gate.name;
    if !contract::valid_name(name) {
        return Err(format!("gate {name:?}: names match [a-z][a-z0-9_.]*"));
    }
    if let Some(p) = RESERVED_PREFIXES.iter().find(|p| name.starts_with(**p)) {
        return Err(format!(
            "gate {name}: the prefix {p} is reserved for parsers"
        ));
    }
    check_comparators(gate)
}

/// Checks a parser gate's declaration (spec 10.7, D40, D78): a name the parser exposes, the
/// comparator rules of a contract gate, and a `set` comparator exactly when the value is a set.
pub fn check_parser_gate(parser: ParserKind, gate: &GateSpec) -> Result<(), String> {
    let name = &gate.name;
    if !parsers::valid_value_name(parser, name) {
        return Err(format!(
            "gate {name}: {} exposes no value of that name (D40)",
            parser.as_str()
        ));
    }
    check_comparators(gate)?;
    let set = gate.set.is_some();
    if parsers::is_set_value(name) && !set {
        return Err(format!(
            "gate {name}: a parser set is compared with a set comparator (D78)"
        ));
    }
    if !parsers::is_set_value(name) && set {
        return Err(format!("gate {name}: not a set; use eq, ne, int or match"));
    }
    Ok(())
}

/// Every `${...}` path in a gate's operands, with whether it stands as a whole `set` operand
/// (`set = { eq = "${path}" }`, or a rotation's `base`/`removed`): the only place a parser set
/// may be referenced (D78).
pub fn reference_sites(gate: &GateSpec) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let whole_ops: Vec<&SetOperand> = gate
        .set
        .iter()
        .flat_map(|s| {
            [&s.eq, &s.subset, &s.superset]
                .into_iter()
                .flatten()
                .chain(s.rotation.iter().flat_map(|r| [&r.base, &r.removed]))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut whole = std::collections::BTreeMap::<String, usize>::new();
    for op in whole_ops {
        if let SetOperand::Text(t) = op
            && let Some(p) = compare::whole_reference(t)
        {
            *whole.entry(p.to_owned()).or_default() += 1;
        }
    }
    let all = refs::paths(gate);
    for p in &all {
        // Whole only when every occurrence of the path in this gate is a whole set operand.
        let total = all.iter().filter(|q| *q == p).count();
        out.push((p.clone(), whole.get(p) == Some(&total)));
    }
    out
}

fn check_comparators(gate: &GateSpec) -> Result<(), String> {
    let name = &gate.name;
    let comparators = gate.comparators();
    if comparators.len() != 1 {
        return Err(format!(
            "gate {name}: exactly one comparator (eq, ne, int, time, set, match); found {}",
            if comparators.is_empty() {
                "none".to_owned()
            } else {
                comparators.join(", ")
            }
        ));
    }
    if let Some(b) = &gate.int {
        let n = [&b.eq, &b.ne, &b.lt, &b.le, &b.gt, &b.ge]
            .iter()
            .filter(|x| x.is_some())
            .count();
        if !(1..=2).contains(&n) {
            return Err(format!("gate {name}: int takes one or two bounds"));
        }
    }
    if let Some(b) = &gate.time {
        let n = [&b.eq, &b.lt, &b.le, &b.gt, &b.ge]
            .iter()
            .filter(|x| x.is_some())
            .count();
        if !(1..=2).contains(&n) {
            return Err(format!("gate {name}: time takes one or two bounds"));
        }
    }
    if let Some(s) = &gate.set {
        let n = [
            s.eq.is_some(),
            s.subset.is_some(),
            s.superset.is_some(),
            s.empty.is_some(),
            s.rotation.is_some(),
        ]
        .iter()
        .filter(|k| **k)
        .count();
        if n != 1 {
            return Err(format!(
                "gate {name}: set takes one of eq, subset, superset, empty, rotation"
            ));
        }
        if let Some(r) = &s.rotation {
            regex::Regex::new(&r.added_match)
                .map_err(|e| format!("gate {name}: added_match: {e}"))?;
        }
    }
    if let Some(p) = &gate.matches {
        regex::Regex::new(p).map_err(|e| format!("gate {name}: match: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(json: &str) -> Result<(), String> {
        let g: GateSpec = serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}"));
        check_contract_gate(&g)
    }

    #[test]
    fn declarations_are_checked() {
        assert!(check(r#"{"name":"avail_b","int":{"ge":1}}"#).is_ok());
        for bad in [
            r#"{"name":"Avail","eq":"1"}"#,
            r#"{"name":"tf.add","eq":"1"}"#,
            r#"{"name":"a"}"#,
            r#"{"name":"a","eq":"1","ne":"2"}"#,
            r#"{"name":"a","int":{}}"#,
            r#"{"name":"a","time":{"lt":"x","le":"y","gt":"z"}}"#,
            r#"{"name":"a","set":{}}"#,
            r#"{"name":"a","match":"("}"#,
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
