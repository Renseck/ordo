//! `terraform-apply` (spec 10.7; D81): the one `Apply complete! Resources:` line of the step's
//! normalised stdout, in a form the Terraform 1.16.4 fixtures show (V8).

use ordo_model::ParsedValue;

use super::{ParserError, Values, err};

const PREFIX: &str = "Apply complete! Resources: ";

/// The values this parser can expose (D39). `tf_apply.forgotten` has no form at 1.16.4: a gate
/// on it fails with reason `missing` (D81).
pub const VALUE_NAMES: [&str; 5] = [
    "tf_apply.added",
    "tf_apply.changed",
    "tf_apply.destroyed",
    "tf_apply.imported",
    "tf_apply.forgotten",
];

fn count(field: &str, unit: &str) -> Option<u64> {
    let n = field.strip_suffix(unit)?.strip_suffix(' ')?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// `N added, N changed, N destroyed.` or `N imported, N added, N changed, N destroyed.`; an
/// absent `imported` part means 0 (D81: fixtures 01-03 against 05).
fn form(rest: &str) -> Option<[u64; 4]> {
    let body = rest.strip_suffix('.')?;
    let fields: Vec<&str> = body.split(", ").collect();
    let (imported, tail) = match fields.as_slice() {
        [i, a, c, d] => (count(i, "imported")?, [*a, *c, *d]),
        [a, c, d] => (0, [*a, *c, *d]),
        _ => return None,
    };
    Some([
        imported,
        count(tail[0], "added")?,
        count(tail[1], "changed")?,
        count(tail[2], "destroyed")?,
    ])
}

/// Parses the apply summary: exactly one line beginning `Apply complete! Resources:`, matching
/// one of the 1.16.4 forms; anything else (a `forgotten` part included) is a parser error.
pub fn parse(lines: &[String]) -> Result<Values, ParserError> {
    let found: Vec<(usize, &String)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with(PREFIX.trim_end()))
        .collect();
    let (i, line) = match found.as_slice() {
        [one] => *one,
        [] => return err("no `Apply complete! Resources:` line"),
        more => {
            return err(format!(
                "{} `Apply complete! Resources:` lines; exactly one expected",
                more.len()
            ));
        }
    };
    let Some([imported, added, changed, destroyed]) =
        line.trim_end().strip_prefix(PREFIX).and_then(form)
    else {
        return err(format!(
            "line {}: not a Terraform 1.16.4 apply summary (`N added, N changed, N destroyed.`, \
             optionally preceded by `N imported, `)",
            i + 1
        ));
    };
    let mut v = Values::new();
    for (name, n) in [
        ("tf_apply.added", added),
        ("tf_apply.changed", changed),
        ("tf_apply.destroyed", destroyed),
        ("tf_apply.imported", imported),
    ] {
        v.insert(name.into(), ParsedValue::Text(n.to_string()));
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

    /// A fixture as the step's stream: decoded, `ESC[...m` stripped as normaliser v1 does.
    fn fixture(name: &str) -> Vec<String> {
        let text = std::fs::read_to_string(format!("{DIR}{name}"))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let re = regex::Regex::new("\x1b\\[[0-9;]*m").unwrap_or_else(|e| panic!("{e}"));
        re.replace_all(&text, "")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn counts(v: &Values) -> [String; 4] {
        ["added", "changed", "destroyed", "imported"].map(|k| {
            match v.get(&format!("tf_apply.{k}")) {
                Some(ParsedValue::Text(t)) => t.clone(),
                other => panic!("{k}: {other:?}"),
            }
        })
    }

    #[test]
    fn every_apply_fixture_parses() {
        for (name, want) in [
            ("01-create-apply.txt", ["5", "0", "0", "0"]),
            ("02-noop-apply.txt", ["0", "0", "0", "0"]),
            (
                "03-update-replace-delete-output-apply.txt",
                ["1", "1", "2", "0"],
            ),
            ("04-forget-apply.txt", ["0", "0", "0", "0"]),
            ("05-import-apply.txt", ["0", "1", "0", "1"]),
            ("06-refresh-only-apply.txt", ["0", "0", "0", "0"]),
            ("07-create-apply.txt", ["1", "0", "0", "0"]),
        ] {
            let v = parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(counts(&v), want, "{name}");
            assert!(!v.contains_key("tf_apply.forgotten"), "{name}");
        }
    }

    #[test]
    fn other_forms_are_parser_errors() {
        for bad in [
            "",
            "Apply complete! Resources: 1 added, 0 changed, 0 destroyed.\nApply complete! Resources: 1 added, 0 changed, 0 destroyed.",
            "Apply complete! Resources: 1 added, 0 changed, 0 destroyed, 1 forgotten.",
            "Apply complete! Resources: 1 added, 0 changed.",
            "Apply complete! Resources: x added, 0 changed, 0 destroyed.",
            "Apply complete! Resources: 1 added, 0 changed, 0 destroyed",
            "Apply complete! Resources: 1 added,  0 changed, 0 destroyed.",
            "Apply complete! Resources: 0 added, 1 imported, 0 changed, 0 destroyed.",
        ] {
            let lines: Vec<String> = bad.lines().map(str::to_owned).collect();
            assert!(parse(&lines).is_err(), "{bad:?}");
        }
    }
}
