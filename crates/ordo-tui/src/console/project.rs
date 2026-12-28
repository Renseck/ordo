//! Tests of 6 Project: the executors and their checks, the policy, the locks and the windows.

use ordo_operator::testing::Fixture;
use ratatui::crossterm::event::KeyCode;

use crate::testing::Operated;

/// An executor whose check tells how often it ran and prints what has to be redacted, and
/// definitions that come from a ref, so that it runs.
fn checked(f: &Fixture) {
    let ran = f.slashes(&f.root.join("ran"));
    f.edit(
        "routed = false\n",
        &format!(
            "routed = false\n\
             check = ['SH-HERE', \"-c\", \"echo x >> '{ran}'; echo the token is hush-1; echo fine\"]\n\
             check_timeout = \"20s\"\n"
        ),
    );
    let sh = ordo_exec::shells::for_test(ordo_exec::shells::Shell::Sh);
    let sh = sh.unwrap_or_else(|| panic!("no sh"));
    f.edit("SH-HERE", &f.slashes(&sh));
    f.edit(
        "[policy.definitions]\n",
        "[[policy.redact]]\nname = \"token\"\npattern = \"hush-[0-9]\"\n\
         [policy.definitions]\nref = \"main\"\n",
    );
    f.edit(
        "allowed = [\"host:*\"]\n",
        "allowed = [\"host:*\"]\n[[resources.blackout]]\nresource = \"db:*\"\nweekdays = [\"Mon\"]\n\
         from = \"02:00\"\nto = \"03:00\"\ntz = \"Europe/Amsterdam\"\nmargin_minutes = 5\n",
    );
    f.commit();
}

fn runs(o: &Operated) -> usize {
    let ran = std::fs::read_to_string(o.f.root.join("ran"));
    ran.unwrap_or_default().lines().count()
}

fn on_project(tag: &str, before: impl FnOnce(&Fixture)) -> Option<Operated> {
    let mut o = Operated::with(tag, before)?;
    o.typed("6");
    Some(o)
}

#[test]
fn an_executor_shows_every_field_its_check_and_its_snapshot() {
    let Some(mut o) = on_project("executors", checked) else {
        return;
    };
    assert_eq!(runs(&o), 1, "the start ran it");
    let seen = o.see();
    for text in [
        "✓ verified",
        "Sh on ",
        "Local, File hand-off, no tree",
        "tty steps     yes",
        "routed        no",
        "program found yes",
        "sha256 ",
        "check         passed",
        "check rc      0",
        "2 lines; Enter shows them",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    o.key(KeyCode::Enter);
    let seen = o.see();
    assert!(seen.contains("the token is [REDACTED:token]") && seen.contains("fine"));
    assert!(!seen.contains("hush-1"), "{seen}");
    o.key(KeyCode::PageDown);
    let seen = o.see();
    assert!(seen.contains("\"handoff\": \"file\""), "{seen}");
    o.key(KeyCode::Esc);
    o.typed("J");
    let seen = o.see();
    assert!(seen.contains("\"program_resolves\":true"), "{seen}");
}

#[test]
fn the_checks_run_again_only_after_a_yes_and_never_under_a_run_d111() {
    let Some(mut o) = on_project("checks", |f| {
        checked(f);
        f.queue(1, "true");
    }) else {
        return;
    };
    o.see();
    o.typed("c");
    o.until("run the check of sh again? [y/N]");
    assert_eq!(runs(&o), 1);
    o.key(KeyCode::Enter);
    // The end is told after the text; told later it would pass for the end of the next one.
    o.until_all(&["no check was run", "executor checks: exit 0"]);
    assert_eq!(runs(&o), 1);
    o.key(KeyCode::Esc);
    o.typed("c");
    o.until("[y/N]");
    o.typed("y");
    o.key(KeyCode::Enter);
    o.until("executor checks: exit 0");
    assert_eq!(runs(&o), 2);
    assert!(o.see().contains("executor sh: check passed (verified)"));
    o.key(KeyCode::Esc);

    // A take that is open uses the executor, and shows the result it had.
    let sub = "s-20260101T000001Z-00aa";
    assert!(o.s.take(sub).is_ok());
    o.until("! 1 needs you");
    o.typed("c");
    let seen = o.until("executor checks: exit 13");
    assert!(
        seen.contains("may use one of these executors: sh"),
        "{seen}"
    );
    assert_eq!(runs(&o), 2);
}

#[test]
fn from_the_working_tree_no_check_runs_d33() {
    let Some(mut o) = on_project("checks-worktree", |f| {
        checked(f);
        f.edit("ref = \"main\"\n", "");
    }) else {
        return;
    };
    let seen = o.see();
    assert!(seen.contains("⊘ unverified"), "{seen}");
    assert!(seen.contains("no: definitions from the working tree (D33)"));
    o.typed("c");
    o.until("no check runs (D33)");
    assert_eq!(runs(&o), 0);
}

#[test]
fn the_policy_and_the_windows_are_told_and_a_redaction_rule_only_by_name() {
    let Some(mut o) = on_project("policy", checked) else {
        return;
    };
    let seen = o.see();
    for text in [
        "ref main, a dirty tree is refused",
        "flagged at the approval",
        "40 lines",
        "allowed names",
        "host:*",
        "Mon 02:00-03:00 Europe/Amsterdam",
    ] {
        assert!(seen.contains(text), "{text}:\n{seen}");
    }
    assert!(seen.contains("token") && !seen.contains("hush"), "{seen}");
    o.key(KeyCode::End);
    let seen = o.see();
    assert!(seen.contains("bundled tz database 20"), "{seen}");
    assert!(seen.contains("5 minutes before it"), "{seen}");
}

#[test]
fn a_held_lock_names_its_run_and_g_goes_there() {
    let Some(mut o) = on_project("locks", |f| {
        let gate = f.slashes(&f.root.join("go"));
        for (n, id) in [(1, "aa"), (2, "ab")] {
            let block = serde_json::json!({ "schema": 1, "kind": "block", "title": format!("lock {n}"),
                "executor": "sh", "script": format!("until [ -e '{gate}' ]; do :; done"),
                "locks": ["host:one"], "no_gates": "demo" });
            let sub = format!("s-20260101T00000{n}Z-00{id}");
            let queued = f.store().enqueue(&sub, block.to_string().as_bytes());
            queued.unwrap_or_else(|e| panic!("{e}"));
        }
    }) else {
        return;
    };
    let mut runs = Vec::new();
    for sub in ["s-20260101T000001Z-00aa", "s-20260101T000002Z-00ab"] {
        let flow = o.take(sub);
        o.until("approve: type");
        o.approve();
        o.until("► 1 running");
        let of = o.s.flows().into_iter().find(|f| f.id == flow);
        runs.push(of.and_then(|f| f.run).unwrap_or_default());
        o.key(KeyCode::Esc);
    }
    o.typed("6");
    let seen = o.until_all(&["► held", "‖ blocked"]);
    assert!(seen.contains("host:one") && seen.contains(&format!("by {}", runs[0])));
    assert!(
        seen.contains(&format!("lock host:one (holder: {})", runs[0])),
        "{seen}"
    );
    o.typed("/held");
    o.key(KeyCode::Enter);
    o.see();
    o.typed("g");
    let seen = o.see();
    assert!(seen.contains("[3 Runs]"), "{seen}");
    std::fs::write(o.f.root.join("go"), "").unwrap_or_else(|e| panic!("{e}"));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while o.s.flows().iter().any(|f| f.ended.is_none()) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(o.s.locks().is_empty());
}
