//! References and comparators (spec sections 10.3 and 10.4).

use std::collections::BTreeSet;

use ordo_model::{
    GateSpec, IntBounds, IntOperand, ParsedValue, Rotation, SetOperand, SetSpec, TimeBounds,
};

/// Resolves a reference path (the text between `${` and `}`); `None` when it does not resolve.
pub trait Resolve {
    /// The value of `path`, e.g. `self.gates.x` or `run.started_at`.
    fn resolve(&self, path: &str) -> Option<String>;

    /// The elements of a parser set at `path` (D78); `None` when `path` names no set. A set
    /// never resolves as text through [`Resolve::resolve`].
    fn resolve_set(&self, _path: &str) -> Option<BTreeSet<String>> {
        None
    }
}

/// The code of a stream that was not followed: the reason of its gates, of a step that declares
/// `sets`, and the warning's code (D193).
pub const CURSOR_UNRESOLVED: &str = "cursor-unresolved";

/// Why a gate failed, as a stable code (record `reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The declared value did not occur.
    Missing,
    /// The declared value occurred more than once.
    Duplicate,
    /// A `${...}` reference did not resolve.
    UnresolvedReference,
    /// The value or an operand is not an integer.
    NotAnInt,
    /// The value or an operand is not an RFC 3339 timestamp with offset.
    NotATime,
    /// The gate is not well-formed (no or several comparators, a bad regex, bad bounds).
    InvalidGate,
    /// The value does not satisfy the comparator.
    Mismatch,
    /// The gate's parser failed (spec 10.2); not waivable (D41).
    ParserError,
    /// The gate's parser did not run (D42); not waivable.
    ParserNotRun,
    /// The step's terminal did what the reader does not follow (D193); not waivable.
    CursorUnresolved,
}

impl Reason {
    /// The kebab-case code.
    pub fn code(self) -> &'static str {
        match self {
            Reason::Missing => "missing",
            Reason::Duplicate => "duplicate",
            Reason::UnresolvedReference => "unresolved-reference",
            Reason::NotAnInt => "not-an-int",
            Reason::NotATime => "not-a-time",
            Reason::InvalidGate => "invalid-gate",
            Reason::Mismatch => "mismatch",
            Reason::ParserError => "parser-error",
            Reason::ParserNotRun => "parser-not-run",
            Reason::CursorUnresolved => CURSOR_UNRESOLVED,
        }
    }
}

