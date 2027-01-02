//! A refresh of the probes (spec section 16): one human action over a selection of them. Its runs
//! are prepared first; the human reads the view of all of them and types one hash (D146).

pub(crate) mod flow;
#[cfg(test)]
mod flow_tests;
mod fold;
pub mod page;
pub mod prepare;
#[cfg(test)]
mod prepare_tests;
#[cfg(test)]
mod prune_tests;
pub mod results;

use ordo_exec::process::sha256_hex;
use ordo_exec::visible::field;
use ordo_model::record::RefreshRef;
use ordo_model::refresh::{
    NotPrepared, REFRESH_SCHEMA, RefreshDocument, RefreshLine, RefreshOutcome, RefreshRun,
};

use crate::ctx::Project;
use crate::human::Sink;
use crate::out::say;
use crate::pipeline::{self, PPrepared};
pub use crate::refresh::flow::refresh;
use crate::refresh::fold::{Numbered, fold};
use crate::runs::now;

/// What the page, the view and the agent's command say of every probe (D10).
pub const NOT_VERIFIED: &str = "ordo cannot verify that a probe only reads";

/// A chosen probe, or a value of it, that could not be prepared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// What the document says of it.
    pub what: NotPrepared,
    /// The rest, for the operator only and redacted: it is in no file (D146).
    pub detail: String,
}

/// A prepared refresh, in memory: what the human approves and what then runs.
pub struct Refresh {
    /// The refresh id.
    pub id: String,
    /// Its runs, in the order they run.
    pub runs: Vec<PPrepared>,
    /// What could not be prepared.
    pub missing: Vec<Missing>,
    /// The probes whose choices command the human declined: as if they had not been chosen (D149).
    pub left_out: Vec<String>,
    /// The document.
    pub document: RefreshDocument,
    /// Its canonical JSON: the bytes whose sha256 the human types.
    pub text: String,
    /// That sha256.
    pub sha256: String,
}

/// The probe and value of a run of a refresh, which its place in the refresh follows.
fn key(p: &PPrepared) -> (&str, Option<&str>) {
    let probe = p.probe.as_ref();
    let value = probe.and_then(|r| r.value.as_deref());
    (probe.map_or("", |r| r.id.as_str()), value)
}

impl Refresh {
    /// Puts the runs in their order, makes the document, and names the refresh in every run.
    pub fn new(
        id: String,
        mut runs: Vec<PPrepared>,
        mut missing: Vec<Missing>,
        left_out: Vec<String>,
    ) -> Result<Refresh, serde_json::Error> {
        runs.sort_by(|a, b| key(a).cmp(&key(b)));
        missing.sort_by(|a, b| {
            let key = |m: &Missing| (m.what.probe.clone(), m.what.value.clone());
            key(a).cmp(&key(b))
        });
        let entry = |p: &PPrepared| {
            let (probe, value) = key(p);
            RefreshRun {
                run: p.run_id.clone(),
                probe: probe.to_owned(),
                value: value.map(str::to_owned),
                approval_sha256: p.doc_sha256.clone(),
            }
        };
        let document = RefreshDocument {
            schema: REFRESH_SCHEMA,
            id: id.clone(),
            runs: runs.iter().map(entry).collect(),
            not_prepared: missing.iter().map(|m| m.what.clone()).collect(),
        };
        // Through a value, so its keys are sorted as in every approval document.
        let text = serde_json::to_value(&document)?.to_string();
        let sha256 = sha256_hex(text.as_bytes());
        for p in &mut runs {
            p.refresh = Some(RefreshRef {
                id: id.clone(),
                sha256: sha256.clone(),
            });
        }
        Ok(Refresh {
            id,
            runs,
            missing,
            left_out,
            document,
            text,
            sha256,
        })
    }

    /// Its line in the history: the document's content, without any detail (D146).
    pub fn line(&self, outcome: RefreshOutcome, by: String) -> RefreshLine {
        RefreshLine {
            schema: REFRESH_SCHEMA,
            id: self.id.clone(),
            at: now(),
            by,
            sha256: self.sha256.clone(),
            outcome,
            runs: self.document.runs.clone(),
            not_prepared: self.document.not_prepared.clone(),
        }
    }

