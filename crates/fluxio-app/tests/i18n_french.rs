use std::sync::Mutex;

use fluxio_app::i18n::{apply_language, apply_saved_language, current_language};
use fluxio_app::settings::Language;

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
