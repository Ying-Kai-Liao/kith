//! What a usage-limit message and the account files say about when an account can run again: the reset time a limit message
//! names (`limit_reset` in `kernel/lib/kith_accounts.py`), whether a usage reading overrides a guessed mark, and which ids
//! are signed in as one Anthropic login (they share one limit, so failing over between them is no use).

use super::state::Mark;
use super::{Ctx, Map, account_dir, mirror, parse, split};
use chrono::{Datelike as _, Days, NaiveDate, TimeZone};
use serde_json::Value;
use std::collections::HashMap;

/// A reset further off than this is not a usage window: the default hour applies instead.
const RESET_FAR: i64 = 8 * 86_400;

fn reset_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)resets?\s+(?:(?:on\s+)?(?P<mon>[A-Za-z]{3,9})\.?\s+(?P<day>\d{1,2})(?:st|nd|rd|th)?,?\s+(?:at\s+)?)?(?P<h>\d{1,2})(?::(?P<m>\d{2}))?\s*(?P<ap>[ap]m)\b(?:\s*\((?P<tz>[A-Za-z][A-Za-z0-9_+\-]*(?:/[A-Za-z0-9_+\-]+)*)\))?",
        )
        .expect("RESET_RE is a valid pattern")
    })
}

fn month_of(word: &str) -> Option<u32> {
    let m = word.get(..3)?.to_ascii_lowercase();
    [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|n| *n == m)
    .and_then(|n| u32::try_from(n + 1).ok())
}

/// The reset in `zone`: today's time of day (tomorrow's when it has passed), or the date named (next year's when it has).
fn reset_in<Z: TimeZone>(
    zone: &Z,
    now: i64,
    (hour, minute): (u32, u32),
    date: Option<(u32, u32)>,
) -> Option<i64> {
    let here = zone.timestamp_opt(now, 0).single()?.date_naive();
    let at = |day: NaiveDate| {
        let local = day.and_hms_opt(hour, minute, 0)?;
        Some(zone.from_local_datetime(&local).earliest()?.timestamp())
    };
    let when = if let Some((month, day)) = date {
        let this = at(NaiveDate::from_ymd_opt(here.year(), month, day)?)?;
        if this > now {
            this
        } else {
            at(NaiveDate::from_ymd_opt(here.year() + 1, month, day)?)?
        }
    } else {
        let today = at(here)?;
        if today > now {
            today
        } else {
            at(here.checked_add_days(Days::new(1))?)?
        }
    };
    (now < when && when <= now + RESET_FAR).then_some(when)
}

/// When a usage-limit message says the limit lifts, as epoch seconds: "resets 10:50am (Australia/Sydney)", "resets 10am",
/// "resets Dec 3, 5pm (Tz)", with or without the zone. The named IANA zone is used when it is known, else the local one. A
/// time of day that has passed today means tomorrow; a date that has passed this year means next year. `None` when the text
/// names no such time (the default hour applies) or the time is nonsense or more than eight days off.
pub fn limit_reset(text: &str, now: i64) -> Option<i64> {
    let m = reset_re().captures(text)?;
    let hour: u32 = m["h"].parse().ok()?;
    let minute: u32 = m.name("m").map_or(Some(0), |x| x.as_str().parse().ok())?;
    if !(1..=12).contains(&hour) || minute > 59 {
        return None;
    }
    let hour = hour % 12
        + if m["ap"].eq_ignore_ascii_case("pm") {
            12
        } else {
            0
        };
    let date = match m.name("mon") {
        Some(mon) => Some((month_of(mon.as_str())?, m["day"].parse().ok()?)),
        None => None,
    };
    let named = m
        .name("tz")
        .and_then(|z| z.as_str().parse::<chrono_tz::Tz>().ok());
    match named {
        Some(tz) => reset_in(&tz, now, (hour, minute), date),
        None => reset_in(&chrono::Local, now, (hour, minute), date),
    }
}

/// A `rate_limit` mark is a guess at when the limit lifts (often the default hour). A usage reading taken after the mark was
/// made, every window of it under 100%, says the account has room: the mark no longer counts. A computed view only, the
/// stored row stays. Other reasons (`usage_95` and the like) and marks with no `since` to compare to are never cleared here.
pub fn reading_clears(entry: Option<&Value>, mark: &Mark) -> bool {
    if mark.reason != "rate_limit" {
        return false;
    }
    let Some(e) = entry.and_then(Value::as_object) else {
        return false;
    };
    let num = |v: Option<&Value>| match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    let (Some(since), Some(u)) = (
        num(e.get("since")),
        e.get("usage").and_then(Value::as_object),
    ) else {
        return false;
    };
    let (Some(read_at), Some(wins)) = (
        num(u.get("read_at")),
        u.get("windows").and_then(Value::as_array),
    ) else {
        return false;
    };
    read_at > since
        && !wins.is_empty()
        && wins
            .iter()
            .all(|w| num(w.get("percent")).is_some_and(|p| p < 100.0))
}

