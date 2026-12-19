//! Input values (spec 7.4, 7.5; D35): every input is required and has no default; values an
//! agent gives are fixed; the rest are asked for in the operator client. A value is validated
//! against its type and rendered to the text the preamble (`ORDO_INPUT_<NAME>`), display
//! templating and references use.

use std::collections::BTreeMap;

use ordo_model::pipeline::{InputSpec, InputType, InputValue, Pipeline};
use regex::Regex;

use crate::defs::{Tree, glob_paths};

/// The values of a glob choice: the basenames of the matched paths, sorted by byte order,
/// without duplicates (D32).
pub fn glob_choices(glob: &str, tree: &dyn Tree) -> Result<Vec<String>, String> {
    let mut values: Vec<String> = glob_paths(tree, glob)?
        .into_iter()
        .map(|p| p.rsplit('/').next().unwrap_or_default().to_owned())
        .collect();
    values.sort();
    values.dedup();
    Ok(values)
}

/// The discovered values of every glob choice input, by input name. Choices commands are not
/// run here (D36: only the operator client's input form runs them).
pub fn discover(p: &Pipeline, tree: &dyn Tree) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut found = BTreeMap::new();
    for (name, spec) in &p.inputs {
        let Some(glob) = spec.choices.as_ref().and_then(|c| c.glob.as_deref()) else {
            continue;
        };
        let values = glob_choices(glob, tree).map_err(|e| format!("inputs.{name}: {e}"))?;
        found.insert(name.clone(), values);
    }
    Ok(found)
}

/// Splits a command-line `k=v` at the first `=`.
pub fn parse_pair(arg: &str) -> Result<(String, String), String> {
    let Some((k, v)) = arg.split_once('=') else {
        return Err(format!("--input {arg:?}: expected <name>=<value>"));
    };
    if k.is_empty() {
        return Err(format!("--input {arg:?}: the name is empty"));
    }
    Ok((k.to_owned(), v.to_owned()))
}

fn text(value: &InputValue) -> Option<String> {
    match value {
        InputValue::Text(t) => Some(t.clone()),
        InputValue::Bool(b) => Some(b.to_string()),
        InputValue::Int(i) => Some(i.to_string()),
        InputValue::List(_) => None,
    }
}

/// Validates one value of input `name` and returns its rendered text. `choices` are the
/// discovered values of a choice input.
pub fn validate(
    name: &str,
    spec: &InputSpec,
    value: &InputValue,
    choices: Option<&[String]>,
) -> Result<String, String> {
    let what = format!("inputs.{name}");
    let Some(rendered) = text(value) else {
        return Err(format!("{what}: a list is only for multi choices"));
    };
    if rendered.contains('\0') || rendered.contains('\r') {
        return Err(format!("{what}: the value contains NUL or CR (D21)"));
    }
    match spec.input_type {
        InputType::Bool if matches!(rendered.as_str(), "true" | "false") => Ok(rendered),
        InputType::Bool => Err(format!("{what}: expected true or false")),
        InputType::Int if ordo_gate::compare::parse_int(&rendered).is_some() => Ok(rendered),
        InputType::Int => Err(format!("{what}: expected a decimal i64")),
        InputType::String => {
            let pattern = spec.pattern.as_deref().unwrap_or_default();
            let re = Regex::new(&format!("^(?:{pattern})$"))
                .map_err(|e| format!("{what}: pattern: {e}"))?;
            if re.is_match(&rendered) {
                Ok(rendered)
            } else {
                Err(format!("{what}: {rendered:?} does not match {pattern:?}"))
            }
        }
        InputType::Choice => {
            let known = choices.unwrap_or_default();
            if known.iter().any(|c| c == &rendered) {
                Ok(rendered)
            } else {
                Err(format!(
                    "{what}: {rendered:?} is not one of: {}",
                    known.join(", ")
                ))
            }
        }
    }
}

