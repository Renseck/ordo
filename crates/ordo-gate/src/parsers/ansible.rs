//! `ansible-recap` (spec 10.7; D40, D58, D79, D80): the `PLAY RECAP` block of the step's
//! normalised stdout (or merged tty stream), and on request the tasks that reported `changed`.

use std::collections::BTreeSet;

use ordo_model::ParsedValue;

use super::{ParserError, Values, err};

/// The seven recap counters, in the order the recap prints them (D79).
pub const COUNTERS: [&str; 7] = [
    "ok",
    "changed",
    "unreachable",
    "failed",
    "skipped",
    "rescued",
    "ignored",
];

/// Whether `host` is a recap host token (D40): `[A-Za-z0-9_.-]+`.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Whether `name` is a value this parser can expose (D39, D40): `ansible.<host>.<counter>`,
/// `ansible.total.<counter>`, `ansible.hosts` or `ansible.changed_tasks`.
pub fn valid_value_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("ansible.") else {
        return false;
    };
    if matches!(rest, "hosts" | "changed_tasks") {
        return true;
    }
    let Some((host, counter)) = rest.rsplit_once('.') else {
        return false;
    };
    COUNTERS.contains(&counter) && valid_host(host)
}

/// Whether `name` is one of this parser's set values (D78).
pub fn is_set_value(name: &str) -> bool {
    matches!(name, "ansible.hosts" | "ansible.changed_tasks")
}

fn is_header(line: &str) -> bool {
    let Some(rest) = line.trim_end().strip_prefix("PLAY RECAP") else {
        return false;
    };
    rest.is_empty() || (rest.starts_with(' ') && rest.trim_start().bytes().all(|b| b == b'*'))
}

/// Parses one host line: `<host> : ok=N changed=N unreachable=N failed=N skipped=N rescued=N
/// ignored=N`, trailing ASCII whitespace ignored (D79).
fn host_line(line: &str) -> Option<(&str, [u64; 7])> {
    let (host, rest) = line.trim_end().split_once(" : ")?;
    let host = host.trim_end();
    if !valid_host(host) {
        return None;
    }
    let mut counts = [0u64; 7];
    let mut fields = rest.split_ascii_whitespace();
    for (i, counter) in COUNTERS.iter().enumerate() {
        let (k, v) = fields.next()?.split_once('=')?;
        if k != *counter || v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        counts[i] = v.parse().ok()?;
    }
    fields.next().is_none().then_some((host, counts))
}

/// The task name of a `TASK [<name>] ***` or `RUNNING HANDLER [<name>] ***` header (D80): the
/// text up to the last `]` before the run of `*`, verbatim.
fn task_header(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("TASK [")
        .or_else(|| line.strip_prefix("RUNNING HANDLER ["))?;
    let rest = rest.trim_end().trim_end_matches('*').trim_end();
    rest.strip_suffix(']')
}

/// The tasks that reported `changed` (D58, D80): a status line starting with `changed: [`
/// counts for the task of the header above it, whatever follows the host. Loop lines count once
/// per task; diff text and every other line are skipped.
pub fn changed_tasks(lines: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut task: Option<&str> = None;
    for line in lines {
        if let Some(name) = task_header(line) {
            task = Some(name);
            continue;
        }
        if line.starts_with("PLAY [") || is_header(line) {
            task = None;
            continue;
        }
        if let Some(name) = task.filter(|_| line.starts_with("changed: [")) {
            out.insert(name.to_owned());
        }
    }
    out
}

