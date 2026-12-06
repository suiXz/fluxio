use std::sync::Mutex;

use fluxio_app::i18n::{apply_language, apply_saved_language, current_language};
use fluxio_app::model::format::{full_date, relative_date};
use fluxio_app::settings::Language;
use fluxio_app::ui::detail_panel::changes_summary;
use fluxio_app::ui::search_bar::count_label;
use fluxio_core::{ChangeStatus, FileChange, Timestamp};

/// The current language is global: French tests run one at a time and give English back.
static LOCK: Mutex<()> = Mutex::new(());

#[test]
fn saved_language_is_applied() {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), r#"{"language": "fr"}"#).unwrap();
    assert_eq!(apply_saved_language(dir.path()), Language::Fr);
    assert_eq!(current_language(), Language::Fr);
    apply_language(Language::En);
    assert_eq!(current_language(), Language::En);
}

#[test]
fn french_texts_match_the_current_interface() {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    const T: i64 = 1_767_600_000; // 2026-01-05 08:00 UTC
    let at = |seconds| Timestamp {
        seconds,
        offset_minutes: 60,
    };
    let utc = |seconds| Timestamp {
        seconds,
        offset_minutes: 0,
    };
    let change = |status| FileChange {
        path: "a.txt".into(),
        old_path: None,
        status,
        additions: 1,
        deletions: 0,
        is_binary: false,
    };
    apply_language(Language::Fr);
    assert_eq!(relative_date(at(T), T + 30), "à l'instant");
    assert_eq!(relative_date(at(T), T + 5 * 60), "il y a 5 min");
    assert_eq!(relative_date(at(T), T + 2 * 3600), "il y a 2 h");
    assert_eq!(relative_date(at(T), T + 30 * 3600), "hier");
    assert_eq!(relative_date(at(T), T + 3 * 86_400), "il y a 3 j");
    assert_eq!(relative_date(at(T), T + 40 * 86_400), "05/01/2026");
    assert_eq!(full_date(at(T)), "05/01/2026 à 09:00");
    assert_eq!(full_date(utc(1_709_208_000)), "29/02/2024 à 12:00");
    assert_eq!(count_label(None, 0), "0 résultat");
    let changes = [
        change(ChangeStatus::Added),
        change(ChangeStatus::Modified),
        change(ChangeStatus::Modified),
    ];
    assert_eq!(changes_summary(&changes), "1 ajouté, 2 modifiés");
    apply_language(Language::En);
}
