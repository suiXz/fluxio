//! Current interface language, shared with GPUI Kit's own texts.

use std::path::Path;

use crate::settings::{Language, Settings};

pub fn apply_language(language: Language) {
    rust_i18n::set_locale(language.code());
}

pub fn current_language() -> Language {
    Language::from_code(&rust_i18n::locale()).unwrap_or_default()
}

/// Applies the language saved in `settings_dir`, English when there is none.
pub fn apply_saved_language(settings_dir: &Path) -> Language {
    let language = Settings::load(settings_dir).language;
    apply_language(language);
    language
}
