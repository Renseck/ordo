//! `terraform-plan` (spec 10.7; D44, D76, D77, D78): the JSON of `terraform show -json <plan>`,
//! held in memory only. The values are counts and address sets; nothing else of the JSON (which
//! can hold sensitive values in plain text, V21) leaves this function, and no error message
//! quotes it.

use std::collections::BTreeSet;

use ordo_model::ParsedValue;
use serde_json::{Map, Value};

use super::{ParserError, Values, err};

/// The values this parser exposes (D39).
pub const VALUE_NAMES: [&str; 13] = [
    "tf.add",
    "tf.change",
    "tf.destroy",
    "tf.replace",
    "tf.forget",
    "tf.import",
    "tf.outputs_changed",
    "tf.drift",
    "tf.no_changes",
    "tf.addresses.destroy",
    "tf.addresses.replace",
    "tf.addresses.change",
    "tf.addresses.drift",
];

/// Whether `name` is one of this parser's set values (D78).
pub fn is_set_value(name: &str) -> bool {
    name.starts_with("tf.addresses.")
}

/// `format_version` major 1 with minor 2 or higher (D77).
fn check_format(top: &Map<String, Value>) -> Result<(), ParserError> {
    let Some(Value::String(v)) = top.get("format_version") else {
        return err("format_version is missing or not a string");
    };
    let mut parts = v.split('.');
    let major = parts.next().and_then(|p| p.parse::<u64>().ok());
    let minor = parts.next().and_then(|p| p.parse::<u64>().ok());
    match (major, minor, parts.next()) {
        (Some(1), Some(m), None) if m >= 2 => Ok(()),
        _ => err("format_version is not 1.x with x >= 2 (D77)"),
    }
}

/// `errored` and `complete` are required booleans; an errored or incomplete plan, or one with
/// deferred changes, is a parser error (D77).
fn check_status(top: &Map<String, Value>) -> Result<(), ParserError> {
    for (key, good) in [("errored", false), ("complete", true)] {
        match top.get(key) {
            Some(Value::Bool(b)) if *b == good => {}
            Some(Value::Bool(_)) => {
                return err(format!("the plan has {key} = {} (D77)", !good));
            }
            _ => return err(format!("{key} is missing or not a boolean (D77)")),
        }
    }
    match top.get("deferred_changes") {
        None => Ok(()),
        Some(Value::Array(a)) if a.is_empty() => Ok(()),
        Some(Value::Array(_)) => err("the plan has deferred changes (D77)"),
        Some(_) => err("deferred_changes is not an array"),
    }
}

/// An absent array is empty (D76); a present field must be an array.
fn array<'a>(top: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], ParserError> {
    match top.get(key) {
        None => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        Some(_) => err(format!("{key} is not an array (D76)")),
    }
}

fn actions(change: Option<&Value>, what: &str, i: usize) -> Result<Vec<String>, ParserError> {
    let Some(Value::Array(list)) = change.and_then(|c| c.get("actions")) else {
        return err(format!("{what}[{i}]: actions is missing or not an array"));
    };
    list.iter()
        .map(|a| a.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| ParserError(format!("{what}[{i}]: an action is not a string")))
}

/// One entry of `resource_changes` or `resource_drift`: its address, actions and whether it has
/// an `importing` object.
fn entry(v: &Value, what: &str, i: usize) -> Result<(String, Vec<String>, bool), ParserError> {
    let Some(obj) = v.as_object() else {
        return err(format!("{what}[{i}] is not an object (D76)"));
    };
    let Some(Value::String(address)) = obj.get("address") else {
        return err(format!(
            "{what}[{i}]: address is missing or not a string (D76)"
        ));
    };
    let change = obj.get("change");
    if !change.is_some_and(Value::is_object) {
        return err(format!("{what}[{i}]: change is missing or not an object"));
    }
    let importing = match change.and_then(|c| c.get("importing")) {
        None => false,
        Some(Value::Object(_)) => true,
        Some(_) => return err(format!("{what}[{i}]: importing is not an object")),
    };
    Ok((address.clone(), actions(change, what, i)?, importing))
}

#[derive(Default)]
struct Counts {
    add: u64,
    change: u64,
    destroy: u64,
    replace: u64,
    forget: u64,
    import: u64,
    other_change: bool,
    destroy_addr: BTreeSet<String>,
    replace_addr: BTreeSet<String>,
    change_addr: BTreeSet<String>,
}

