//! Definitions (spec 7.1, 14.2, D32): pipeline files found by the `pipelines` globs and the
//! script files they name, read through a [`Tree`]: blobs of the commit the policy ref resolved
//! to, or the working tree without a ref. Every file read is recorded with its blob id (ref) so
//! the record can name it.

use std::collections::BTreeMap;

use ordo_model::pipeline::{Pipeline, Step};
use ordo_model::project::ProjectConfig;

use crate::LoadError;

/// What a listed path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file (a blob with mode 100644 or 100755).
    File,
    /// A directory (a tree).
    Dir,
}

/// One listed path, relative to the definitions tree, `/`-separated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The path.
    pub path: String,
    /// File or directory.
    pub kind: EntryKind,
}

/// A read-only view of the definitions: a commit's tree or the working tree. Implementations
/// never follow symlinks: a symlink is neither listed nor read.
pub trait Tree {
    /// Every file and directory under `prefix` (a directory path ending in `/`, or empty for
    /// the whole tree), recursively.
    fn list(&self, prefix: &str) -> Result<Vec<Entry>, String>;
    /// A regular file's bytes and, from a commit, its blob id.
    fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String>;
    /// Whether globs match case-insensitively: never for a commit (D32); on Windows for the
    /// working tree (spec 3).
    fn case_insensitive(&self) -> bool;
}

/// Checks a path written in a definition (D32): relative, `/`-separated, no empty, `.` or `..`
/// segment, no `\`; with `under_ordo`, it must lie under `.ordo/`.
pub fn check_path(path: &str, under_ordo: bool) -> Result<(), String> {
    if path.is_empty() {
        return Err("the path is empty".into());
    }
    if path.contains('\\') {
        return Err(format!("{path:?}: use / as the separator, never \\"));
    }
    if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') {
        return Err(format!("{path:?}: the path must be relative"));
    }
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    if trimmed
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(format!("{path:?}: no empty, . or .. segments"));
    }
    if under_ordo && !path.starts_with(".ordo/") {
        return Err(format!("{path:?}: the path must lie under .ordo/"));
    }
    Ok(())
}

/// The literal directory prefix of a glob: everything up to the last `/` before the first
/// glob metacharacter (`*`, `?`, `[`, `{`); empty when the first segment has one.
pub fn literal_prefix(glob: &str) -> &str {
    let meta = glob.find(['*', '?', '[', '{']).unwrap_or(glob.len());
    match glob[..meta].rfind('/') {
        Some(at) => &glob[..=at],
        None => "",
    }
}

/// Paths under `tree` matched by `glob`: a glob ending in `/` matches directories only (the
/// value is the path without the slash), any other glob files only (D32). Sorted by byte order.
pub fn glob_paths(tree: &dyn Tree, glob: &str) -> Result<Vec<String>, String> {
    let dirs = glob.ends_with('/');
    let pattern = glob.strip_suffix('/').unwrap_or(glob);
    let set = crate::globs_with(&[pattern.to_owned()], tree.case_insensitive())?;
    let want = if dirs {
        EntryKind::Dir
    } else {
        EntryKind::File
    };
    let mut found: Vec<String> = tree
        .list(literal_prefix(glob))?
        .into_iter()
        .filter(|e| e.kind == want && set.is_match(&e.path))
        .map(|e| e.path)
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// A loaded pipeline and the file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Its path, relative to the definitions tree.
    pub path: String,
    /// The pipeline.
    pub pipeline: Pipeline,
    /// The file's text, as read.
    pub text: String,
}

/// The pipelines of a project and every script file they name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definitions {
    /// The pipelines by id.
    pub pipelines: BTreeMap<String, Loaded>,
    /// Script texts by path, as read.
    pub scripts: BTreeMap<String, String>,
    /// Blob ids by path of every file read from a commit (pipelines and scripts).
    pub blobs: BTreeMap<String, String>,
}

