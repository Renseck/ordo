//! Tests of 5 Status: the page of the probes next to what `ordo status --probes` prints.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ordo_operator::refresh::page::Pages;
use ratatui::crossterm::event::KeyCode;

use crate::read::Snapshot;
use crate::testing::{Operated, draw};

/// A probe with a value per file in `.ordo/hosts`; `b` fails its gate.
const DISK: &str = r#"schema = 1
id = "disk"
kind = "probe"
title = "disk of {{ inputs.host }}"
stale_after = "1h"
for_each = "host"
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
  script = """
case $ORDO_INPUT_HOST in *a*) n=12 ;; *) n=91 ;; esac
ordo_gate used $n; ordo_info told secret-$n
"""
  [[stages.steps.gates]]
  name = "used"
  int = { lt = 80 }
"#;

fn with_probes(tag: &str) -> Option<Operated> {
    Operated::with(tag, |f| {
        f.put("pipelines/disk.toml", DISK);
        f.put("hosts/a", "");
        f.put("hosts/b", "");
    })
}

/// The same, refreshed once.
fn refreshed(tag: &str) -> Option<Operated> {
    let mut o = with_probes(tag)?;
    let refresh = o.s.refresh(&[]).unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(refresh, true);
    o.until("approve 2 runs: type");
    o.approve();
    let end = Instant::now() + Duration::from_secs(60);
    while !o.s.flows().iter().any(|f| f.ended.is_some()) {
        assert!(Instant::now() < end, "{}", o.see());
        std::thread::sleep(Duration::from_millis(20));
    }
    o.until("ended, exit");
    o.key(KeyCode::Esc);
    o.typed("5");
    Some(o)
}

fn read(o: &mut Operated) -> Snapshot {
    Snapshot::read(&o.s, &o.c.watching(), &Snapshot::default())
}

fn pages(seen: &Snapshot) -> &Pages {
    let probes = seen.probes.as_ref().unwrap_or_else(|| panic!("not read"));
    let read = probes.read.as_ref();
    read.unwrap_or_else(|f| panic!("{}", f.message))
}