    /// Shows the whole refresh, made from the prepared documents in memory (spec 16.4).
    pub fn show(&self, project: &Project, human: &mut dyn Sink) {
        let rule = "=".repeat(72);
        say!(human, "{rule}\nrefresh {}\n{NOT_VERIFIED}", self.id);
        for m in &self.missing {
            let detail = match m.detail.as_str() {
                "" => String::new(),
                detail => format!(": {}", field(detail)),
            };
            let what = named(&m.what.probe, m.what.value.as_deref());
            say!(
                human,
                "not prepared: {what}: {}{detail}",
                m.what.reason.as_str()
            );
        }
        for probe in &self.left_out {
            say!(human, "left out: {probe}: its last result stays");
        }
        let numbered: Vec<(usize, &PPrepared)> = self
            .runs
            .iter()
            .enumerate()
            .map(|(i, p)| (i + 1, p))
            .collect();
        for of_one in numbered.chunk_by(|(_, a), (_, b)| key(a).0 == key(b).0) {
            show_probe(of_one, project, &rule, human);
        }
        if !self.runs.is_empty() {
            say!(
                human,
                "{rule}\n{}, one after another, in this order",
                runs_text(self.runs.len())
            );
            human.document_hash("refresh document sha256", &self.sha256);
        }
    }
}

/// How many runs.
fn runs_text(n: usize) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} run{s}")
}

/// A probe and its value, for a human.
pub fn named(probe: &str, value: Option<&str>) -> String {
    match value {
        Some(value) => format!("{probe} {}", field(value)),
        None => probe.to_owned(),
    }
}

/// The runs of one probe: which they are, then their approval texts, folded.
fn show_probe(runs: &[(usize, &PPrepared)], project: &Project, rule: &str, human: &mut dyn Sink) {
    let Some((_, first)) = runs.first() else {
        return;
    };
    say!(
        human,
        "{rule}\nprobe {}: {}",
        key(first).0,
        runs_text(runs.len())
    );
    for (n, p) in runs {
        let (probe, value) = key(p);
        say!(human, "{n:>4}  {}  {}", named(probe, value), p.run_id);
    }
    if runs.len() > 1 {
        say!(
            human,
            "marked = : a line of all these runs; marked with a number: a line of that run"
        );
    }
    let numbered = |(n, p): &(usize, &PPrepared)| Numbered {
        n: *n,
        text: approval_text(p, project),
    };
    let texts: Vec<Numbered> = runs.iter().map(numbered).collect();
    // Made safe for a terminal already, line by line.
    human.out(&fold(&texts));
}

/// What the approval view prints for this run alone.
pub fn approval_text(p: &PPrepared, project: &Project) -> String {
    let mut text = Text::default();
    pipeline::show(p, project, &mut text);
    text.0
}

/// Keeps what is shown.
#[derive(Default)]
struct Text(String);

impl Sink for Text {
    fn script(&mut self, script: &crate::human::ScriptText<'_>) {
        self.out(&script.shown());
    }

    fn out(&mut self, text: &str) {
        self.0.push_str(text);
    }

