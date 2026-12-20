//! ordo-gate: contract-line parsing, comparators, references and step evaluation (spec section
//! 10, decision D8) and the closed parser set (section 10.7).

pub mod compare;
pub mod contract;
pub mod eval;
pub mod parsers;
pub mod refs;

use ordo_model::GateSpec;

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
