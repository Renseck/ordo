use std::sync::{Arc, Mutex};

use ordo_model::facts::OperatorClient;
use ordo_model::record::RunState;
use ordo_model::refresh::{RefreshOutcome, WhyNot};
use ordo_store::locks::acquire_all;

use super::prepare::{Prepared, choose, prepare};
use super::*;
use crate::choices::Halt;
use crate::exit::Exit;
use crate::human::{Interrupt, Line};
use crate::session::Session;
use crate::testing::{Fixture, Says};

/// A probe whose values come from a command.
const TIMERS: &str = r#"schema = 1
id = "timers"
kind = "probe"
title = "timers of {{ inputs.host }}"
stale_after = "1h"
for_each = "host"
locks = ["host:{{ inputs.host }}"]
[inputs.host]
type = "choice"
choices.command = { executor = "sh", timeout = "20s", script = '''
SCRIPT
''' }
[[stages]]
id = "only"
  [[stages.steps]]
  id = "look"
  type = "run"
  executor = "sh"
  timeout = "1m"
  no_gates = "demo"
  script = 'echo "$ORDO_INPUT_HOST"'
"#;

/// What every failing command says; no file of the refresh may hold it.
const DETAIL: &str = "detail-7f";

struct Case {
    f: Fixture,
    script: String,
}

impl Case {
    /// A project with this probe `timers`, from a ref.
    fn new(tag: &str, script: &str) -> Option<Case> {
        let f = Fixture::new(tag)?;
        f.edit(
            "[policy.definitions]\n",
            "[policy.definitions]\nref = \"main\"\n",
        );
        f.edit(
            "routed = false\n",
            "routed = false\nlocks = [\"host:sh\"]\n",
        );
        Some(Case {
            f,
            script: script.to_owned(),
        })
    }

    fn session(&self) -> Session {
        self.session_with("20s")
    }

    /// The same, with this timeout for the command.
    fn session_with(&self, timeout: &str) -> Session {
        let text = TIMERS.replace("SCRIPT", &self.script);
        let text = text.replace("timeout = \"20s\"", &format!("timeout = \"{timeout}\""));
        self.f.put("pipelines/timers.toml", &text);
        self.f.commit();
        self.f.session()
    }
}

/// Prepares every probe; what came of it and what was shown.
fn all(s: &Session, human: &mut Says) -> Prepared {
    let project = s.project();
    let chosen = choose(&project, &[]).unwrap_or_else(|f| panic!("{}", f.message));
    let p = prepare(&project, s.store(), &s.checks, &chosen, human);
    p.unwrap_or_else(|f| panic!("{}", f.message))
}

fn refresh(p: Prepared) -> Refresh {
    match p {
        Prepared::Refresh(r) => *r,
        Prepared::AllLeftOut => panic!("left out"),
        Prepared::Stopped => panic!("stopped"),
    }
}

fn why(r: &Refresh) -> Vec<(&str, Option<&str>, WhyNot)> {
    let what = r.missing.iter().map(|m| &m.what);
    what.map(|w| (w.probe.as_str(), w.value.as_deref(), w.reason))
        .collect()
}

