//! Display templating (spec 7.1): `{{ inputs.<n> }}` and `{{ run.id }}` in `title`, `locks`,
//! `opens`, `closes` and `no_gates`, never in executable text (hard rule 5). Lock and
//! obligation names are checked after templating (section 11.7).

use std::collections::{BTreeMap, BTreeSet};

/// The template paths in `text`, in order; an error for an unterminated `{{` or an empty path.
pub fn paths(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        if path.is_empty() {
            return Err(format!("{text:?}: an empty {{{{ }}}}"));
        }
        out.push(path.to_owned());
        rest = &after[end + 2..];
    }
    Ok(out)
}

/// Checks a template at load: every path is `run.id` or `inputs.<n>` of a declared input.
pub fn check(text: &str, inputs: &BTreeSet<&str>) -> Result<(), String> {
    for path in paths(text)? {
        if path == "run.id" {
            continue;
        }
        let known = path
            .strip_prefix("inputs.")
            .is_some_and(|n| inputs.contains(n));
        if !known {
            return Err(format!(
                "{text:?}: {{{{ {path} }}}} is not run.id or a declared input"
            ));
        }
    }
    Ok(())
}

/// Renders a template with the run's inputs (their rendered text) and id.
pub fn render(
    text: &str,
    inputs: &BTreeMap<String, String>,
    run_id: &str,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(format!("{text:?}: an unterminated {{{{"));
        };
        let path = after[..end].trim();
        let value = match path.strip_prefix("inputs.") {
            _ if path == "run.id" => run_id,
            Some(n) => inputs
                .get(n)
                .map(String::as_str)
                .ok_or_else(|| format!("{text:?}: no value for input {n}"))?,
            None => return Err(format!("{text:?}: {{{{ {path} }}}} is not known")),
        };
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_render_inputs_and_the_run_id() {
        let inputs = BTreeMap::from([("stack".to_owned(), "net".to_owned())]);
        assert_eq!(
            render("tfstate:{{ inputs.stack }}", &inputs, "r-1").as_deref(),
            Ok("tfstate:net")
        );
        assert_eq!(
            render("{{run.id}} / {{ inputs.stack }}!", &inputs, "r-1").as_deref(),
            Ok("r-1 / net!")
        );
        assert!(render("{{ inputs.other }}", &inputs, "r").is_err());
        assert!(render("{{ env.HOME }}", &inputs, "r").is_err());
        assert!(render("{{ inputs.stack", &inputs, "r").is_err());
        assert_eq!(
            render("no templates", &inputs, "r").as_deref(),
            Ok("no templates")
        );
    }

    #[test]
    fn checks_at_load_name_declared_inputs_only() {
        let inputs = BTreeSet::from(["stack"]);
        assert!(check("a {{ inputs.stack }} {{ run.id }}", &inputs).is_ok());
        assert!(check("{{ inputs.x }}", &inputs).is_err());
        assert!(check("{{ }}", &inputs).is_err());
        assert!(check("{{ run.id", &inputs).is_err());
    }
}
