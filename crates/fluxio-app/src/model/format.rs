use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fluxio_core::{Remote, Signature, TagInfo, Timestamp, without_secrets};
use rust_i18n::t;

use super::snapshot::{LabelKind, RefLabel};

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

/// Month and year in the commit's own time zone, e.g. "Mar 2019".
pub fn month_of(time: Timestamp) -> String {
    calendar_text("date.month_year", time)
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

/// Calendar day in the time's own offset, as (year, month, day).
pub fn day_of(time: Timestamp) -> (i64, i64, i64) {
    let (year, month, day, _, _) = civil(time);
    (year, month, day)
}

/// Hour and minute in the time's own offset, e.g. "14:32".
pub fn clock(time: Timestamp) -> String {
    let (_, _, _, hour, minute) = civil(time);
    format!("{hour:02}:{minute:02}")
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

/// Lines of an annotated tag's message shown before it is cut.
pub const TAG_MESSAGE_LINES: usize = 3;

/// What a tag is, on which commit, and for an annotated one who made it and its first line.
pub fn tag_summary(tag: &TagInfo) -> String {
    let sha = tag
        .commit
        .as_ref()
        .unwrap_or(&tag.object)
        .short()
        .to_owned();
    let Some(annotation) = &tag.annotation else {
        return t!("tag.kind.lightweight", sha = sha).into_owned();
    };
    let mut lines = vec![t!("tag.kind.annotated", sha = sha).into_owned()];
    lines.extend(annotation.tagger.as_ref().map(tagged_by));
    lines.extend(annotation.message.lines().next().map(str::to_owned));
    lines.join("\n")
}

/// What a label of the graph names, and where that is, on one line.
pub fn label_line(label: &RefLabel) -> String {
    let said = match &label.kind {
        LabelKind::Head => t!("commit.checkout.none").into_owned(),
        LabelKind::Tag => t!("label.tag").into_owned(),
        LabelKind::Branch {
            local,
            remote,
            head,
        } => {
            let kind = match head {
                true => t!("label.current"),
                false => t!("label.branch"),
            };
            let here = local.then(|| t!("label.local"));
            let there = remote
                .as_ref()
                .map(|remote| t!("label.remote", remote = remote));
            let said = [Some(kind), here, there].into_iter().flatten();
            said.collect::<Vec<_>>().join(", ")
        }
    };
    format!("{} · {said}", label.text)
}

/// Where a remote is, and where pushes go when it is elsewhere; passwords are hidden.
pub fn remote_summary(remote: &Remote) -> String {
    let address = remote.address().map(without_secrets);
    let push = remote.push_address();
    let push = push.map(|to| t!("remote.push_to", address = without_secrets(to)));
    address
        .into_iter()
        .chain(push)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Who made an annotated tag, and when.
pub fn tagged_by(tagger: &Signature) -> String {
    t!("tag.by", name = tagger.name, date = full_date(tagger.time)).into_owned()
}

/// The start of an annotated tag's message, cut with "…" past a few lines.
pub fn short_tag_message(message: &str) -> String {
    let lines: Vec<&str> = message.lines().collect();
    match lines.len() > TAG_MESSAGE_LINES {
        true => lines[..TAG_MESSAGE_LINES].join("\n") + "…",
        false => message.to_owned(),
    }
}

/// How long something took, such as "40 ms", "2.4 s" or "3 min 5 s".
pub fn lasted(time: Duration) -> String {
    if time < Duration::from_millis(100) {
        return t!("time.milliseconds", count = time.as_millis()).into_owned();
    }
    let seconds = time.as_secs();
    match seconds {
        0..10 => {
            let value = format!("{:.1}", time.as_secs_f64());
            let value = value.replace('.', &t!("size.decimal_mark"));
            t!("time.seconds", count = value)
        }
        10..60 => t!("time.seconds", count = seconds),
        _ => t!("time.minutes", count = seconds / 60, seconds = seconds % 60),
    }
    .into_owned()
}

/// A number for people, such as "353,212".
pub fn count_text(count: usize) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push_str(&t!("size.thousands_mark"));
        }
        text.push(digit);
    }
    text
}

/// A size for people, such as "18.4 MiB".
pub fn size_text(bytes: u64) -> String {
    let value = |unit: u64| {
        let value = format!("{:.1}", bytes as f64 / unit as f64);
        value.replace('.', &t!("size.decimal_mark"))
    };
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    match bytes {
        0..MIB => t!("size.kib", value = value(1 << 10)),
        MIB..GIB => t!("size.mib", value = value(MIB)),
        _ => t!("size.gib", value = value(GIB)),
    }
    .into_owned()
}