/// Replaces every `${path}` in `text`; `None` when one does not resolve or is unterminated.
pub fn substitute(text: &str, refs: &dyn Resolve) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after.find('}')?;
        out.push_str(&refs.resolve(&after[..end])?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn sub_opt(v: &Option<String>, refs: &dyn Resolve) -> Option<Option<String>> {
    match v {
        Some(s) => substitute(s, refs).map(Some),
        None => Some(None),
    }
}

fn sub_int(v: &Option<IntOperand>, refs: &dyn Resolve) -> Option<Option<IntOperand>> {
    match v {
        Some(IntOperand::Text(s)) => substitute(s, refs).map(|t| Some(IntOperand::Text(t))),
        other => Some(other.clone()),
    }
}

/// The path of an operand that is exactly one reference, `${path}` and nothing else.
pub fn whole_reference(text: &str) -> Option<&str> {
    let path = text.strip_prefix("${")?.strip_suffix('}')?;
    (!path.contains('}') && !path.contains("${")).then_some(path)
}

fn sub_set(v: &SetOperand, refs: &dyn Resolve) -> Option<SetOperand> {
    match v {
        SetOperand::Text(s) => {
            // A parser set carries its elements, not text (D78).
            if let Some(set) = whole_reference(s).and_then(|p| refs.resolve_set(p)) {
                return Some(SetOperand::List(set.into_iter().collect()));
            }
            substitute(s, refs).map(SetOperand::Text)
        }
        SetOperand::List(items) => items
            .iter()
            .map(|i| substitute(i, refs))
            .collect::<Option<Vec<_>>>()
            .map(SetOperand::List),
    }
}

fn sub_set_opt(v: &Option<SetOperand>, refs: &dyn Resolve) -> Option<Option<SetOperand>> {
    match v {
        Some(op) => sub_set(op, refs).map(Some),
        None => Some(None),
    }
}

/// The gate with every reference resolved; `None` when one does not resolve.
pub fn resolve_gate(gate: &GateSpec, refs: &dyn Resolve) -> Option<GateSpec> {
    let int = match &gate.int {
        Some(b) => Some(IntBounds {
            eq: sub_int(&b.eq, refs)?,
            ne: sub_int(&b.ne, refs)?,
            lt: sub_int(&b.lt, refs)?,
            le: sub_int(&b.le, refs)?,
            gt: sub_int(&b.gt, refs)?,
            ge: sub_int(&b.ge, refs)?,
        }),
        None => None,
    };
    let time = match &gate.time {
        Some(b) => Some(TimeBounds {
            eq: sub_opt(&b.eq, refs)?,
            lt: sub_opt(&b.lt, refs)?,
            le: sub_opt(&b.le, refs)?,
            gt: sub_opt(&b.gt, refs)?,
            ge: sub_opt(&b.ge, refs)?,
        }),
        None => None,
    };
    let set = match &gate.set {
        Some(s) => Some(SetSpec {
            eq: sub_set_opt(&s.eq, refs)?,
            subset: sub_set_opt(&s.subset, refs)?,
            superset: sub_set_opt(&s.superset, refs)?,
            empty: s.empty,
            rotation: match &s.rotation {
                Some(r) => Some(Rotation {
                    base: sub_set(&r.base, refs)?,
                    removed: sub_set(&r.removed, refs)?,
                    added: r.added,
                    added_match: r.added_match.clone(),
                }),
                None => None,
            },
        }),
        None => None,
    };
    Some(GateSpec {
        name: gate.name.clone(),
        eq: sub_opt(&gate.eq, refs)?,
        ne: sub_opt(&gate.ne, refs)?,
        int,
        time,
        set,
        matches: sub_opt(&gate.matches, refs)?,
        waivable: gate.waivable,
    })
}

/// Parses an i64: decimal, optional leading `-`, nothing else.
pub fn parse_int(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn int_operand(op: &IntOperand) -> Result<i64, Reason> {
    match op {
        IntOperand::Int(i) => Ok(*i),
        IntOperand::Text(t) => parse_int(t).ok_or(Reason::NotAnInt),
    }
}

fn parse_time(text: &str) -> Option<jiff::Timestamp> {
    text.parse::<jiff::Timestamp>().ok()
}

/// Tokens split on ASCII whitespace.
pub fn tokens(text: &str) -> BTreeSet<String> {
    text.split_ascii_whitespace().map(str::to_owned).collect()
}

fn set_of(op: &SetOperand) -> BTreeSet<String> {
    match op {
        SetOperand::Text(t) => tokens(t),
        SetOperand::List(items) => items.iter().cloned().collect(),
    }
}

fn full_match(pattern: &str, text: &str) -> Result<bool, Reason> {
    let re = regex::Regex::new(&format!("^(?:{pattern})$")).map_err(|_| Reason::InvalidGate)?;
    Ok(re.is_match(text))
}

/// An operand slot and the relation it checks.
type IntCheck<'a> = (&'a Option<IntOperand>, fn(i64, i64) -> bool);
/// An operand slot and the relation it checks.
type TimeCheck<'a> = (
    &'a Option<String>,
    fn(jiff::Timestamp, jiff::Timestamp) -> bool,
);

fn bounds_count<T>(all: &[&Option<T>]) -> usize {
    all.iter().filter(|b| b.is_some()).count()
}

fn check_int(b: &IntBounds, value: &str) -> Result<(), Reason> {
    let n = bounds_count(&[&b.eq, &b.ne, &b.lt, &b.le, &b.gt, &b.ge]);
    if !(1..=2).contains(&n) {
        return Err(Reason::InvalidGate);
    }
    let v = parse_int(value).ok_or(Reason::NotAnInt)?;
    let checks: [IntCheck<'_>; 6] = [
        (&b.eq, |v, o| v == o),
        (&b.ne, |v, o| v != o),
        (&b.lt, |v, o| v < o),
        (&b.le, |v, o| v <= o),
        (&b.gt, |v, o| v > o),
        (&b.ge, |v, o| v >= o),
    ];
    for (op, holds) in checks {
        let Some(op) = op else { continue };
        if !holds(v, int_operand(op)?) {
            return Err(Reason::Mismatch);
        }
    }
    Ok(())
}

fn check_time(b: &TimeBounds, value: &str) -> Result<(), Reason> {
    let n = bounds_count(&[&b.eq, &b.lt, &b.le, &b.gt, &b.ge]);
    if !(1..=2).contains(&n) {
        return Err(Reason::InvalidGate);
    }
    let v = parse_time(value).ok_or(Reason::NotATime)?;
    let checks: [TimeCheck<'_>; 5] = [
        (&b.eq, |v, o| v == o),
        (&b.lt, |v, o| v < o),
        (&b.le, |v, o| v <= o),
        (&b.gt, |v, o| v > o),
        (&b.ge, |v, o| v >= o),
    ];
    for (op, holds) in checks {
        let Some(op) = op else { continue };
        let o = parse_time(op).ok_or(Reason::NotATime)?;
        if !holds(v, o) {
            return Err(Reason::Mismatch);
        }
    }
    Ok(())
}

