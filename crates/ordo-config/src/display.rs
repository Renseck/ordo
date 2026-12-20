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

/// Renders lock (or obligation) names and checks them after templating (section 11.7): the
/// name grammar, and for locks a pattern in `resources.allowed`. An invalid name fails the step
/// that locks it, before anything is spawned.
pub fn lock_names(
    templates: &[String],
    inputs: &BTreeMap<String, String>,
    run_id: &str,
    allowed: &[String],
) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(templates.len());
    for t in templates {
        let name = render(t, inputs, run_id)?;
        if !ordo_store::locks::valid_name(&name) {
            return Err(format!(
                "lock {name:?} (from {t:?}) is not a valid name ([A-Za-z0-9._:-]+, at most 128)"
            ));
        }
        if !allowed
            .iter()
            .any(|p| ordo_store::locks::pattern_matches(p, &name))
        {
            return Err(format!(
                "lock {name:?} (from {t:?}) matches no pattern in resources.allowed"
            ));
        }
        out.push(name);
    }
    Ok(out)
}

/// Renders an obligation name and checks it after templating (section 11.7, D90): the name
/// grammar only; obligation names need no pattern in `resources.allowed`.
pub fn obligation_name(
    template: &str,
    inputs: &BTreeMap<String, String>,
    run_id: &str,
) -> Result<String, String> {
    let name = render(template, inputs, run_id)?;
    if !ordo_store::locks::valid_name(&name) {
        return Err(format!(
            "obligation {name:?} (from {template:?}) is not a valid name ([A-Za-z0-9._:-]+, at most 128)"
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lock_names_are_checked_after_templating() {
        let inputs = BTreeMap::from([("stack".to_owned(), "net".to_owned())]);
        let bad = BTreeMap::from([("stack".to_owned(), "a b".to_owned())]);
        let allowed = vec!["tfstate:*".to_owned()];
        let t = vec!["tfstate:{{ inputs.stack }}".to_owned()];
        assert_eq!(
            lock_names(&t, &inputs, "r", &allowed).ok(),
            Some(vec!["tfstate:net".to_owned()])
        );
        assert!(lock_names(&t, &bad, "r", &allowed).is_err());
        let other = vec!["host:{{ inputs.stack }}".to_owned()];
        assert!(lock_names(&other, &inputs, "r", &allowed).is_err());
    }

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
