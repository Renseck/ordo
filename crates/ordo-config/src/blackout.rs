//! Blackout windows (spec 6.4, 11.2; D49, D88, D94, D97): the load checks, and whether a step
//! whose resources match a window may start now. Pure: the caller passes the clock's time.
//! Time zones come from jiff's bundled database on every OS (`tzdb-bundle-always`).

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::{Disambiguation, TimeZone};
use jiff::{SignedDuration, Timestamp};
use ordo_model::project::Blackout;
use ordo_store::locks::pattern_matches;

use crate::check::valid_pattern;

/// The jiff-tzdb crate version Cargo.lock holds (D94; a test checks Cargo.lock).
pub const TZDB_CRATE: &str = "0.1.10";

/// The IANA version of the bundled tz database (D94), e.g. `2026f`.
pub fn tzdb_version() -> Option<&'static str> {
    jiff_tzdb::VERSION
}

/// A window that applies to a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The window's `resource` pattern.
    pub resource: String,
    /// The step's lock it matched.
    pub lock: String,
    /// When the window starts.
    pub from: Timestamp,
    /// When the window ends: the step may start then (checked again).
    pub until: Timestamp,
}

fn weekday(name: &str) -> Option<Weekday> {
    Some(match name {
        "Mon" => Weekday::Monday,
        "Tue" => Weekday::Tuesday,
        "Wed" => Weekday::Wednesday,
        "Thu" => Weekday::Thursday,
        "Fri" => Weekday::Friday,
        "Sat" => Weekday::Saturday,
        "Sun" => Weekday::Sunday,
        _ => return None,
    })
}

fn hhmm(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    let two = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !two(h) || !two(m) {
        return None;
    }
    let h: i8 = h.parse().ok()?;
    let m: i8 = m.parse().ok()?;
    Time::new(h, m, 0, 0).ok()
}

/// `a-b` with 1 <= a <= b <= 31 (D88).
fn days(text: &str) -> Option<(i8, i8)> {
    let (a, b) = text.split_once('-')?;
    let a: i8 = a.parse().ok()?;
    let b: i8 = b.parse().ok()?;
    (1 <= a && a <= b && b <= 31).then_some((a, b))
}

/// The load errors of one window (spec 6.8; D49, D88).
pub fn errors(i: usize, b: &Blackout) -> Vec<String> {
    let what = format!("resources.blackout[{i}]");
    let mut errors = Vec::new();
    if !valid_pattern(&b.resource) {
        errors.push(format!(
            "{what}: resource {:?} is not a lock-name pattern",
            b.resource
        ));
    }
    if b.weekdays.is_empty() && b.days.is_none() {
        errors.push(format!("{what}: at least one of weekdays and days"));
    }
    if let Some(bad) = b.weekdays.iter().find(|d| weekday(d).is_none()) {
        errors.push(format!("{what}: weekday {bad:?} is not one of Mon..Sun"));
    }
    if let Some(d) = &b.days
        && days(d).is_none()
    {
        errors.push(format!(
            "{what}: days {d:?}: expected a-b with 1 <= a <= b <= 31 (D88)"
        ));
    }
    match (hhmm(&b.from), hhmm(&b.to)) {
        (Some(f), Some(t)) if f == t => errors.push(format!("{what}: from equals to (D49)")),
        (Some(_), Some(_)) => {}
        _ => errors.push(format!("{what}: from and to are HH:MM")),
    }
    if TimeZone::get(&b.tz).is_err() {
        errors.push(format!("{what}: tz {:?} is not in the tz database", b.tz));
    }
    errors
}

/// Whether the window's day conditions hold on `date` (D49: weekdays AND days).
fn on(b: &Blackout, date: Date) -> bool {
    let weekday_ok = b.weekdays.is_empty()
        || b.weekdays
            .iter()
            .any(|d| weekday(d) == Some(date.weekday()));
    let day_ok = b
        .days
        .as_deref()
        .and_then(days)
        .is_none_or(|(a, z)| (a..=z).contains(&date.day()));
    weekday_ok && day_ok
}