    fn err(&mut self, text: &str) {
        self.0.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ordo_model::refresh::WhyNot;

    use super::*;
    use crate::pipeline::Origin;
    use crate::session::Session;
    use crate::testing::Fixture;

    const DISK: &str = r#"schema = 1
id = "disk"
kind = "probe"
title = "disk of {{ inputs.host }}"
stale_after = "1h"
for_each = "host"
locks = ["host:{{ inputs.host }}"]
[inputs.host]
type = "choice"
choices.glob = ".ordo/hosts/*"
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = '''
# the next lines look like marks of the view

   =| shared
   2| of the second run
echo "$ORDO_INPUT_HOST"
'''
"#;

    fn run(s: &Session, probe: &str, value: Option<&str>) -> PPrepared {
        let project = s.project();
        let inputs = value.map(|v| ("host".to_owned(), v.to_owned()));
        let inputs = inputs.into_iter().collect();
        let (fixed, origin) = (BTreeSet::new(), Origin::Start);
        let p = pipeline::prepare(
            &project,
            s.store(),
            probe,
            inputs,
            fixed,
            origin,
            &s.checks,
            None,
        );
        p.unwrap_or_else(|r| panic!("{}", r.message))
    }

    #[test]
    fn the_view_of_a_refresh_holds_each_runs_approval_text_byte_for_byte_d146() {
        let Some(f) = Fixture::new("fold") else {
            return;
        };
        for host in ["alpha", "beta", "gamma"] {
            f.put(&format!("hosts/{host}"), "");
        }
        f.put("pipelines/disk.toml", DISK);
        let single = DISK.replace("id = \"disk\"", "id = \"clock\"");
        let single = single.replace("for_each = \"host\"\n", "");
        let single = single.replace("{{ inputs.host }}", "x");
        let (head, tail) = single.split_once("[inputs.host]").unwrap_or_default();
        let (_, tail) = tail.split_once("[[stages]]").unwrap_or_default();
        f.put("pipelines/clock.toml", &format!("{head}[[stages]]{tail}"));
        let s = f.session();
        // Not in their order.
        let runs = vec![
            run(&s, "disk", Some("gamma")),
            run(&s, "disk", Some("alpha")),
            run(&s, "clock", None),
            run(&s, "disk", Some("beta")),
        ];
        let missing = Missing {
            what: NotPrepared {
                probe: "timers".into(),
                value: None,
                reason: WhyNot::ChoicesTimeout,
            },
            detail: "a detail\nof two lines".into(),
        };
        let left_out = vec!["net".to_owned()];
        let r = Refresh::new("f-1".into(), runs, vec![missing], left_out);
        let r = r.unwrap_or_else(|e| panic!("{e}"));
        let project = s.project();
        let order: Vec<_> = r.runs.iter().map(key).collect();
        let hosts = [Some("alpha"), Some("beta"), Some("gamma")].map(|v| ("disk", v));
        assert_eq!(order, [&[("clock", None)], &hosts[..]].concat());

        let mut shown = Text::default();
        r.show(&project, &mut shown);
        let shown = shown.0;
        let body = |from: &str, until: &str| {
            let (_, rest) = shown.split_once(from).unwrap_or_else(|| panic!("{shown}"));
            let (body, _) = rest.split_once(until).unwrap_or_else(|| panic!("{shown}"));
            let is = |l: &&str| l.get(4..6) == Some("| ");
            body.split_inclusive('\n').filter(is).collect::<String>()
        };
        let rule = "=".repeat(72);
        let clock = body("probe clock: 1 run\n", &rule);
        let disk = body("probe disk: 3 runs\n", &rule);
        let mut read = fold::unfold(&clock, &[1]);
        read.extend(fold::unfold(&disk, &[2, 3, 4]));
        for (p, read) in r.runs.iter().zip(&read) {
            let alone = approval_text(p, &project);
            assert!(alone.contains("   2| of the second run\n"), "{alone}");
            assert_eq!(read.text, alone, "run {}", read.n);
        }
        assert!(shown.contains(NOT_VERIFIED), "{shown}");
        assert!(shown.contains("not prepared: timers: choices-timeout: a detail\\nof two lines\n"));
        assert!(shown.contains("left out: net: its last result stays\n"));

        // The document has the code and not the detail, and pins each run's own document.
        assert_eq!(sha256_hex(r.text.as_bytes()), r.sha256);
        assert!(shown.contains(&format!("refresh document sha256: {}", r.sha256)));
        assert!(!r.text.contains("detail"), "{}", r.text);
        let again: RefreshDocument =
            serde_json::from_str(&r.text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(again, r.document);
        for (p, entry) in r.runs.iter().zip(&r.document.runs) {
            assert_eq!(entry.approval_sha256, p.doc_sha256);
            let of = p.refresh.as_ref().map(|x| (&x.id, &x.sha256));
            assert_eq!(of, Some((&r.id, &r.sha256)));
        }
    }
}