#[test]
fn a_probe_that_was_never_refreshed_is_a_stale_row() {
    let Some(mut o) = with_probes("status-never") else {
        return;
    };
    o.typed("5");
    let seen = o.see();
    for text in [
        "[5 Status]",
        "ordo cannot verify that a probe only reads",
        "Probes: 1 · stale 2 · failed 0 · not released 0",
        "> – no attempt",
        "STALE never refreshed",
        "Obligations: open 0",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.key(KeyCode::Enter);
    assert!(o.see().contains("there is no run of it"));
}

#[test]
fn the_human_sees_every_value_and_j_shows_what_the_agent_sees() {
    let Some(mut o) = refreshed("status-values") else {
        return;
    };
    for (width, height) in [(140, 40), (100, 30)] {
        let seen = o.see_in(width, height);
        for text in [
            "Probes: 1 · stale 0 · failed 1 · not released 2",
            "> ✓ succeeded ⊘",
            "  ✗ failed ⊘",
            "disk of {{ inputs.host }}",
            "told = secret-12",
            "actual 12",
        ] {
            assert!(seen.contains(text), "{width}: {text}:\n{seen}");
        }
        // The columns of gates are only where the detail is below the lists.
        assert_eq!(seen.contains("1 FAIL"), width < 140, "{seen}");
    }
    let seen = o.see();
    assert!(seen.contains("not released: actual values"), "{seen}");
    o.typed("J");
    let seen = o.see();
    assert!(seen.contains("what the agent sees"), "{seen}");
    o.key(KeyCode::End);
    assert!(!o.see().contains("secret-"), "the agent's page has none");
    o.key(KeyCode::Esc);

    // Released: the same values, and no mark any more.
    let seen = read(&mut o);
    let run = pages(&seen).human.probes[0].results[0].newest.run.clone();
    let run = run.unwrap_or_default();
    o.key(KeyCode::Enter);
    assert!(o.see().contains(&run), "Enter opens the record");
    o.key(KeyCode::Esc);
    let release = o.s.release(&run);
    let release = release.unwrap_or_else(|f| panic!("{}", f.message));
    o.c.watch(release, true);
    o.until("release the full record");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("ended, exit 0");
    o.key(KeyCode::Esc);
    let seen = o.until("not released 1");
    assert!(!seen.contains("✓ succeeded ⊘"), "{seen}");
}

#[test]
fn both_pages_have_the_same_rows_and_differ_only_in_what_is_withheld() {
    let Some(mut o) = refreshed("status-same") else {
        return;
    };
    let seen = read(&mut o);
    let Pages { agent, human, .. } = pages(&seen);
    let mut without = human.clone();
    for r in without.probes.iter_mut().flat_map(|p| &mut p.results) {
        assert!(!r.newest.infos.is_empty(), "the human has the infos");
        r.newest.infos.clear();
        for g in &mut r.newest.gates {
            assert!(g.actual.is_some(), "the human has the actual values");
            g.actual = None;
        }
    }
    assert_eq!(&without, agent);
}

#[test]
fn the_age_grows_without_a_key_and_without_a_reading() {
    let Some(mut o) = refreshed("status-age") else {
        return;
    };
    let seen = Arc::new(read(&mut o));
    o.c.update(Arc::clone(&seen));
    let first = draw(140, 40, |f| o.c.draw(f));
    let end = Instant::now() + Duration::from_secs(20);
    while draw(140, 40, |f| o.c.draw(f)) == first {
        assert!(Instant::now() < end, "{first}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn tab_goes_round_the_three_panes_and_the_detail_is_of_the_last_list() {
    let Some(mut o) = with_probes("status-panes") else {
        return;
    };
    let opened = o.f.store();
    let opened = opened.open_obligation("arm:x", "r-1", "main", "2026-01-01T00:00:00Z");
    opened.unwrap_or_else(|e| panic!("{e}"));
    o.typed("5");
    assert!(o.see().contains("Enter record"));
    o.key(KeyCode::Tab);
    let seen = o.see();
    assert!(seen.contains("d dismiss with a note"), "{seen}");
    assert!(seen.contains("Obligation: open arm:x"), "{seen}");
    o.key(KeyCode::Tab);
    let seen = o.see();
    assert!(!seen.contains("d dismiss with a note"), "{seen}");
    assert!(seen.contains("Obligation: open arm:x"), "{seen}");
    o.key(KeyCode::Tab);
    let seen = o.see();
    assert!(seen.contains("Enter record"), "{seen}");
    assert!(!seen.contains("Obligation: open arm:x"), "{seen}");
    // Back from the probes is their own detail.
    o.key(KeyCode::BackTab);
    let seen = o.see();
    assert!(!seen.contains("Enter record"), "{seen}");
    assert!(seen.contains("stale after"), "{seen}");
}

#[test]
fn a_history_that_cannot_be_read_makes_all_stale_here_and_in_health() {
    let Some(mut o) = refreshed("status-history") else {
        return;
    };
    let path = o.f.store().dir().join("refreshes.jsonl");
    std::fs::write(&path, "broken\n").unwrap_or_else(|e| panic!("{e}"));
    let seen = o.see();
    for text in [
        "▲ REFRESH HISTORY UNREADABLE: refreshes.jsonl, line 1",
        "Every result is stale until the file is moved aside",
        "ALL STALE",
        "STALE the refresh history cannot",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.typed("7");
    let seen = o.see();
    assert!(seen.contains("refresh history"), "{seen}");
}

#[test]
fn without_a_probe_the_obligations_have_the_keys() {
    let Some(mut o) = Operated::new("status-none") else {
        return;
    };
    o.typed("5");
    let seen = o.see();
    assert!(seen.contains("Probes: no probe is defined"), "{seen}");
    assert!(seen.contains("A probe is a pipeline with kind"), "{seen}");
    assert!(seen.contains("d dismiss with a note"), "{seen}");
}