/// The window of `b` that starts on local `date`, as instants (Disambiguation::Compatible); a
/// window that crosses midnight ends the next day (D49).
fn window(b: &Blackout, tz: &TimeZone, date: Date) -> Option<(Timestamp, Timestamp)> {
    let (from, to) = (hhmm(&b.from)?, hhmm(&b.to)?);
    let end_date = if to > from {
        date
    } else {
        date.tomorrow().ok()?
    };
    let at = |d: Date, t: Time| {
        tz.to_ambiguous_zoned(d.to_datetime(t))
            .disambiguate(Disambiguation::Compatible)
            .ok()
            .map(|z| z.timestamp())
    };
    Some((at(date, from)?, at(end_date, to)?))
}

/// How far ahead [`next`] looks: a leap day that has to be one weekday comes every 28 years.
const AHEAD_DAYS: i32 = 366 * 28;

/// When `b` is in force now, or else is the next time: its start and its end. The margin before it
/// is not in it. `None`: its days never come.
pub fn next(b: &Blackout, now: Timestamp) -> Option<(Timestamp, Timestamp)> {
    let tz = TimeZone::get(&b.tz).ok()?;
    let mut date = now.to_zoned(tz.clone()).date().yesterday().ok()?;
    for _ in 0..AHEAD_DAYS {
        let found = on(b, date).then(|| window(b, &tz, date)).flatten();
        if let Some((from, until)) = found.filter(|(_, until)| now < *until) {
            return Some((from, until));
        }
        date = date.tomorrow().ok()?;
    }
    None
}

