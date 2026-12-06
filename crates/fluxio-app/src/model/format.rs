use std::time::{SystemTime, UNIX_EPOCH};

use fluxio_core::Timestamp;
use rust_i18n::t;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const TWO_DAYS: i64 = 2 * DAY;
const MONTH: i64 = 30 * DAY;

/// First letter of the first and last words, upper-cased; "?" when the name is blank.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first_letter = |word: &str| word.chars().next().into_iter().flat_map(char::to_uppercase);
    match words.as_slice() {
        [] => "?".to_owned(),
        [only] => first_letter(only).collect(),
        [first, .., last] => first_letter(first).chain(first_letter(last)).collect(),
    }
}

/// Current time, for `relative_date`.
pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// Short age of a date in the current language, falling back to the day after 30 days.
pub fn relative_date(time: Timestamp, now_seconds: i64) -> String {
    let age = now_seconds - time.seconds;
    let text = if age < MINUTE {
        t!("date.just_now")
    } else if age < HOUR {
        t!("date.minutes_ago", count = age / MINUTE)
    } else if age < DAY {
        t!("date.hours_ago", count = age / HOUR)
    } else if age < TWO_DAYS {
        t!("date.yesterday")
    } else if age < MONTH {
        t!("date.days_ago", count = age / DAY)
    } else {
        return calendar_text("date.day", time);
    };
    text.into_owned()
}

/// Day and time in the commit's own time zone, e.g. "Jan 5, 2026 at 09:00".
pub fn full_date(time: Timestamp) -> String {
    calendar_text("date.full", time)
}

/// Fills `key` with every calendar variable; each language picks the ones it needs.
fn calendar_text(key: &str, time: Timestamp) -> String {
    let (year, month, day, hour, minute) = civil(time);
    let month_name = t!(format!("date.month.{month}"));
    t!(
        key,
        month_name = month_name,
        day = day,
        dd = format!("{day:02}"),
        mm = format!("{month:02}"),
        year = year,
        hh = format!("{hour:02}"),
        min = format!("{minute:02}")
    )
    .into_owned()
}

/// Stash messages lose git's "On <branch>: " or "WIP on <branch>: " prefix.
pub fn display_summary(summary: &str, is_stash: bool) -> &str {
    if !is_stash {
        return summary;
    }
    ["On ", "WIP on "]
        .iter()
        .find_map(|prefix| summary.strip_prefix(prefix))
        .and_then(|rest| rest.split_once(": ").map(|(_, message)| message))
        .unwrap_or(summary)
}

/// Calendar date and time in the commit's own offset (Howard Hinnant's days-to-civil algorithm).
fn civil(time: Timestamp) -> (i64, i64, i64, i64, i64) {
    let local = time.seconds + i64::from(time.offset_minutes) * MINUTE;
    let (days, seconds) = (local.div_euclid(DAY), local.rem_euclid(DAY));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, seconds / HOUR, seconds % HOUR / MINUTE)
}