fn check_rotation(r: &Rotation, after: &BTreeSet<String>) -> Result<(), Reason> {
    let base = set_of(&r.base);
    let removed = set_of(&r.removed);
    if !removed.is_subset(&base) {
        return Err(Reason::Mismatch);
    }
    let kept: BTreeSet<String> = base.difference(&removed).cloned().collect();
    if !kept.is_subset(after) {
        return Err(Reason::Mismatch);
    }
    let added: Vec<&String> = after.difference(&kept).collect();
    if added.len() != r.added as usize || added.iter().any(|a| base.contains(*a)) {
        return Err(Reason::Mismatch);
    }
    for a in added {
        if !full_match(&r.added_match, a)? {
            return Err(Reason::Mismatch);
        }
    }
    Ok(())
}

fn check_set(s: &SetSpec, value: &str) -> Result<(), Reason> {
    check_set_of(s, &tokens(value))
}

fn check_set_of(s: &SetSpec, v: &BTreeSet<String>) -> Result<(), Reason> {
    let keys = [
        s.eq.is_some(),
        s.subset.is_some(),
        s.superset.is_some(),
        s.empty.is_some(),
        s.rotation.is_some(),
    ];
    if keys.iter().filter(|k| **k).count() != 1 {
        return Err(Reason::InvalidGate);
    }
    let holds = if let Some(op) = &s.eq {
        *v == set_of(op)
    } else if let Some(op) = &s.subset {
        v.is_subset(&set_of(op))
    } else if let Some(op) = &s.superset {
        v.is_superset(&set_of(op))
    } else if let Some(empty) = s.empty {
        v.is_empty() == empty
    } else if let Some(r) = &s.rotation {
        return check_rotation(r, v);
    } else {
        false
    };
    if holds { Ok(()) } else { Err(Reason::Mismatch) }
}

/// Compares a parser's value with a resolved gate: a set with a `set` comparator over its exact
/// elements (D78), text as [`compare`] does. A set with any other comparator is not a valid gate.
pub fn compare_value(gate: &GateSpec, value: &ParsedValue) -> Result<(), Reason> {
    match value {
        ParsedValue::Text(t) => compare(gate, t),
        ParsedValue::Set(elements) => match (&gate.set, gate.comparators().len()) {
            (Some(s), 1) => check_set_of(s, elements),
            _ => Err(Reason::InvalidGate),
        },
    }
}