/// The Anthropic login (`oauthAccount.accountUuid`, not a secret) a plain Claude account is signed in with, to compare and
/// never to show; `None` for other harnesses, an id with a model of its own, or a folder with no readable `.claude.json`.
pub fn login_uuid(ctx: &Ctx<'_>, entry: &str) -> Option<String> {
    let (harness, name) = parse(entry).ok()?;
    if harness != "claude" || split(entry).1.is_some() {
        return None;
    }
    let cfg = match name {
        Some(n) => account_dir(ctx, &harness, &n).join(".claude.json"),
        None => mirror::main_claude_paths(ctx).1,
    };
    let cfg: Map = mirror::read_json(&cfg)?;
    cfg.get("oauthAccount")?
        .get("accountUuid")?
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_owned)
}

/// The out mark of an id that is signed in as the same login as `entry`, if there is one (the first by id).
pub fn twin_mark<'a>(
    ctx: &Ctx<'_>,
    entry: &str,
    out: &'a HashMap<String, Mark>,
) -> Option<(&'a str, &'a Mark)> {
    if out.is_empty() {
        return None;
    }
    let mine = login_uuid(ctx, entry)?;
    let mut ids: Vec<&String> = out.keys().filter(|k| k.as_str() != entry).collect();
    ids.sort();
    ids.into_iter()
        .find(|k| login_uuid(ctx, k).as_deref() == Some(mine.as_str()))
        .map(|k| (k.as_str(), &out[k]))
}

/// Whether two different ids are signed in as one login.
pub fn same_login(ctx: &Ctx<'_>, a: &str, b: &str) -> bool {
    a != b && login_uuid(ctx, a).is_some_and(|u| Some(u) == login_uuid(ctx, b))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use chrono_tz::Australia::Sydney;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Sydney
            .with_ymd_and_hms(y, mo, d, h, mi, 0)
            .earliest()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn a_stated_reset_is_read_in_the_named_zone() {
        let now = at(2026, 12, 1, 10, 46);
        let r = |t: &str| limit_reset(t, now);
        assert_eq!(
            r("You've hit your 5-hour limit · resets 10:50am (Australia/Sydney)"),
            Some(at(2026, 12, 1, 10, 50))
        );
        // 10am has passed today: tomorrow
        assert_eq!(
            r("resets 10am (Australia/Sydney)"),
            Some(at(2026, 12, 2, 10, 0))
        );
        assert_eq!(
            r("resets 5pm (Australia/Sydney)"),
            Some(at(2026, 12, 1, 17, 0))
        );
        assert_eq!(
            r("resets Dec 3, 5pm (Australia/Sydney)"),
            Some(at(2026, 12, 3, 17, 0))
        );
        assert_eq!(
            r("resets 12am (Australia/Sydney)"),
            Some(at(2026, 12, 2, 0, 0))
        );
        assert_eq!(r("resets 9:00 am (UTC)"), Some(at(2026, 12, 1, 20, 0)));
    }

    #[test]
    fn a_reset_that_cannot_be_read_keeps_the_default() {
        let now = at(2026, 12, 1, 10, 46);
        for t in [
            "usage limit reached",
            "resets soon",
            "resets 13pm",
            "resets 5:75pm",
            "resets Nov 3, 5pm (Australia/Sydney)", // next year: far off
            "resets Foo 3, 5pm",
            "resets Feb 30, 5pm",
        ] {
            assert_eq!(limit_reset(t, now), None, "{t}");
        }
    }

    #[test]
    fn a_newer_reading_under_the_limit_clears_a_rate_limit_mark_only() {
        let m = |reason: &str| Mark {
            until: 2_000_000_000,
            reason: reason.to_owned(),
        };
        let with = |read_at: i64, pct: &str| -> Value {
            serde_json::from_str(&format!(
                r#"{{"since": 100, "usage": {{"read_at": {read_at}, "windows": [{{"name": "a", "percent": 64}}, {{"name": "b", "percent": {pct}}}]}}}}"#
            ))
            .unwrap()
        };
        assert!(reading_clears(Some(&with(101, "32")), &m("rate_limit")));
        // older than the mark, or a window full, or another reason: stays out
        assert!(!reading_clears(Some(&with(100, "32")), &m("rate_limit")));
        assert!(!reading_clears(Some(&with(101, "100")), &m("rate_limit")));
        assert!(!reading_clears(Some(&with(101, "32")), &m("usage_95")));
        // no windows, no reading, no since: no evidence
        let none: Value =
            serde_json::from_str(r#"{"since": 100, "usage": {"read_at": 200, "windows": []}}"#)
                .unwrap();
        assert!(!reading_clears(Some(&none), &m("rate_limit")));
        assert!(!reading_clears(None, &m("rate_limit")));
        let nosince: Value = serde_json::from_str(
            r#"{"usage": {"read_at": 200, "windows": [{"name": "a", "percent": 1}]}}"#,
        )
        .unwrap();
        assert!(!reading_clears(Some(&nosince), &m("rate_limit")));
    }
}
