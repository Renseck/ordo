//! The child's environment (spec section 9.1) and program resolution (spec section 6.3).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ordo_model::Os;
use ordo_model::project::Env;

/// The OS minimum passed to every child on `os`.
pub fn os_minimum(os: Os) -> &'static [&'static str] {
    match os {
        Os::Windows => &[
            "SystemRoot",
            "windir",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "PATH",
            "PATHEXT",
            "COMSPEC",
        ],
        Os::Linux => &["PATH", "HOME", "USER", "LANG", "TERM"],
    }
}

/// The OS this binary runs on.
pub fn host_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    }
}

/// The child's whole environment: the OS minimum of the host and `env.inherit`, both copied
/// from `lookup` when set, then `env.set`. Nothing else. On Windows names compare
/// case-insensitively, as the OS does.
pub fn child_env(
    env: Option<&Env>,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut out: BTreeMap<String, (String, String)> = BTreeMap::new();
    let key = |name: &str| {
        if cfg!(windows) {
            name.to_ascii_uppercase()
        } else {
            name.to_owned()
        }
    };
    let inherit = env.map(|e| e.inherit.as_slice()).unwrap_or_default();
    let names = os_minimum(host_os())
        .iter()
        .map(|s| (*s).to_owned())
        .chain(inherit.iter().cloned());
    for name in names {
        if let Some(value) = lookup(&name) {
            out.insert(key(&name), (name, value));
        }
    }
    for (name, value) in env.map(|e| &e.set).into_iter().flatten() {
        out.insert(key(name), (name.clone(), value.clone()));
    }
    out.into_values().collect()
}

/// Resolves `program`: a path is taken as is when it is a file; a bare name is looked up in
/// `path_var` (with `pathext` extensions on Windows). `None` when nothing resolves.
pub fn resolve_program(
    program: &str,
    path_var: Option<&str>,
    pathext: Option<&str>,
) -> Option<PathBuf> {
    let p = Path::new(program);
    if p.components().count() > 1 || p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        let mut v = vec![String::new()];
        let list = pathext.unwrap_or(".COM;.EXE;.BAT;.CMD");
        v.extend(list.split(';').filter(|e| !e.is_empty()).map(str::to_owned));
        v
    } else {
        vec![String::new()]
    };
    let sep = if cfg!(windows) { ';' } else { ':' };
    for dir in path_var?.split(sep).filter(|d| !d.is_empty()) {
        for ext in &exts {
            let candidate = Path::new(dir).join(format!("{program}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_os_minimum_inherit_and_set_reach_the_child() {
        let lookup = |k: &str| match k {
            "PATH" => Some("/bin".to_owned()),
            "SECRET" => Some("s".to_owned()),
            "KEEP" => Some("k".to_owned()),
            _ => None,
        };
        let env = Env {
            inherit: vec!["KEEP".into(), "MISSING".into()],
            set: BTreeMap::from([("FIXED".to_owned(), "1".to_owned())]),
        };
        let got = child_env(Some(&env), &lookup);
        let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"PATH") && names.contains(&"KEEP") && names.contains(&"FIXED"));
        assert!(!names.contains(&"SECRET") && !names.contains(&"MISSING"));
        let without = child_env(None, &lookup);
        assert_eq!(without, [("PATH".to_owned(), "/bin".to_owned())]);
    }

    #[test]
    fn a_bare_name_resolves_on_path_and_a_missing_one_does_not() {
        let path = std::env::var("PATH").ok();
        let ext = std::env::var("PATHEXT").ok();
        let git = resolve_program("git", path.as_deref(), ext.as_deref());
        assert!(git.is_some_and(|p| p.is_file()));
        assert!(resolve_program("ordo-no-such-program", path.as_deref(), ext.as_deref()).is_none());
        assert!(resolve_program("/no/such/abs/prog", path.as_deref(), None).is_none());
    }
}
