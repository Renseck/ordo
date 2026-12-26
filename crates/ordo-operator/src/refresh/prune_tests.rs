//! What `ordo prune` keeps of the runs of probes (D155), on real refreshes.

use ordo_store::ProjectStore;

use super::flow_tests::{exit, probe, refresh};
use crate::exit::Exit;
use crate::human::{Kind, Line, Question};
use crate::session::Session;
use crate::testing::{Fixture, Says, agreed};

/// Every run is past `[retention]`, but the `min` newest.
fn retain(f: &Fixture, min: u8) {
    let text = format!(
        "[retention]\nkeep_days = 0\nkeep_failed_days = 0\nkeep_min_runs = {min}\n[policy.definitions]\n"
    );
    f.edit("[policy.definitions]\n", &text);
}

/// Refreshes `probe` and gives the runs that this made.
fn refreshed(s: &Session, probe: &str, human: Says, end: Exit) -> Vec<String> {
    let before = s.store().runs().unwrap_or_default();
    let (got, shown) = refresh(s, &[probe], human);
    assert_eq!(exit(got), end, "{shown}");
    let mut runs = s.store().runs().unwrap_or_default();
    runs.retain(|r| !before.contains(r));
    runs
}

/// `ordo prune` with `human`: its exit code and what it said.
fn prune(s: &Session, mut human: Says) -> (Exit, String) {
    let end = s.prune(&mut human).unwrap_or_else(|f| {
        human.shown.push_str(&f.message);
        f.exit
    });
    (end, human.shown)
}

/// The runs that are left, in the order of `all`.
fn left<'a>(store: &ProjectStore, all: &[&'a String]) -> Vec<&'a String> {
    let there = |r: &&&String| store.run_dir(r).is_dir();
    all.iter().filter(there).copied().collect()
}

#[test]
fn the_attempt_that_counts_stays_while_a_newer_rejected_run_exists_d155() {
    let Some(f) = Fixture::new("prune-counts") else {
        return;
    };
    retain(&f, 0);
    // Its command's run is there before the document is declined.
    f.edit(
        "[policy.definitions]\n",
        "[policy.definitions]\nref = \"main\"\n",
    );
    let head = "for_each = \"host\"\n[inputs.host]\ntype = \"choice\"\n\
        choices.command = { executor = \"sh\", timeout = \"20s\", script = \"echo a; echo b\" }";
    probe(&f, "listed", head, "");
    f.commit();
    let s = f.session();
    let old = refreshed(&s, "listed", Says::yes(), Exit::Ok);
    let new = refreshed(&s, "listed", Says::yes(), Exit::Ok);
    let declines = Says::new(|q: &Question| match q.kind {
        Kind::RunHash => Line::Text("n".into()),
        _ => agreed(q),
    });
    let rejected = refreshed(&s, "listed", declines, Exit::Rejected);
    assert_eq!((old.len(), new.len(), rejected.len()), (2, 2, 1));

    let (end, shown) = prune(&s, Says::yes());
    assert_eq!(end, Exit::Ok, "{shown}");
    assert!(shown.contains("pruned 3"), "{shown}");
    let all: Vec<&String> = old.iter().chain(&new).chain(&rejected).collect();
    assert_eq!(left(s.store(), &all), [&new[0], &new[1]], "{shown}");

    // Once the probe is no longer defined nothing keeps them.
    let path = f.root.join("repo/.ordo/pipelines/listed.toml");
    std::fs::remove_file(path).unwrap_or_else(|e| panic!("{e}"));
    f.commit();
    let (end, shown) = prune(&s, Says::yes());
    assert_eq!(end, Exit::Ok, "{shown}");
    assert_eq!(left(s.store(), &all), Vec::<&String>::new(), "{shown}");
}

#[test]
fn without_a_usable_history_no_run_of_a_probe_is_offered_d155() {
    let Some(f) = Fixture::new("prune-history") else {
        return;
    };
    retain(&f, 0);
    probe(&f, "one", "", "");
    let s = f.session();
    let mut all = refreshed(&s, "one", Says::yes(), Exit::Ok);
    all.extend(refreshed(&s, "one", Says::yes(), Exit::Ok));
    let all: Vec<&String> = all.iter().collect();
    let path = s.store().refreshes_path();
    let whole = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    let (first, second) = whole.split_once('\n').unwrap_or_default();
    let states = [
        (Some(format!("{first}\nno json\n{second}")), ", line 2: "),
        (Some(String::new()), "it has no line"),
        (None, "it is missing"),
    ];
    for (text, why) in states {
        match text {
            Some(text) => std::fs::write(&path, text),
            None => std::fs::remove_file(&path),
        }
        .unwrap_or_else(|e| panic!("{e}"));
        let never = Says::new(|q: &Question| panic!("{}", q.prompt));
        let (end, shown) = prune(&s, never);
        assert_eq!(end, Exit::State, "{shown}");
        let says = "ordo: 2 runs of probes are kept: ";
        for text in [says, &*path.to_string_lossy(), why, "nothing to prune"] {
            assert!(shown.contains(text), "{text}: {shown}");
        }
        assert_eq!(left(s.store(), &all), all);
    }
    // With its history the older one goes.
    std::fs::write(&path, whole).unwrap_or_else(|e| panic!("{e}"));
    let (end, shown) = prune(&s, Says::yes());
    assert_eq!(end, Exit::Ok, "{shown}");
    assert_eq!(left(s.store(), &all).len(), 1);
}

