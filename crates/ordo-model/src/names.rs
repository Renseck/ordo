//! Name rules shared by the loader and the preamble (spec section 8.2).

/// `name` upper-cased, every character outside `[A-Z0-9]` replaced by `_` (spec section 8.2).
pub fn mangle(name: &str) -> String {
    name.chars()
        .map(|c| {
            let u = c.to_ascii_uppercase();
            if u.is_ascii_uppercase() || u.is_ascii_digit() {
                u
            } else {
                '_'
            }
        })
        .collect()
}

/// The preamble variable of a `::set` name of a step: `ORDO_VAR_<STEP>_<NAME>` (D38).
pub fn var_name(step: &str, name: &str) -> String {
    format!("ORDO_VAR_{}_{}", mangle(step), mangle(name))
}

/// The preamble variable of an input: `ORDO_INPUT_<NAME>`.
pub fn input_name(name: &str) -> String {
    format!("ORDO_INPUT_{}", mangle(name))
}

/// An id (project, executor, pipeline, stage, step): `[a-z][a-z0-9-]*`.
pub fn ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A value name (gates, infos, `::set` and `sets`, inputs): `[a-z][a-z0-9_.]*` (spec 10.1). In
/// a reference the name is everything after its kind (`vars.`, `gates.`, `inputs.`), dots
/// included.
pub fn value_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangled_names_collide_as_d38_says() {
        assert_eq!(var_name("a-b", "c"), "ORDO_VAR_A_B_C");
        assert_eq!(var_name("a", "b.c"), "ORDO_VAR_A_B_C");
        assert_eq!(input_name("stack-1"), "ORDO_INPUT_STACK_1");
        assert!(ident("tf-apply") && !ident("Tf") && !ident("1a") && !ident("a_b"));
        assert!(value_name("a.b_c") && !value_name("A") && !value_name("a-b"));
    }
}