fn count_change(c: &mut Counts, address: String, actions: &[String]) -> Result<(), ParserError> {
    let a: Vec<&str> = actions.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["create"] => c.add += 1,
        ["update"] => {
            c.change += 1;
            c.change_addr.insert(address);
        }
        ["delete"] => {
            c.destroy += 1;
            c.destroy_addr.insert(address);
        }
        ["delete", "create"] | ["create", "delete"] => {
            c.replace += 1;
            c.replace_addr.insert(address);
        }
        ["forget"] => c.forget += 1,
        ["no-op"] | ["read"] => return Ok(()),
        _ => return err("an action list ordo does not know (spec 10.7)"),
    }
    c.other_change = true;
    Ok(())
}

/// `output_changes` is an object of output name to a change with `actions` (the documented
/// JSON format); absent means none (D76). Returns how many are not `["no-op"]`.
fn outputs_changed(top: &Map<String, Value>) -> Result<u64, ParserError> {
    let outputs = match top.get("output_changes") {
        None => return Ok(0),
        Some(Value::Object(o)) => o,
        Some(_) => return err("output_changes is not an object (D76)"),
    };
    let mut n = 0;
    for (i, change) in outputs.values().enumerate() {
        if !change.is_object() {
            return err(format!("output_changes[{i}] is not an object"));
        }
        if actions(Some(change), "output_changes", i)? != ["no-op"] {
            n += 1;
        }
    }
    Ok(n)
}