/// The first window (declared order, then by start) that intersects
/// `[now, now + margin + expected]` for one of `locks` (spec 11.2). `None`: the step may start.
pub fn blocked(
    windows: &[Blackout],
    locks: &[String],
    now: Timestamp,
    expected: SignedDuration,
) -> Option<Hit> {
    for b in windows {
        let Some(lock) = locks.iter().find(|l| pattern_matches(&b.resource, l)) else {
            continue;
        };
        let Ok(tz) = TimeZone::get(&b.tz) else {
            continue;
        };
        let margin = SignedDuration::from_mins(i64::from(b.margin_minutes));
        let horizon = now.saturating_add(margin + expected).ok()?;
        let first = now.to_zoned(tz.clone()).date().yesterday().ok()?;
        let last = horizon.to_zoned(tz.clone()).date();
        let mut date = first;
        while date <= last {
            if on(b, date)
                && let Some((from, until)) = window(b, &tz, date)
                && from <= horizon
                && now < until
            {
                return Some(Hit {
                    resource: b.resource.clone(),
                    lock: lock.clone(),
                    from,
                    until,
                });
            }
            date = date.tomorrow().ok()?;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sunday_lunch() -> Blackout {
        Blackout {
            resource: "host:*".into(),
            weekdays: vec!["Sun".into()],
            days: None,
            from: "13:00".into(),
            to: "14:00".into(),
            tz: "Europe/Amsterdam".into(),
            margin_minutes: 5,
        }
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap_or_else(|e| panic!("{e}"))
    }

    fn locks() -> Vec<String> {
        vec!["host:a".into()]
    }

    #[test]
    fn the_margin_and_the_expected_duration_reach_into_the_window() {
        let w = [sunday_lunch()];
        let zero = SignedDuration::ZERO;
        // 2026-12-20 is a Sunday; Amsterdam is +01:00 in winter: the window is 12:00-13:00Z.
        assert!(blocked(&w, &locks(), at("2026-12-20T11:50:00Z"), zero).is_none());
        let hit = blocked(&w, &locks(), at("2026-12-20T11:56:00Z"), zero);
        assert_eq!(hit.map(|h| h.until), Some(at("2026-12-20T13:00:00Z")));
        let long = SignedDuration::from_mins(20);
        assert!(blocked(&w, &locks(), at("2026-12-20T11:40:00Z"), long).is_some());
        assert!(blocked(&w, &locks(), at("2026-12-20T12:30:00Z"), zero).is_some());
        assert!(blocked(&w, &locks(), at("2026-12-20T13:00:00Z"), zero).is_none());
        assert!(
            blocked(&w, &locks(), at("2026-12-19T12:30:00Z"), zero).is_none(),
            "Saturday"
        );
        assert!(blocked(&w, &["db:a".into()], at("2026-12-20T12:30:00Z"), zero).is_none());
    }

    #[test]
    fn the_next_time_is_the_one_in_force_or_the_first_that_comes() {
        let w = sunday_lunch();
        let from = |now: &str| next(&w, at(now)).map(|(from, _)| from);
        let sunday = at("2026-12-20T12:00:00Z");
        assert_eq!(from("2026-12-17T00:00:00Z"), Some(sunday));
        assert_eq!(from("2026-12-20T12:30:00Z"), Some(sunday));
        assert_eq!(
            from("2026-12-20T13:00:00Z"),
            Some(at("2026-12-27T12:00:00Z"))
        );
        // The 31st on a Sunday: not every month, nor every year.
        let mut rare = sunday_lunch();
        rare.days = Some("31-31".into());
        let found = next(&rare, at("2026-12-20T00:00:00Z")).map(|(from, _)| from);
        assert_eq!(found, Some(at("2027-01-31T12:00:00Z")));
    }

    #[test]
    fn a_window_across_midnight_matches_on_its_start_day_and_dst_is_local_d49() {
        let mut w = sunday_lunch();
        w.from = "23:00".into();
        w.to = "01:00".into();
        let zero = SignedDuration::ZERO;
        // Sunday 23:00 local = 22:00Z; Monday 00:30 local is still that window.
        assert!(blocked(&[w.clone()], &locks(), at("2026-12-20T23:30:00Z"), zero).is_some());
        // Monday 23:30 local starts no window: Monday is not a listed day.
        assert!(blocked(&[w.clone()], &locks(), at("2026-12-21T22:30:00Z"), zero).is_none());
        // Summer time: 2026-06-07 is a Sunday, Amsterdam +02:00: 13:00 local = 11:00Z.
        let s = [sunday_lunch()];
        assert!(blocked(&s, &locks(), at("2026-06-07T11:30:00Z"), zero).is_some());
        assert!(blocked(&s, &locks(), at("2026-06-07T12:30:00Z"), zero).is_none());
    }

    #[test]
    fn weekdays_and_days_combine_with_and_and_a_missing_day_never_matches_d88() {
        let mut w = sunday_lunch();
        w.days = Some("1-7".into());
        let zero = SignedDuration::ZERO;
        // 2026-12-06 is the first Sunday of December; 2026-12-20 is not in 1-7.
        assert!(blocked(&[w.clone()], &locks(), at("2026-12-06T12:30:00Z"), zero).is_some());
        assert!(blocked(&[w.clone()], &locks(), at("2026-12-20T12:30:00Z"), zero).is_none());
        let mut d = sunday_lunch();
        d.weekdays = Vec::new();
        d.days = Some("31-31".into());
        assert!(blocked(&[d], &locks(), at("2026-11-30T12:30:00Z"), zero).is_none());
    }

    #[test]
    fn broken_windows_are_load_errors_d49_d88() {
        let mut w = sunday_lunch();
        assert!(errors(0, &w).is_empty(), "{:?}", errors(0, &w));
        w.to = "13:00".into();
        w.days = Some("7-3".into());
        w.weekdays = vec!["Sunday".into()];
        w.tz = "Mars/Olympus".into();
        let e = errors(0, &w).join("; ");
        for part in ["from equals to", "days", "weekday", "tz"] {
            assert!(e.contains(part), "{part}: {e}");
        }
    }

    #[test]
    fn the_bundled_tz_database_states_its_version_and_cargo_lock_holds_one_jiff_tzdb_d94() {
        assert!(
            tzdb_version().is_some_and(|v| v.len() >= 5),
            "{:?}",
            tzdb_version()
        );
        let lock =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
                .unwrap_or_else(|e| panic!("{e}"));
        let versions: Vec<&str> = lock
            .split("[[package]]")
            .filter(|p| p.contains("name = \"jiff-tzdb\"\n"))
            .filter_map(|p| p.split("version = \"").nth(1)?.split('"').next())
            .collect();
        assert_eq!(versions, [TZDB_CRATE]);
    }
}
