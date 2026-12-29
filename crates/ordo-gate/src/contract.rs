//! Contract lines (spec section 10.1): `::gate|::info|::set <nonce> <name>=<value>` at column 0
//! of a normalised line.

/// The kind of a contract line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A value checked against a gate.
    Gate,
    /// A value recorded and shown.
    Info,
    /// A value later steps can reference.
    Set,
}

/// One contract line with the step's nonce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Its kind.
    pub kind: Kind,
    /// The name, `[a-z][a-z0-9_.]*`.
    pub name: String,
    /// The rest of the line.
    pub value: String,
    /// The 1-based line number in the normalised stream.
    pub line: u64,
}

/// What a stream said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Lines with the step's nonce, in order.
    pub lines: Vec<Line>,
    /// Warnings: `(code, detail)`; `foreign-nonce` for a right-shaped line with another nonce.
    pub warnings: Vec<(String, String)>,
    /// The stream has a movement that the reader does not follow (D193): its lines may differ from
    /// what the terminal showed, so no gate of it passes and no value of it is passed on.
    pub unresolved: bool,
}

impl Parsed {
    /// The values of kind `kind` named `name`, with their line numbers.
    pub fn values(&self, kind: Kind, name: &str) -> Vec<(&str, u64)> {
        self.lines
            .iter()
            .filter(|l| l.kind == kind && l.name == name)
            .map(|l| (l.value.as_str(), l.line))
            .collect()
    }

    /// `(name, value)` of every line of `kind`, in order.
    pub fn of_kind(&self, kind: Kind) -> Vec<(String, String)> {
        self.lines
            .iter()
            .filter(|l| l.kind == kind)
            .map(|l| (l.name.clone(), l.value.clone()))
            .collect()
    }
}

/// Whether `name` matches `[a-z][a-z0-9_.]*`.
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

fn shape(line: &str) -> Option<(Kind, &str, &str, &str)> {
    let (kind, rest) = if let Some(r) = line.strip_prefix("::gate ") {
        (Kind::Gate, r)
    } else if let Some(r) = line.strip_prefix("::info ") {
        (Kind::Info, r)
    } else {
        (Kind::Set, line.strip_prefix("::set ")?)
    };
    let (nonce, pair) = rest.split_once(' ')?;
    let (name, value) = pair.split_once('=')?;
    (!nonce.is_empty() && valid_name(name)).then_some((kind, nonce, name, value))
}

/// Reads the contract lines of normalised `lines` for `nonce`.
pub fn parse(lines: &[String], nonce: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for (i, text) in lines.iter().enumerate() {
        let Some((kind, found, name, value)) = shape(text) else {
            continue;
        };
        let line = i as u64 + 1;
        if found != nonce {
            parsed.warnings.push((
                "foreign-nonce".into(),
                format!("line {line}: {name} with another nonce"),
            ));
            continue;
        }
        parsed.lines.push(Line {
            kind,
            name: name.into(),
            value: value.into(),
            line,
        });
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn lines_with_the_nonce_are_read_and_others_warn_or_are_ignored() {
        let lines = strings(&[
            "::gate n1 avail_b=12 3",
            "  ::gate n1 indented=1",
            "::info n1 host.name=a=b",
            "::gate other x=1",
            "::set n1 start=2026-12-19T00:00:00Z",
            "::gate n1 Bad=1",
            "::gate n1 empty=",
            "text",
        ]);
        let p = parse(&lines, "n1");
        let got: Vec<(Kind, &str, &str, u64)> = p
            .lines
            .iter()
            .map(|l| (l.kind, l.name.as_str(), l.value.as_str(), l.line))
            .collect();
        assert_eq!(
            got,
            [
                (Kind::Gate, "avail_b", "12 3", 1),
                (Kind::Info, "host.name", "a=b", 3),
                (Kind::Set, "start", "2026-12-19T00:00:00Z", 5),
                (Kind::Gate, "empty", "", 7),
            ]
        );
        assert_eq!(p.warnings.len(), 1);
        assert_eq!(p.warnings[0].0, "foreign-nonce");
        assert_eq!(p.values(Kind::Gate, "avail_b"), [("12 3", 1)]);
    }

    #[test]
    fn names_follow_the_grammar() {
        assert!(valid_name("tf.add"));
        assert!(valid_name("a_1"));
        for bad in ["", "A", "1a", "a-b", "_a"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