/// Parses the JSON of `terraform show -json` of a saved plan.
pub fn parse(json: &[u8]) -> Result<Values, ParserError> {
    let top: Value = serde_json::from_slice(json)
        .map_err(|e| ParserError(format!("not JSON: line {} column {}", e.line(), e.column())))?;
    let Some(top) = top.as_object() else {
        return err("the JSON is not an object");
    };
    check_format(top)?;
    check_status(top)?;
    let mut c = Counts::default();
    for (i, v) in array(top, "resource_changes")?.iter().enumerate() {
        let (address, actions, importing) = entry(v, "resource_changes", i)?;
        if importing {
            c.import += 1;
        }
        count_change(&mut c, address, &actions)?;
    }
    let mut drift = BTreeSet::new();
    for (i, v) in array(top, "resource_drift")?.iter().enumerate() {
        let (address, _, _) = entry(v, "resource_drift", i)?;
        drift.insert(address);
    }
    let drift_n = array(top, "resource_drift")?.len() as u64;
    let outputs = outputs_changed(top)?;
    let no_changes = !c.other_change && outputs == 0 && drift_n == 0 && c.import == 0;
    let mut v = Values::new();
    let text = |n: u64| ParsedValue::Text(n.to_string());
    for (k, n) in [
        ("tf.add", c.add),
        ("tf.change", c.change),
        ("tf.destroy", c.destroy),
        ("tf.replace", c.replace),
        ("tf.forget", c.forget),
        ("tf.import", c.import),
        ("tf.outputs_changed", outputs),
        ("tf.drift", drift_n),
    ] {
        v.insert(k.into(), text(n));
    }
    v.insert(
        "tf.no_changes".into(),
        ParsedValue::Text(no_changes.to_string()),
    );
    for (k, s) in [
        ("tf.addresses.destroy", c.destroy_addr),
        ("tf.addresses.replace", c.replace_addr),
        ("tf.addresses.change", c.change_addr),
        ("tf.addresses.drift", drift),
    ] {
        v.insert(k.into(), ParsedValue::Set(s));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/parsers/terraform-1.16.4/"
    );

    fn fixture(name: &str) -> Values {
        let bytes = std::fs::read(format!("{DIR}{name}")).unwrap_or_else(|e| panic!("{e}"));
        parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn text(v: &Values, k: &str) -> String {
        match v.get(k) {
            Some(ParsedValue::Text(t)) => t.clone(),
            other => panic!("{k}: {other:?}"),
        }
    }

    fn set(v: &Values, k: &str) -> Vec<String> {
        match v.get(k) {
            Some(ParsedValue::Set(s)) => s.iter().cloned().collect(),
            other => panic!("{k}: {other:?}"),
        }
    }

    /// add change destroy replace forget import outputs_changed drift no_changes
    fn row(v: &Values) -> Vec<String> {
        [
            "tf.add",
            "tf.change",
            "tf.destroy",
            "tf.replace",
            "tf.forget",
            "tf.import",
            "tf.outputs_changed",
            "tf.drift",
            "tf.no_changes",
        ]
        .iter()
        .map(|k| text(v, k))
        .collect()
    }

    #[test]
    fn every_plan_fixture_counts_as_its_plan_text_says() {
        for (name, want) in [
            ("01-create-show.json", "5 0 0 0 0 0 1 0 false"),
            ("02-noop-show.json", "0 0 0 0 0 0 0 0 true"),
            (
                "03-update-replace-delete-output-show.json",
                "0 1 1 1 0 0 1 0 false",
            ),
            ("04-forget-show.json", "0 0 0 0 1 0 0 0 false"),
            ("05-import-show.json", "0 1 0 0 0 1 0 0 false"),
            ("06-refresh-only-show.json", "0 0 0 0 0 0 0 0 true"),
            ("07-drift-show.json", "1 0 0 0 0 0 0 1 false"),
            ("07-drift-refresh-only-show.json", "0 0 0 0 0 0 0 1 false"),
        ] {
            let v = fixture(name);
            assert_eq!(row(&v).join(" "), want, "{name}");
        }
        let v = fixture("03-update-replace-delete-output-show.json");
        assert_eq!(set(&v, "tf.addresses.destroy"), ["terraform_data.deleted"]);
        assert_eq!(set(&v, "tf.addresses.replace"), ["terraform_data.replaced"]);
        assert_eq!(set(&v, "tf.addresses.change"), ["terraform_data.updated"]);
        let d = fixture("07-drift-refresh-only-show.json");
        assert_eq!(set(&d, "tf.addresses.drift"), ["local_file.drifted"]);
    }

    #[test]
    fn no_value_carries_the_sensitive_fixture_value() {
        for name in [
            "01-create-show.json",
            "03-update-replace-delete-output-show.json",
        ] {
            let raw =
                std::fs::read_to_string(format!("{DIR}{name}")).unwrap_or_else(|e| panic!("{e}"));
            assert!(
                raw.contains("DUMMY-VALUE-NOT-A-SECRET"),
                "{name}: the fixture holds it"
            );
            let v = fixture(name);
            assert!(!format!("{v:?}").contains("DUMMY"), "{name}");
        }
    }

    fn plan(extra: &str) -> String {
        format!(r#"{{"format_version":"1.2","errored":false,"complete":true{extra}}}"#)
    }

    #[test]
    fn partial_plans_and_unknown_shapes_are_parser_errors() {
        assert!(parse(plan("").as_bytes()).is_ok());
        for bad in [
            "not json".to_owned(),
            "[]".to_owned(),
            plan("").replace("1.2", "1.1"),
            plan("").replace("1.2", "2.0"),
            plan("").replace("1.2", "1.2.1"),
            plan("").replace(r#""errored":false"#, r#""errored":true"#),
            plan("").replace(r#""complete":true"#, r#""complete":false"#),
            plan("").replace(r#","complete":true"#, ""),
            plan(r#","deferred_changes":[{}]"#),
            plan(r#","resource_changes":{}"#),
            plan(r#","resource_changes":[{"change":{"actions":["create"]}}]"#),
            plan(r#","resource_changes":[{"address":"a","change":{"actions":["move"]}}]"#),
            plan(
                r#","resource_changes":[{"address":"a","change":{"actions":["create"],"importing":1}}]"#,
            ),
            plan(r#","resource_drift":[{"address":"a"}]"#),
            plan(r#","output_changes":[]"#),
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(parse(plan(r#","deferred_changes":[]"#).as_bytes()).is_ok());
    }

    #[test]
    fn an_import_with_no_op_actions_is_a_change() {
        let v = parse(
            plan(r#","resource_changes":[{"address":"a","change":{"actions":["no-op"],"importing":{"id":"x"}}}]"#)
                .as_bytes(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&v, "tf.import"), "1");
        assert_eq!(text(&v, "tf.no_changes"), "false");
    }

    #[test]
    fn errors_never_quote_the_input() {
        let e = parse(
            plan(r#","resource_changes":[{"address":"SECRETISH","change":{"actions":["SECRETISH"]}}]"#)
                .as_bytes(),
        )
        .err()
        .unwrap_or_else(|| panic!("an unknown action is an error"));
        assert!(!e.0.contains("SECRETISH"), "{e}");
    }
}