#[test]
fn a_command_that_gives_no_values_leaves_its_probe_not_prepared_with_a_code_only_d149() {
    type With = fn(&Case) -> Option<ordo_store::locks::HeldLocks>;
    let nothing: With = |_| None;
    let locked: With = |c| {
        let held = acquire_all(c.f.store().dir(), &["host:sh".to_owned()]);
        Some(held.unwrap_or_else(|e| panic!("{e}")))
    };
    let redact: With = |c| {
        let rule = "[[policy.redact]]\nname = \"token\"\npattern = \"tok-[a-z]+\"\n";
        c.f.edit("[policy.approval]", &format!("{rule}[policy.approval]"));
        None
    };
    let blackout: With = |c| {
        let window = "[[resources.blackout]]\nresource = \"host:*\"\nfrom = \"00:00\"\n\
            to = \"23:59\"\ntz = \"UTC\"\nmargin_minutes = 2\n";
        let days = "weekdays = [\"Mon\", \"Tue\", \"Wed\", \"Thu\", \"Fri\", \"Sat\", \"Sun\"]\n";
        c.f.edit(
            "[policy.definitions]",
            &format!("{window}{days}[policy.definitions]"),
        );
        None
    };
    let check: With = |c| {
        let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh).unwrap_or_default();
        let check = format!(
            "check = ['{}', '-c', 'exit 1']\ncheck_timeout = \"30s\"\n",
            c.f.slashes(&sh)
        );
        c.f.edit("routed = false\n", &format!("routed = false\n{check}"));
        None
    };
    let worktree: With = |c| {
        c.f.edit("ref = \"main\"\n", "");
        None
    };
    let rows: &[(&str, &str, With, WhyNot)] = &[
        ("empty", "echo; echo", nothing, WhyNot::NoValues),
        ("rc", "echo a; exit 3", nothing, WhyNot::ChoicesFailed),
        (
            "timeout",
            "while :; do :; done",
            nothing,
            WhyNot::ChoicesTimeout,
        ),
        (
            "cancel",
            "while :; do :; done",
            nothing,
            WhyNot::ChoicesCancelled,
        ),
        ("twice", "echo a; echo a", nothing, WhyNot::ChoicesInvalid),
        ("dash", "echo -", nothing, WhyNot::ChoicesInvalid),
        ("redacted", "echo tok-abc", redact, WhyNot::ChoicesInvalid),
        ("busy", "echo a", locked, WhyNot::LockBusy),
        ("blackout", "echo a", blackout, WhyNot::Blackout),
        ("check", "echo a", check, WhyNot::PolicyExecutorCheck),
        ("worktree", "echo a", worktree, WhyNot::PolicyDefinitions),
    ];
    for (tag, script, with, reason) in rows {
        let script = format!("echo {DETAIL} >&2\n{script}");
        let Some(c) = Case::new(&format!("why-{tag}"), &script) else {
            return;
        };
        let _held = with(&c);
        let s = c.session_with(match *tag {
            "timeout" => "1s",
            _ => "20s",
        });
        let mut human = Says::yes();
        if *tag == "cancel" {
            human.press = Box::new(|| Interrupt::Confirmed);
        }
        let r = refresh(all(&s, &mut human));
        assert_eq!(
            why(&r),
            [("timers", None, *reason)],
            "{tag}: {}",
            human.shown
        );
        assert!(r.runs.is_empty(), "{tag}");
        // Its run ended rejected, so it is no result.
        let look = results::look(s.store(), OperatorClient::Running);
        let ended: Vec<_> = look.runs.values().map(|r| r.end).collect();
        let runs = usize::from(*reason != WhyNot::PolicyDefinitions);
        assert_eq!(ended, vec![Some(RunState::Rejected); runs], "{tag}");
        // The operator reads why; the files have the code and nothing else.
        let mut view = Says::yes();
        r.show(&s.project(), &mut view);
        let told = format!("not prepared: timers: {}: ", reason.as_str());
        assert!(view.shown.contains(&told), "{tag}: {}", view.shown);
        let detail = &r.missing[0].detail;
        let line = r.line(RefreshOutcome::NothingPrepared, "someone".into());
        let line = serde_json::to_string(&line).unwrap_or_default();
        for file in [&r.text, &line] {
            assert!(file.contains(reason.as_str()), "{tag}: {file}");
            assert!(
                !detail.is_empty() && !file.contains(detail.as_str()),
                "{tag}: {file}"
            );
            for part in [DETAIL, "tok-abc", "given twice", "exited with", "host:sh"] {
                assert!(!file.contains(part), "{tag}: {file}");
            }
        }
        assert!(!view.shown.contains("tok-abc"), "{tag}: {}", view.shown);
    }
}

