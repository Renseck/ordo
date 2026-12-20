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
        found.insert(name.clone(), checked_choices(name, spec, values)?);
    }
    Ok(found)
}

/// The empty-set marker of the input form, refused as a choice value (D89).
pub const EMPTY_SET: &str = "-";

/// Discovered choice values as they may be offered (D89, spec 7.5): `-` is refused as a value,
/// and a multi choice's value containing whitespace is refused, naming it.
pub fn checked_choices(
    name: &str,
    spec: &InputSpec,
    values: Vec<String>,
) -> Result<Vec<String>, String> {
    if values.iter().any(|v| v == EMPTY_SET) {
        return Err(format!(
            "inputs.{name}: {EMPTY_SET:?} is not allowed as a choice value (D89)"
        ));
    }
    let spaced = values.iter().find(|v| v.chars().any(char::is_whitespace));
    if let (true, Some(v)) = (spec.multi, spaced) {
        return Err(format!(
            "inputs.{name}: the multi choice value {v:?} contains whitespace"
        ));
    }
    Ok(values)
}

/// The values given on the command line (`--input k=v`, repeated): a multi choice collects
/// every `k=` into a set, and `k=` given once alone is the empty set (D89); any other input
/// given twice is an error.
pub fn collect_pairs(
    p: &Pipeline,
    pairs: &[String],
) -> Result<BTreeMap<String, InputValue>, String> {
    let mut out: BTreeMap<String, InputValue> = BTreeMap::new();
    let mut empty = Vec::new();
    for pair in pairs {
        let (k, v) = parse_pair(pair)?;
        let multi = p.inputs.get(&k).is_some_and(|s| s.multi);
        if !multi {
            if out.insert(k.clone(), InputValue::Text(v)).is_some() {
                return Err(format!("--input {k} is given twice"));
            }
            continue;
        }
        if v.is_empty() {
            empty.push(k.clone());
        }
        let entry = out.entry(k).or_insert_with(|| InputValue::List(Vec::new()));
        if let InputValue::List(items) = entry
            && !v.is_empty()
        {
            items.push(v);
        }
    }
    for k in empty {
        let alone = pairs
            .iter()
            .filter(|p| p.split_once('=').map(|x| x.0) == Some(&k))
            .count()
            == 1;
        if !alone {
            return Err(format!(
                "--input {k}= is the empty set: give it once, with no other {k}= (D89)"
            ));
        }
    }
    Ok(out)
}

/// The canonical form of a multi value (D37): sorted by byte order, space-separated; the empty
/// set is the empty string. A duplicate is an error.
fn multi_value(what: &str, items: &[String], choices: &[String]) -> Result<String, String> {
    let mut sorted: Vec<&String> = items.iter().collect();
    sorted.sort();
    if let Some(w) = sorted.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("{what}: {:?} is given twice (D37)", w[0]));
    }
    if let Some(bad) = sorted.iter().find(|v| !choices.contains(v)) {
        return Err(format!(
            "{what}: {bad:?} is not one of: {}",
            choices.join(", ")
        ));
    }
    Ok(sorted
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(" "))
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
    if spec.multi {
        let InputValue::List(items) = value else {
            return Err(format!("{what}: a multi choice takes a list"));
        };
        return multi_value(&what, items, choices.unwrap_or_default());
    }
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

/// Whether input `name` of `p` takes its values from a choices command (D36).
pub fn is_command(p: &Pipeline, name: &str) -> bool {
    p.inputs
        .get(name)
        .and_then(|s| s.choices.as_ref())
        .is_some_and(|c| c.command.is_some())
}

/// The given values of choices-command inputs: they are validated against the command's output
/// when the request is taken (D35), not before.
pub fn pending_commands(
    p: &Pipeline,
    given: &BTreeMap<String, InputValue>,
) -> BTreeMap<String, InputValue> {
    given
        .iter()
        .filter(|(n, _)| is_command(p, n))
        .map(|(n, v)| (n.clone(), v.clone()))
        .collect()
}

/// Validates the values given (by an agent's start request or `--input`): every name must be
/// an input, every value valid. Missing inputs are not an error here: the operator client asks
/// for them (D35). A choices-command input is left out: its value is checked at take, against
/// the command's output ([`pending_commands`]). Returns the rendered values by name.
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
        if is_command(p, name) {
            continue;
        }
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

    fn multi_pipe() -> Pipeline {
        let text = PIPE.replace(
            "choices.glob = \"stacks/*/\"\n",
            "choices.glob = \"stacks/*/\"\nmulti = true\n",
        );
        crate::pipeline_from_toml("x.toml", &text).unwrap_or_else(|e| panic!("{e}"))
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn multi_values_are_sorted_without_duplicates_and_may_be_empty_d37_d89() {
        let p = multi_pipe();
        let spec = &p.inputs["stack"];
        let known = strings(&["app", "net"]);
        let v = |items: &[&str]| {
            validate(
                "stack",
                spec,
                &InputValue::List(strings(items)),
                Some(&known),
            )
        };
        assert_eq!(v(&["net", "app"]), Ok("app net".to_owned()));
        assert_eq!(v(&[]), Ok(String::new()));
        assert!(v(&["app", "app"]).is_err_and(|e| e.contains("given twice")));
        assert!(v(&["web"]).is_err_and(|e| e.contains("not one of")));
        assert!(validate("stack", spec, &InputValue::Text("app".into()), Some(&known)).is_err());
    }

    #[test]
    fn repeated_command_line_inputs_build_a_set_and_k_equals_alone_is_empty_d89() {
        let p = multi_pipe();
        let pairs = |v: &[&str]| collect_pairs(&p, &strings(v));
        assert_eq!(
            pairs(&["stack=net", "stack=app", "tag=x"]),
            Ok(given(&[
                ("stack", InputValue::List(strings(&["net", "app"]))),
                ("tag", InputValue::Text("x".into()))
            ]))
        );
        assert_eq!(
            pairs(&["stack="]),
            Ok(given(&[("stack", InputValue::List(Vec::new()))]))
        );
        assert!(pairs(&["stack=", "stack=app"]).is_err());
        assert!(pairs(&["tag=a", "tag=b"]).is_err_and(|e| e.contains("given twice")));
    }

    #[test]
    fn a_dash_or_a_spaced_multi_value_is_refused_as_a_choice_d89() {
        let p = multi_pipe();
        let spec = &p.inputs["stack"];
        assert!(checked_choices("stack", spec, strings(&["-", "a"])).is_err());
        assert!(
            checked_choices("stack", spec, strings(&["a b"]))
                .is_err_and(|e| e.contains("whitespace"))
        );
        assert!(checked_choices("tag", &pipe().inputs["stack"], strings(&["a b"])).is_ok());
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