/// Parses the recap (D79): exactly one `PLAY RECAP` header; the block is the lines after it up
/// to the first empty line or the end of the output; every line in it is a host line. A host
/// named `total` is a parser error (D40). `ansible.changed_tasks` is computed only when
/// `with_changed_tasks` is set (a gate or reference names it).
pub fn parse(lines: &[String], with_changed_tasks: bool) -> Result<Values, ParserError> {
    let headers: Vec<usize> = (0..lines.len()).filter(|i| is_header(&lines[*i])).collect();
    let start = match headers.as_slice() {
        [one] => one + 1,
        [] => return err("no PLAY RECAP block"),
        more => {
            return err(format!(
                "{} PLAY RECAP blocks; exactly one expected",
                more.len()
            ));
        }
    };
    let mut values = Values::new();
    let mut hosts = BTreeSet::new();
    let mut totals = [0u64; 7];
    for (i, line) in lines.iter().enumerate().skip(start) {
        if line.trim_end().is_empty() {
            break;
        }
        let Some((host, counts)) = host_line(line) else {
            return err(format!(
                "line {}: not a recap host line `<host> : ok=N changed=N unreachable=N failed=N \
                 skipped=N rescued=N ignored=N`",
                i + 1
            ));
        };
        if host == "total" {
            return err(format!("line {}: a recap host named total (D40)", i + 1));
        }
        if !hosts.insert(host.to_owned()) {
            return err(format!("line {}: a host listed twice in the recap", i + 1));
        }
        for (k, counter) in COUNTERS.iter().enumerate() {
            values.insert(
                format!("ansible.{host}.{counter}"),
                ParsedValue::Text(counts[k].to_string()),
            );
            totals[k] = totals[k]
                .checked_add(counts[k])
                .ok_or_else(|| ParserError(format!("ansible.total.{counter} overflows")))?;
        }
    }
    for (k, counter) in COUNTERS.iter().enumerate() {
        values.insert(
            format!("ansible.total.{counter}"),
            ParsedValue::Text(totals[k].to_string()),
        );
    }
    values.insert("ansible.hosts".into(), ParsedValue::Set(hosts));
    if with_changed_tasks {
        values.insert(
            "ansible.changed_tasks".into(),
            ParsedValue::Set(changed_tasks(lines)),
        );
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/parsers/ansible-core-2.21.4/"
    );

    fn fixture(name: &str) -> Vec<String> {
        let text = std::fs::read_to_string(format!("{DIR}{name}"))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        text.lines().map(str::to_owned).collect()
    }

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    fn text(v: &Values, k: &str) -> String {
        match v.get(k) {
            Some(ParsedValue::Text(t)) => t.clone(),
            other => panic!("{k}: {other:?}"),
        }
    }

    fn set(v: &Values, k: &str) -> Vec<String> {
        match v.get(k) {
            Some(ParsedValue::Set(s)) => s.iter().cloned().collect(),
            other => panic!("{k}: {other:?}"),
        }
    }

    #[test]
    fn the_run_fixture_gives_counters_totals_hosts_and_changed_tasks() {
        let v = parse(&fixture("12-ansible-run.txt"), true).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&v, "ansible.alpha.ok"), "9");
        assert_eq!(text(&v, "ansible.beta.changed"), "7");
        assert_eq!(text(&v, "ansible.total.changed"), "14");
        assert_eq!(text(&v, "ansible.total.ignored"), "2");
        assert_eq!(set(&v, "ansible.hosts"), ["alpha", "beta"]);
        // Handlers under their own names, the loop once, the delegated task (`-> localhost`);
        // the ignored failure is not a `changed:` line (D80), though the recap counts it.
        assert_eq!(
            set(&v, "ansible.changed_tasks"),
            [
                "a changed task",
                "a delegated handler",
                "a delegated task",
                "a file written with diff",
                "a handler",
                "a loop task",
            ]
        );
    }

    #[test]
    fn the_rerun_and_check_fixtures() {
        let v = parse(&fixture("13-ansible-rerun.txt"), true).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&v, "ansible.total.changed"), "12");
        assert!(!set(&v, "ansible.changed_tasks").contains(&"a file written with diff".into()));
        let check =
            parse(&fixture("11-ansible-check-diff.txt"), true).unwrap_or_else(|e| panic!("{e}"));
        // Diff text between the header and the status lines is skipped (D58).
        assert_eq!(
            set(&check, "ansible.changed_tasks"),
            ["a file written with diff"]
        );
        assert_eq!(text(&check, "ansible.alpha.skipped"), "7");
    }

    #[test]
    fn failed_and_unreachable_hosts_are_counted() {
        let v = parse(&fixture("14-ansible-failed-unreachable.txt"), false)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&v, "ansible.beta.failed"), "1");
        assert_eq!(text(&v, "ansible.gamma.unreachable"), "1");
        assert_eq!(text(&v, "ansible.total.failed"), "1");
        assert_eq!(set(&v, "ansible.hosts"), ["alpha", "beta", "gamma"]);
        assert!(!v.contains_key("ansible.changed_tasks"));
    }

    #[test]
    fn the_block_ends_at_the_first_empty_line() {
        let v = parse(
            &lines(
                "PLAY RECAP ***\nh1 : ok=1 changed=0 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0   \n\nPlaybook run took 0 days\n",
            ),
            false,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(set(&v, "ansible.hosts"), ["h1"]);
    }

    #[test]
    fn malformed_recaps_are_parser_errors() {
        let good = "h : ok=1 changed=0 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0";
        for bad in [
            String::new(),
            format!("PLAY RECAP ***\n{good}\nPLAY RECAP ***\n{good}"),
            "PLAY RECAP ***\nh : ok=1 changed=0".to_owned(),
            "PLAY RECAP ***\nh : changed=0 ok=1 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0"
                .to_owned(),
            "PLAY RECAP ***\nh : ok=x changed=0 unreachable=0 failed=0 skipped=0 rescued=0 ignored=0"
                .to_owned(),
            format!("PLAY RECAP ***\n{good} extra=1"),
            format!("PLAY RECAP ***\n{}", good.replacen('h', "total", 1)),
            format!("PLAY RECAP ***\n{}", good.replacen('h', "h:1", 1)),
            format!("PLAY RECAP ***\n{good}\n{good}"),
        ] {
            assert!(parse(&lines(&bad), false).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn value_names_follow_d40() {
        for ok in [
            "ansible.alpha.ok",
            "ansible.web-01.EXAMPLE.failed",
            "ansible.total.ignored",
            "ansible.hosts",
            "ansible.changed_tasks",
        ] {
            assert!(valid_value_name(ok), "{ok}");
        }
        for bad in [
            "ansible.alpha",
            "ansible.a.b",
            "ansible..ok",
            "tf.add",
            "ansible.h:1.ok",
        ] {
            assert!(!valid_value_name(bad), "{bad}");
        }
    }

    #[test]
    fn role_prefixes_and_brackets_stay_in_task_names() {
        let out = changed_tasks(&lines(
            "TASK [role : name [x]] ****\nchanged: [h]\nTASK [quiet] ***\nok: [h]\n",
        ));
        assert_eq!(out.into_iter().collect::<Vec<_>>(), ["role : name [x]"]);
    }
}