/// Answers the prune's question with `y`, after `meanwhile`.
fn after(meanwhile: impl Fn() + Send + 'static) -> Says {
    Says::new(move |q: &Question| {
        meanwhile();
        agreed(q)
    })
}

#[test]
fn a_run_that_came_to_count_while_prune_waited_is_not_deleted_on_the_old_list_d155() {
    let Some(f) = Fixture::new("prune-meanwhile") else {
        return;
    };
    retain(&f, 0);
    probe(&f, "one", "", "");
    probe(&f, "two", "", "");
    let s = f.session();
    let mut all = refreshed(&s, "one", Says::yes(), Exit::Ok);
    all.extend(refreshed(&s, "one", Says::yes(), Exit::Ok));
    // By run id, as runs are ordered that no line names: the history was moved aside.
    all.sort();
    let path = s.store().refreshes_path();
    std::fs::rename(&path, path.with_extension("damaged")).unwrap_or_else(|e| panic!("{e}"));
    refreshed(&s, "two", Says::yes(), Exit::Ok);
    let all: Vec<&String> = all.iter().collect();
    // The newer one has not ended, so the older one is offered.
    f.cut_off(all[1]);
    let journal = s.store().run_dir(all[1]).join("events.jsonl");
    let ends = move || {
        let text = std::fs::read_to_string(&journal).unwrap_or_default();
        let line =
            r#"{"t":"2027-01-10T12:00:00.000Z","ev":"ended","state":"rejected","reason":"x"}"#;
        let written = std::fs::write(&journal, format!("{text}{line}\n"));
        written.unwrap_or_else(|e| panic!("{e}"));
    };
    let (end, shown) = prune(&s, after(ends));
    let (list, answered) = shown
        .split_once("pruned 0")
        .unwrap_or_else(|| panic!("{shown}"));
    assert!(
        list.starts_with(&format!("{}\n", all[0])),
        "it was offered: {shown}"
    );
    assert!(
        shown.contains("that changed after the list was shown"),
        "{shown}"
    );
    assert_eq!(end, Exit::State, "{answered}");
    assert_eq!(left(s.store(), &all), all, "{shown}");

    // The same for a history that is damaged meanwhile.
    let gone = s.store().refreshes_path();
    refreshed(&s, "two", Says::yes(), Exit::Ok);
    let before = s.store().runs().unwrap_or_default();
    let damage = move || std::fs::write(&gone, "no json\n").unwrap_or_else(|e| panic!("{e}"));
    let (end, shown) = prune(&s, after(damage));
    assert_eq!(end, Exit::State, "{shown}");
    assert!(
        shown.contains("is kept: ") && shown.contains(", line 1: "),
        "{shown}"
    );
    assert_eq!(s.store().runs().unwrap_or_default(), before);
}

#[test]
fn runs_of_probes_do_not_count_for_keep_min_runs_d155() {
    let Some(f) = Fixture::new("prune-min") else {
        return;
    };
    retain(&f, 1);
    probe(&f, "one", "", "");
    // Ended and older than the runs of the probe.
    let other = "r-20260101T000000Z-00aa".to_owned();
    let s = f.session();
    let mut all = vec![other.clone()];
    all.extend(refreshed(&s, "one", Says::yes(), Exit::Ok));
    let copied = s.store().run_dir(&all[1]);
    let dir = s.store().run_dir(&other);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    for file in ["events.jsonl", "record.json"] {
        let text = std::fs::read_to_string(copied.join(file)).unwrap_or_else(|e| panic!("{e}"));
        // The journal is compact, the record is indented.
        let other = ["", " "].map(|gap| format!("\"kind\":{gap}\"probe\""));
        let text = other.iter().fold(text, |text, kind| {
            text.replace(kind, &kind.replace("probe", "pipeline"))
        });
        assert!(text.contains("\"pipeline\""), "{text}");
        std::fs::write(dir.join(file), text).unwrap_or_else(|e| panic!("{e}"));
    }
    all.extend(refreshed(&s, "one", Says::yes(), Exit::Ok));
    let (end, shown) = prune(&s, Says::yes());
    assert_eq!(end, Exit::Ok, "{shown}");
    let all: Vec<&String> = all.iter().collect();
    assert_eq!(left(s.store(), &all), [all[0], all[2]], "{shown}");
}
