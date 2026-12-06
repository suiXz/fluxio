use fluxio_app::model::format::{display_summary, full_date, initials, relative_date};
use fluxio_core::Timestamp;

const T: i64 = 1_767_600_000; // 2026-01-05 08:00 UTC

fn at(seconds: i64) -> Timestamp {
    Timestamp {
        seconds,
        offset_minutes: 60,
    }
}

#[test]
fn initials_take_first_and_last_word() {
    assert_eq!(initials("Alice Martin"), "AM");
    assert_eq!(initials("Chloé Durand"), "CD");
    assert_eq!(initials("Jean-Paul de la Tour"), "JT");
    assert_eq!(initials("bruno"), "B");
    assert_eq!(initials("  "), "?");
}

#[test]
fn relative_dates_in_french() {
    assert_eq!(relative_date(at(T), T + 30), "à l'instant");
    assert_eq!(relative_date(at(T), T + 5 * 60), "il y a 5 min");
    assert_eq!(relative_date(at(T), T + 2 * 3600), "il y a 2 h");
    assert_eq!(relative_date(at(T), T + 30 * 3600), "hier");
    assert_eq!(relative_date(at(T), T + 3 * 86_400), "il y a 3 j");
    assert_eq!(relative_date(at(T), T + 40 * 86_400), "05/01/2026");
    assert_eq!(relative_date(at(T + 600), T), "à l'instant");
}

#[test]
fn full_date_uses_the_commit_offset() {
    assert_eq!(full_date(at(T)), "05/01/2026 à 09:00");
}

#[test]
fn stash_summaries_lose_their_prefix() {
    assert_eq!(display_summary("On main: WIP notes", true), "WIP notes");
    assert_eq!(
        display_summary("WIP on feat/x: 1234567 msg", true),
        "1234567 msg"
    );
    assert_eq!(
        display_summary("On main: not a stash", false),
        "On main: not a stash"
    );
}

#[test]
fn calendar_handles_leap_days_and_old_dates() {
    let utc = |seconds| Timestamp {
        seconds,
        offset_minutes: 0,
    };
    assert_eq!(full_date(utc(1_709_208_000)), "29/02/2024 à 12:00");
    assert_eq!(full_date(utc(-86_400)), "31/12/1969 à 00:00");
}
