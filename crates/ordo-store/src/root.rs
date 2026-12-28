//! Whether two paths are one folder, for the collision check (spec 4.3, D182).
//!
//! The check is a guard. Two paths are one folder only when the file system resolves both to the
//! same place, or, when it cannot resolve one of them, when their absolute spelling is the same.
//! An error never makes two paths one.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

/// `path` as ordo stores and shows a root: absolute, without `.`, `..`, a separator at its end,
/// or `\\?\` before a drive.
pub fn absolute(path: &Path) -> io::Result<PathBuf> {
    let full = std::path::absolute(path)?;
    let up = full.components().any(|c| c == Component::ParentDir);
    // Windows has taken `..` out by now. On Linux only the file system can: a link may be before it.
    let full = match up {
        true => std::fs::canonicalize(&full).unwrap_or(full),
        false => full,
    };
    Ok(readable(full.components().collect()))
}

/// Without `\\?\` before a drive, unless the path then names another folder: `C:\a.` is `C:\a`,
/// and `\\?\C:\a.` is not.
fn readable(path: PathBuf) -> PathBuf {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return path;
    };
    let Prefix::VerbatimDisk(drive) = prefix.kind() else {
        return path;
    };
    let mut plain = PathBuf::from(format!("{}:", char::from(drive)));
    plain.push(parts.as_path());
    match resolved(&path, &plain) {
        Some(true) => plain,
        _ => path,
    }
}

/// Whether the file system resolves both to one place; `None` when it cannot resolve one of them.
fn resolved(a: &Path, b: &Path) -> Option<bool> {
    let (a, b) = (std::fs::canonicalize(a), std::fs::canonicalize(b));
    Some(a.ok()? == b.ok()?)
}

/// Whether `a` and `b` are the same folder, in whatever spelling. A path that is not absolute on
/// this system is no folder's: it would be another one from every current directory.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    if !a.is_absolute() || !b.is_absolute() {
        return false;
    }
    resolved(a, b).unwrap_or_else(|| match (absolute(a), absolute(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    })
}

/// A path as a refusal names it.
pub(crate) fn named(path: &str) -> String {
    match Path::new(path).is_absolute() {
        true => path.to_owned(),
        false => format!("{path:?} (not absolute on this system, so it fits no folder)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two folders, `one/in` and `two`, under a new one.
    fn folders(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ordo-root-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["one/in", "two"] {
            std::fs::create_dir_all(dir.join(name)).unwrap_or_else(|e| panic!("{e}"));
        }
        absolute(&dir).unwrap_or_else(|e| panic!("{e}"))
    }

    /// A junction on Windows, which needs no rights; a symlink elsewhere.
    fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .args([at, to])
                .output()
                .unwrap_or_else(|e| panic!("{e}"));
            assert!(made.status.success(), "{made:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap_or_else(|e| panic!("{e}"));
    }

    fn both(a: &Path, b: &Path) -> bool {
        let same = same_folder(a, b);
        assert_eq!(same, same_folder(b, a), "{a:?} {b:?}");
        same
    }

    #[test]
    fn one_folder_in_every_spelling_is_one_folder() {
        let dir = folders("same");
        let one = dir.join("one");
        link(&one, &dir.join("link"));
        let text = one.display().to_string();
        let mut all = vec![
            format!("{text}/"),
            format!("{text}/."),
            format!("{text}/in/.."),
            format!("{}/two/../one", dir.display()),
            dir.join("link").display().to_string(),
        ];
        if cfg!(windows) {
            all.extend([
                text.replace('\\', "/"),
                text.to_uppercase(),
                text.to_lowercase(),
                format!("{text}\\"),
                format!(r"\\?\{text}"),
            ]);
        }
        for spelling in all {
            assert!(both(&one, Path::new(&spelling)), "{spelling}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_folders_are_two_and_a_relative_path_is_none() {
        let dir = folders("other");
        let (one, two) = (dir.join("one"), dir.join("two"));
        assert!(!both(&one, &two) && !both(&one, &one.join("in")));
        assert!(!both(&one, &dir) && !both(&one, &dir.join("gone")));
        link(&two, &dir.join("link"));
        assert!(!both(&one, &dir.join("link")));
        let here = std::env::current_dir().unwrap_or_else(|e| panic!("{e}"));
        for relative in ["", ".", "one", "./one"] {
            let relative = Path::new(relative);
            assert!(!both(relative, relative) && !both(relative, &here));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_is_gone_is_known_by_its_absolute_spelling() {
        let dir = folders("gone");
        let gone = dir.join("gone");
        let text = gone.display().to_string();
        assert!(both(&gone, &gone) && both(&gone, Path::new(&format!("{text}/"))));
        assert!(!both(&gone, &dir.join("gone2")));
        if cfg!(windows) {
            assert!(both(&gone, Path::new(&text.replace('\\', "/"))));
        }
        // A link whose target is gone does not resolve either.
        link(&dir.join("two"), &dir.join("link"));
        std::fs::remove_dir(dir.join("two")).unwrap_or_else(|e| panic!("{e}"));
        assert!(!both(&dir.join("link"), &gone) && !both(&dir.join("link"), &dir.join("two")));
        assert!(both(&dir.join("link"), &dir.join("link")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_root_is_shown_absolute_and_readable() {
        let dir = folders("shown");
        let one = dir.join("one");
        let shown = |p: &Path| absolute(p).unwrap_or_else(|e| panic!("{p:?}: {e}"));
        let here = std::env::current_dir().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(shown(Path::new(".")), shown(&here));
        assert!(absolute(Path::new("")).is_err());
        let up = shown(&one.join("in").join(".."));
        assert!(same_folder(&up, &one) && !up.display().to_string().contains(".."));
        let ended = shown(Path::new(&format!("{}/", one.display())));
        assert_eq!(ended.display().to_string(), one.display().to_string());
        if cfg!(windows) {
            let long = PathBuf::from(format!(r"\\?\{}", one.display()));
            assert_eq!(
                shown(&long).display().to_string(),
                one.display().to_string()
            );
            // Not when it is another folder without it, or when nobody can tell.
            for name in ["one.", "gone"] {
                let long = PathBuf::from(format!(r"\\?\{}\{name}", dir.display()));
                assert_eq!(shown(&long), long);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