#[test]
fn what_a_command_stopped_on_has_its_code_d149() {
    let of = |reason: &str| Halt::Refused {
        state: RunState::Rejected,
        reason: reason.into(),
        exit: Exit::Policy,
        message: "m".into(),
    };
    let left = ordo_exec::process::STREAM_LEFT_OPEN;
    let dirty = format!("{}{}", crate::runs::POLICY_PREFIX, ordo_exec::dirty::FAILED);
    for (halt, want) in [
        (Halt::Ended(left, "m".into()), WhyNot::StreamLeftOpen),
        (Halt::Ended("spawn", "m".into()), WhyNot::ChoicesFailed),
        (of("policy-head"), WhyNot::PolicyHead),
        (of("policy-dirty"), WhyNot::PolicyDirty),
        (of("policy-filter"), WhyNot::PolicyFilter),
        (of(&dirty), WhyNot::PolicyDirtyCheckFailed),
        (of(crate::choices::TREE_CHANGED), WhyNot::PrepareFailed),
        (Halt::Invalid("m".into()), WhyNot::PrepareFailed),
    ] {
        assert_eq!(halt.why_not(), (want, "m".to_owned()));
    }
}

#[test]
fn every_run_of_a_command_has_all_its_values_and_names_the_run_with_its_record_d149() {
    let Some(c) = Case::new("values", "echo beta; echo; echo alpha") else {
        return;
    };
    let s = c.session();
    let mut human = Says::yes();
    let r = refresh(all(&s, &mut human));
    assert_eq!(why(&r), []);
    let made = s.store().runs().unwrap_or_default();
    assert_eq!(made.len(), 1, "only the run of the command is on disk");
    let values: Vec<_> = r.runs.iter().map(|p| p.inputs["host"].as_str()).collect();
    assert_eq!(values, ["alpha", "beta"]);
    assert_eq!(
        r.runs[0].run_id, made[0],
        "it is the run of the first value"
    );
    let project = s.project();
    for p in &r.runs {
        let doc = pipeline::document(p, &project);
        assert_eq!(
            doc["choices"][0]["values"],
            serde_json::json!(["beta", "alpha"])
        );
        assert_eq!(doc["choices_run"], made[0].as_str());
        assert_eq!(p.doc_sha256, sha256_hex(doc.to_string().as_bytes()));
    }
    assert_eq!(r.document.runs[1].approval_sha256, r.runs[1].doc_sha256);
}

#[test]
fn a_value_that_cannot_be_used_leaves_out_that_value_only() {
    let Some(c) = Case::new("one-value", "echo 'a b'; echo c") else {
        return;
    };
    let s = c.session();
    let r = refresh(all(&s, &mut Says::yes()));
    assert_eq!(why(&r), [("timers", Some("a b"), WhyNot::Invalid)]);
    let made = s.store().runs().unwrap_or_default();
    // The run of the command goes to the first value that has one.
    assert_eq!((r.runs.len(), &r.runs[0].run_id), (1, &made[0]));

    // With none it ends, and is no result.
    let Some(c) = Case::new("no-value", "echo 'a b'") else {
        return;
    };
    let s = c.session();
    let r = refresh(all(&s, &mut Says::yes()));
    assert_eq!(why(&r), [("timers", Some("a b"), WhyNot::Invalid)]);
    let look = results::look(s.store(), OperatorClient::Running);
    let ended: Vec<_> = look.runs.values().map(|r| r.end).collect();
    assert_eq!(ended, [Some(RunState::Rejected)]);
}

