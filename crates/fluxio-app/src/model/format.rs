use fluxio_core::Timestamp;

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

/// Short French age of a date, falling back to the day for dates older than 30 days.
pub fn relative_date(time: Timestamp, now_seconds: i64) -> String {
    let age = now_seconds - time.seconds;
    if age < MINUTE {
        "à l'instant".to_owned()
    } else if age < HOUR {
        format!("il y a {} min", age / MINUTE)
    } else if age < DAY {
        format!("il y a {} h", age / HOUR)
    } else if age < TWO_DAYS {
        "hier".to_owned()
    } else if age < MONTH {
        format!("il y a {} j", age / DAY)
    } else {
        let (year, month, day, _, _) = civil(time);
        format!("{day:02}/{month:02}/{year}")
    }
}

/// Day and time in the commit's own time zone, e.g. "05/01/2026 à 09:00".
pub fn full_date(time: Timestamp) -> String {
    let (year, month, day, hour, minute) = civil(time);
    format!("{day:02}/{month:02}/{year} à {hour:02}:{minute:02}")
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