/// Validates the values given (by an agent's start request or `--input`): every name must be
/// an input, every value valid. Missing inputs are not an error here: the operator client asks
/// for them (D35). Returns the rendered values by name.
pub fn check_given(
    p: &Pipeline,
    given: &BTreeMap<String, InputValue>,
    choices: &BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let mut out = BTreeMap::new();
    let mut errors = Vec::new();
    for (name, value) in given {
        let Some(spec) = p.inputs.get(name) else {
            errors.push(format!(
                "inputs.{name}: pipeline {} has no such input",
                p.id
            ));
            continue;
        };
        let known = choices.get(name).map(Vec::as_slice);
        match validate(name, spec, value, known) {
            Ok(v) => {
                out.insert(name.clone(), v);
            }
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

/// The inputs of `p` that `given` lacks, in name order.
pub fn missing<'a>(p: &'a Pipeline, given: &BTreeMap<String, String>) -> Vec<&'a str> {
    p.inputs
        .keys()
        .filter(|n| !given.contains_key(*n))
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defs::{Entry, EntryKind};

    struct Dirs;

    impl Tree for Dirs {
        fn list(&self, _prefix: &str) -> Result<Vec<Entry>, String> {
            Ok(["stacks/net", "stacks/app", "stacks/readme.md"]
                .iter()
                .map(|p| Entry {
                    path: (*p).to_owned(),
                    kind: if p.ends_with(".md") {
                        EntryKind::File
                    } else {
                        EntryKind::Dir
                    },
                })
                .collect())
        }
        fn read(&self, _path: &str) -> Result<(Vec<u8>, Option<String>), String> {
            Err("no".into())
        }
        fn case_insensitive(&self) -> bool {
            false
        }
    }

    const PIPE: &str = "schema = 1\nid = \"x\"\nkind = \"pipeline\"\ntitle = \"t\"\n[inputs.stack]\ntype = \"choice\"\nchoices.glob = \"stacks/*/\"\n[inputs.tag]\ntype = \"string\"\npattern = '[a-z]+'\n[inputs.on]\ntype = \"bool\"\n[inputs.n]\ntype = \"int\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"approve\"\n";

    fn pipe() -> Pipeline {
        crate::pipeline_from_toml("x.toml", PIPE).unwrap_or_else(|e| panic!("{e}"))
    }

    fn given(pairs: &[(&str, InputValue)]) -> BTreeMap<String, InputValue> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn glob_choices_are_basenames_of_directories_sorted() {
        let found = discover(&pipe(), &Dirs).unwrap_or_default();
        assert_eq!(found["stack"], vec!["app", "net"]);
    }

    #[test]
    fn values_are_validated_by_type_and_rendered() {
        let p = pipe();
        let found = discover(&p, &Dirs).unwrap_or_default();
        let ok = given(&[
            ("stack", InputValue::Text("net".into())),
            ("tag", InputValue::Text("abc".into())),
            ("on", InputValue::Bool(true)),
            ("n", InputValue::Int(-3)),
        ]);
        let rendered = check_given(&p, &ok, &found).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(rendered["on"], "true");
        assert_eq!(rendered["n"], "-3");
        assert!(missing(&p, &rendered).is_empty());
        for (k, v) in [
            ("stack", InputValue::Text("db".into())),
            ("tag", InputValue::Text("abc1".into())),
            ("on", InputValue::Text("yes".into())),
            ("n", InputValue::Text("1.5".into())),
            ("tag", InputValue::Text("a\rb".into())),
            ("tag", InputValue::List(vec!["a".into()])),
            ("nope", InputValue::Text("x".into())),
        ] {
            assert!(
                check_given(&p, &given(&[(k, v.clone())]), &found).is_err(),
                "{k} {v:?}"
            );
        }
        let partial = check_given(&p, &given(&[("n", InputValue::Text("7".into()))]), &found)
            .unwrap_or_default();
        assert_eq!(missing(&p, &partial), vec!["on", "stack", "tag"]);
    }

    #[test]
    fn a_pair_splits_at_the_first_equals_sign() {
        assert_eq!(
            parse_pair("a=b=c").ok(),
            Some(("a".to_owned(), "b=c".to_owned()))
        );
        assert!(parse_pair("ab").is_err() && parse_pair("=x").is_err());
    }
}