#[test]
fn a_no_leaves_the_probe_out_and_ctrl_c_declines_the_whole_refresh_d149() {
    let Some(c) = Case::new("leave", "echo a") else {
        return;
    };
    let second = TIMERS.replace("id = \"timers\"", "id = \"units\"");
    c.f.put("pipelines/units.toml", &second.replace("SCRIPT", "echo b"));
    let s = c.session();
    let asked = Arc::new(Mutex::new(0));
    let nth = |n: i32, line: Line| {
        let asked = Arc::clone(&asked);
        *asked.lock().unwrap_or_else(|e| panic!("{e}")) = 0;
        Says::new(move |_| {
            let mut asked = asked.lock().unwrap_or_else(|e| panic!("{e}"));
            *asked += 1;
            match *asked == n {
                true => line.clone(),
                false => Line::Text("y".into()),
            }
        })
    };
    let rejected = || {
        let look = results::look(s.store(), OperatorClient::Running);
        let ended = look
            .runs
            .values()
            .filter(|r| r.end == Some(RunState::Rejected));
        let defined = results::defined(&s.project());
        let all = look.results(&defined, jiff::Timestamp::now());
        let attempts = all.iter().flat_map(|p| &p.results);
        assert!(attempts.into_iter().all(|r| r.newest.is_none()), "{all:?}");
        ended.count()
    };
    let r = refresh(all(&s, &mut nth(1, Line::Text("n".into()))));
    assert_eq!(
        (r.left_out.as_slice(), r.runs.len()),
        (&["timers".to_owned()][..], 1)
    );
    assert_eq!(why(&r), []);
    assert_eq!(rejected(), 1);

    // The run of the first command ends with it.
    let stopped = all(&s, &mut nth(2, Line::Interrupt));
    assert!(matches!(stopped, Prepared::Stopped));
    assert_eq!(rejected(), 3);

    let none = all(&s, &mut Says::new(|_| Line::Text(String::new())));
    assert!(matches!(none, Prepared::AllLeftOut));
    assert_eq!(rejected(), 5);
}

#[test]
fn a_glob_gives_its_values_or_the_reason_and_only_probes_are_chosen() {
    let Some(f) = Fixture::new("globs") else {
        return;
    };
    let glob = |id: &str, dir: &str| {
        let head = TIMERS.replace("id = \"timers\"", &format!("id = \"{id}\""));
        let (head, rest) = head.split_once("choices.command").unwrap_or_default();
        let (_, tail) = rest.split_once("''' }\n").unwrap_or_default();
        let text = format!("{head}choices.glob = \".ordo/{dir}/*\"\n{tail}");
        f.put(&format!("pipelines/{id}.toml"), &text);
    };
    for (id, file) in [("dash", "-"), ("ok", "a"), ("token", "tok-abc")] {
        glob(id, id);
        f.put(&format!("{id}/{file}"), "");
    }
    glob("absent", "absent");
    let rule = "[[policy.redact]]\nname = \"token\"\npattern = \"tok-[a-z]+\"\n";
    f.edit("[policy.approval]", &format!("{rule}[policy.approval]"));
    f.put(
        "pipelines/plain.toml",
        "schema = 1\nid = \"plain\"\nkind = \"pipeline\"\ntitle = \"t\"\n[[stages]]\nid = \"s\"\n\
         [[stages.steps]]\nid = \"a\"\ntype = \"approve\"\n",
    );
    let s = f.session();
    let r = refresh(all(&s, &mut Says::yes()));
    assert_eq!(
        why(&r),
        [
            ("absent", None, WhyNot::NoValues),
            ("dash", None, WhyNot::ChoicesInvalid),
            ("token", None, WhyNot::ChoicesInvalid),
        ]
    );
    assert!(!r.text.contains("tok-abc"), "{}", r.text);
    assert_eq!(r.runs.len(), 1);
    assert!(
        s.store().runs().unwrap_or_default().is_empty(),
        "nothing is made yet"
    );

    let project = s.project();
    let named = |n: &str| choose(&project, &[n.to_owned()]).map_err(|f| f.exit);
    assert_eq!(named("ok"), Ok(vec!["ok".to_owned()]));
    assert_eq!(named("plain"), Err(Exit::Invalid));
    assert_eq!(named("nope"), Err(Exit::NotFound));
}