fn read_text(tree: &dyn Tree, path: &str, defs: &mut Definitions) -> Result<String, String> {
    let (bytes, blob) = tree.read(path).map_err(|e| format!("{path}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))?;
    if let Some(id) = blob {
        defs.blobs.insert(path.to_owned(), id);
    }
    Ok(text)
}

/// Every `file =` a pipeline names: run steps, parser scripts and choices commands.
pub fn script_files(p: &Pipeline) -> Vec<&str> {
    let mut files = Vec::new();
    let steps = p
        .stages
        .iter()
        .flat_map(|s| s.steps.iter())
        .chain(p.finally.iter());
    for step in steps {
        let Step::Run(run) = step else {
            continue;
        };
        files.extend(run.file.as_deref());
        files.extend(run.parsers.iter().filter_map(|x| x.file.as_deref()));
    }
    for input in p.inputs.values() {
        let command = input.choices.as_ref().and_then(|c| c.command.as_ref());
        files.extend(command.and_then(|c| c.file.as_deref()));
    }
    files
}

fn load_one(
    tree: &dyn Tree,
    path: &str,
    defs: &mut Definitions,
    errors: &mut Vec<String>,
) -> Option<(Pipeline, String)> {
    let text = match read_text(tree, path, defs) {
        Ok(t) => t,
        Err(e) => {
            errors.push(e);
            return None;
        }
    };
    let pipeline = match crate::pipeline_from_toml(path, &text) {
        Ok(p) => p,
        Err(e) => {
            errors.push(e.to_string());
            return None;
        }
    };
    for file in script_files(&pipeline) {
        if let Err(e) = check_path(file, true) {
            errors.push(format!("{path}: file {e}"));
            continue;
        }
        if defs.scripts.contains_key(file) {
            continue;
        }
        match read_text(tree, file, defs) {
            Ok(text) => {
                defs.scripts.insert(file.to_owned(), text);
            }
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    Some((pipeline, text))
}

/// Loads every pipeline the project's `pipelines` globs match, and the scripts they name.
/// Errors are collected; any error refuses the whole config (D51).
pub fn load(config: &ProjectConfig, tree: &dyn Tree) -> Result<Definitions, Vec<String>> {
    let mut defs = Definitions::default();
    let mut errors = Vec::new();
    let mut paths = Vec::new();
    for glob in &config.pipelines {
        if let Err(e) = check_path(glob, true) {
            errors.push(format!("pipelines: {e}"));
            continue;
        }
        match glob_paths(tree, glob) {
            Ok(found) => paths.extend(found),
            Err(e) => errors.push(format!("pipelines: {glob:?}: {e}")),
        }
    }
    paths.sort();
    paths.dedup();
    for path in &paths {
        let Some((pipeline, text)) = load_one(tree, path, &mut defs, &mut errors) else {
            continue;
        };
        if let Some(other) = defs.pipelines.get(&pipeline.id) {
            errors.push(format!(
                "{path}: pipeline id {:?} is also used by {}",
                pipeline.id, other.path
            ));
            continue;
        }
        defs.pipelines.insert(
            pipeline.id.clone(),
            Loaded {
                path: path.clone(),
                pipeline,
                text,
            },
        );
    }
    if errors.is_empty() {
        Ok(defs)
    } else {
        Err(errors)
    }
}

/// A [`LoadError`] for a definitions failure, naming the files.
pub fn load_error(errors: &[String]) -> LoadError {
    LoadError::Invalid {
        what: "definitions".into(),
        detail: errors.join("; "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-memory tree.
    struct Mem {
        files: Vec<(&'static str, &'static str)>,
        insensitive: bool,
    }

    impl Tree for Mem {
        fn list(&self, prefix: &str) -> Result<Vec<Entry>, String> {
            let mut out = Vec::new();
            for (path, _) in &self.files {
                let head = path.get(..prefix.len()).unwrap_or_default();
                let under = if self.insensitive {
                    head.eq_ignore_ascii_case(prefix)
                } else {
                    head == prefix
                };
                if !under {
                    continue;
                }
                out.push(Entry {
                    path: (*path).to_owned(),
                    kind: EntryKind::File,
                });
                let mut at = 0;
                while let Some(i) = path[at..].find('/') {
                    at += i + 1;
                    let dir = &path[..at - 1];
                    if dir.len() >= prefix.len() {
                        out.push(Entry {
                            path: dir.to_owned(),
                            kind: EntryKind::Dir,
                        });
                    }
                }
            }
            Ok(out)
        }

        fn read(&self, path: &str) -> Result<(Vec<u8>, Option<String>), String> {
            self.files
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(p, t)| (t.as_bytes().to_vec(), Some(format!("blob-of-{p}"))))
                .ok_or_else(|| "not found".to_owned())
        }

        fn case_insensitive(&self) -> bool {
            self.insensitive
        }
    }

    const PIPE: &str = "schema = 1\nid = \"one\"\nkind = \"pipeline\"\ntitle = \"t\"\n[[stages]]\nid = \"s\"\n[[stages.steps]]\nid = \"a\"\ntype = \"run\"\nexecutor = \"sh\"\nfile = \".ordo/scripts/a.sh\"\nno_gates = \"demo\"\n";

    fn config(globs: &[&str]) -> ProjectConfig {
        let text = "schema = 1\nid = \"p\"\nname = \"p\"\n[executors]\n[policy.definitions]\ndirty = \"refuse\"\n[policy.adhoc]\ndirty = \"flag\"\n[policy.approval]\nmax_lines = 9\n[policy.release]\ndefault = \"required\"\n";
        let mut c = crate::project_from_toml(text).unwrap_or_else(|e| panic!("{e}"));
        c.pipelines = globs.iter().map(|g| (*g).to_owned()).collect();
        c
    }

    #[test]
    fn paths_must_be_relative_slashed_and_under_ordo() {
        assert!(check_path(".ordo/scripts/a.sh", true).is_ok());
        assert!(check_path(".ordo/pipelines/*.toml", true).is_ok());
        for bad in [
            "",
            "/etc/x",
            "C:/x",
            ".ordo\\x",
            ".ordo/../x",
            ".ordo/./x",
            ".ordo//x",
            "scripts/a.sh",
        ] {
            assert!(check_path(bad, true).is_err(), "{bad}");
        }
        assert!(check_path("terraform/*/", false).is_ok());
    }

    #[test]
    fn the_literal_prefix_stops_at_the_first_metacharacter() {
        assert_eq!(literal_prefix(".ordo/pipelines/*.toml"), ".ordo/pipelines/");
        assert_eq!(literal_prefix("terraform/*/"), "terraform/");
        assert_eq!(literal_prefix("*.toml"), "");
        assert_eq!(literal_prefix("a/b/c"), "a/b/");
    }

    #[test]
    fn pipelines_and_their_scripts_load_with_blob_ids() {
        let tree = Mem {
            files: vec![
                (".ordo/pipelines/one.toml", PIPE),
                (".ordo/scripts/a.sh", "echo a\n"),
            ],
            insensitive: false,
        };
        let defs =
            load(&config(&[".ordo/pipelines/*.toml"]), &tree).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(defs.pipelines["one"].path, ".ordo/pipelines/one.toml");
        assert_eq!(defs.scripts[".ordo/scripts/a.sh"], "echo a\n");
        assert_eq!(defs.blobs.len(), 2);
    }

    #[test]
    fn a_missing_script_a_bad_path_or_a_duplicate_id_refuses_everything() {
        let missing = Mem {
            files: vec![(".ordo/pipelines/one.toml", PIPE)],
            insensitive: false,
        };
        let errors = load(&config(&[".ordo/pipelines/*.toml"]), &missing).err();
        assert!(
            format!("{errors:?}").contains(".ordo/scripts/a.sh"),
            "{errors:?}"
        );
        let outside = PIPE.replace(".ordo/scripts/a.sh", "scripts/a.sh");
        let leaked: &'static str = Box::leak(outside.into_boxed_str());
        let bad = Mem {
            files: vec![(".ordo/pipelines/one.toml", leaked)],
            insensitive: false,
        };
        assert!(load(&config(&[".ordo/pipelines/*.toml"]), &bad).is_err());
        let twice = Mem {
            files: vec![
                (".ordo/pipelines/one.toml", PIPE),
                (".ordo/pipelines/two.toml", PIPE),
                (".ordo/scripts/a.sh", "echo a\n"),
            ],
            insensitive: false,
        };
        let errors = load(&config(&[".ordo/pipelines/*.toml"]), &twice).err();
        assert!(format!("{errors:?}").contains("also used by"), "{errors:?}");
        assert!(load(&config(&["pipelines/*.toml"]), &twice).is_err());
    }

    #[test]
    fn a_directory_glob_matches_trees_only_and_case_follows_the_tree() {
        let tree = Mem {
            files: vec![
                ("terraform/net/main.tf", ""),
                ("terraform/App/main.tf", ""),
                ("terraform/readme.md", ""),
            ],
            insensitive: false,
        };
        assert_eq!(
            glob_paths(&tree, "terraform/*/").unwrap_or_default(),
            vec!["terraform/App", "terraform/net"]
        );
        assert_eq!(
            glob_paths(&tree, "terraform/*.md").unwrap_or_default(),
            vec!["terraform/readme.md"]
        );
        assert!(
            glob_paths(&tree, "terraform/app/*.tf")
                .unwrap_or_default()
                .is_empty()
        );
        let insensitive = Mem {
            insensitive: true,
            ..tree
        };
        assert_eq!(
            glob_paths(&insensitive, "terraform/app/*.tf").unwrap_or_default(),
            vec!["terraform/App/main.tf"]
        );
    }
}