/// Compares `value` with a resolved gate.
pub fn compare(gate: &GateSpec, value: &str) -> Result<(), Reason> {
    if gate.comparators().len() != 1 {
        return Err(Reason::InvalidGate);
    }
    let ok = |b: bool| if b { Ok(()) } else { Err(Reason::Mismatch) };
    if let Some(eq) = &gate.eq {
        return ok(value == eq);
    }
    if let Some(ne) = &gate.ne {
        return ok(value != ne);
    }
    if let Some(b) = &gate.int {
        return check_int(b, value);
    }
    if let Some(b) = &gate.time {
        return check_time(b, value);
    }
    if let Some(s) = &gate.set {
        return check_set(s, value);
    }
    match &gate.matches {
        Some(pattern) => ok(full_match(pattern, value)?),
        None => Err(Reason::InvalidGate),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    struct Map(BTreeMap<&'static str, &'static str>);

    impl Resolve for Map {
        fn resolve(&self, path: &str) -> Option<String> {
            self.0.get(path).map(|v| (*v).to_owned())
        }
    }

    fn gate(json: &str) -> GateSpec {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    fn result(json: &str, value: &str) -> Result<(), &'static str> {
        compare(&gate(json), value).map_err(Reason::code)
    }

    #[test]
    fn comparator_table() {
        let cases: &[(&str, &str, Result<(), &str>)] = &[
            (r#"{"name":"a","eq":"x"}"#, "x", Ok(())),
            (r#"{"name":"a","eq":"x"}"#, "x ", Err("mismatch")),
            (r#"{"name":"a","ne":"x"}"#, "y", Ok(())),
            (r#"{"name":"a","int":{"ge":1000}}"#, "1000", Ok(())),
            (r#"{"name":"a","int":{"ge":1000}}"#, "999", Err("mismatch")),
            (
                r#"{"name":"a","int":{"gt":0,"lt":10}}"#,
                "-3",
                Err("mismatch"),
            ),
            (r#"{"name":"a","int":{"eq":-3}}"#, "-3", Ok(())),
            (r#"{"name":"a","int":{"eq":1}}"#, "+1", Err("not-an-int")),
            (r#"{"name":"a","int":{"eq":1}}"#, " 1", Err("not-an-int")),
            (r#"{"name":"a","int":{"eq":"x"}}"#, "1", Err("not-an-int")),
            (r#"{"name":"a","int":{}}"#, "1", Err("invalid-gate")),
            (
                r#"{"name":"a","int":{"gt":0,"lt":9,"ne":3}}"#,
                "1",
                Err("invalid-gate"),
            ),
            (
                r#"{"name":"a","time":{"gt":"2026-12-19T00:00:00Z"}}"#,
                "2026-12-19T01:00:00+01:00",
                Err("mismatch"),
            ),
            (
                r#"{"name":"a","time":{"ge":"2026-12-19T00:00:00Z"}}"#,
                "2026-12-19T01:00:00+01:00",
                Ok(()),
            ),
            (
                r#"{"name":"a","time":{"gt":"2026-12-19T00:00:00Z"}}"#,
                "2026-12-19 01:00",
                Err("not-a-time"),
            ),
            (r#"{"name":"a","set":{"eq":"b a"}}"#, " a  b ", Ok(())),
            (
                r#"{"name":"a","set":{"subset":["a","b","c"]}}"#,
                "a c",
                Ok(()),
            ),
            (
                r#"{"name":"a","set":{"superset":"a z"}}"#,
                "a c",
                Err("mismatch"),
            ),
            (r#"{"name":"a","set":{"empty":true}}"#, "  ", Ok(())),
            (
                r#"{"name":"a","set":{"empty":true,"eq":"a"}}"#,
                "",
                Err("invalid-gate"),
            ),
            (r#"{"name":"a","match":"[0-9]+"}"#, "123", Ok(())),
            (r#"{"name":"a","match":"[0-9]+"}"#, "123x", Err("mismatch")),
            (r#"{"name":"a","match":"("}"#, "x", Err("invalid-gate")),
            (
                r#"{"name":"a","eq":"x","ne":"y"}"#,
                "x",
                Err("invalid-gate"),
            ),
            (r#"{"name":"a"}"#, "x", Err("invalid-gate")),
        ];
        for (g, value, want) in cases {
            assert_eq!(result(g, value), *want, "{g} on {value:?}");
        }
    }

    #[test]
    fn rotation_table() {
        let g = |base: &str, removed: &str, added: u32| {
            format!(
                r#"{{"name":"after","set":{{"rotation":{{"base":"{base}","removed":"{removed}","added":{added},"added_match":"^backup-.*\\.tar\\.zst$"}}}}}}"#
            )
        };
        let cases: &[(String, &str, Result<(), &str>)] = &[
            (
                g("backup-1.tar.zst backup-2.tar.zst", "backup-1.tar.zst", 1),
                "backup-2.tar.zst backup-3.tar.zst",
                Ok(()),
            ),
            (
                g("backup-1.tar.zst backup-2.tar.zst", "", 1),
                "backup-1.tar.zst backup-2.tar.zst backup-3.tar.zst",
                Ok(()),
            ),
            (
                g("backup-1.tar.zst", "backup-9.tar.zst", 1),
                "backup-1.tar.zst backup-3.tar.zst",
                Err("mismatch"),
            ),
            (
                g("backup-1.tar.zst backup-2.tar.zst", "backup-1.tar.zst", 1),
                "backup-2.tar.zst",
                Err("mismatch"),
            ),
            (
                g("backup-1.tar.zst", "", 1),
                "backup-1.tar.zst other.txt",
                Err("mismatch"),
            ),
            (
                g("backup-1.tar.zst backup-2.tar.zst", "backup-1.tar.zst", 0),
                "backup-1.tar.zst backup-2.tar.zst",
                Err("mismatch"),
            ),
            (
                g("backup-1.tar.zst", "", 2),
                "backup-1.tar.zst backup-3.tar.zst",
                Err("mismatch"),
            ),
        ];
        for (gate, value, want) in cases {
            assert_eq!(result(gate, value), *want, "{gate} on {value:?}");
        }
    }

    #[test]
    fn references_resolve_everywhere_and_an_unresolved_one_is_none() {
        let refs = Map(BTreeMap::from([
            ("self.gates.before", "a b"),
            ("run.started_at", "T"),
        ]));
        assert_eq!(
            substitute("x ${run.started_at} y", &refs).as_deref(),
            Some("x T y")
        );
        assert_eq!(substitute("${nope}", &refs), None);
        assert_eq!(substitute("${open", &refs), None);
        let g =
            gate(r#"{"name":"after","set":{"superset":"${self.gates.before}"},"waivable":true}"#);
        let r = resolve_gate(&g, &refs).unwrap_or_else(|| panic!("unresolved"));
        assert_eq!(
            r.set.and_then(|s| s.superset),
            Some(SetOperand::Text("a b".into()))
        );
        let g = gate(r#"{"name":"n","int":{"le":"${nope}"}}"#);
        assert!(resolve_gate(&g, &refs).is_none());
    }
}
