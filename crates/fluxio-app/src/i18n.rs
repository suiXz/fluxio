//! Current interface language, shared with GPUI Kit's own texts.

use std::path::Path;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, Window};
use rust_i18n::t;

use crate::settings::{Language, Settings, SettingsDir, config_dir};
use crate::ui::actions::install_menus;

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

/// Saves `language` then shows it at once: menus and every open window.
pub fn change_language(language: Language, cx: &mut App) {
    let dir = cx
        .try_global::<SettingsDir>()
        .map_or_else(config_dir, |dir| dir.0.clone());
    let mut settings = Settings::load(&dir);
    settings.language = language;
    let _ = settings.save(&dir);
    apply_language(language);
    install_menus(cx);
    cx.refresh_windows();
}

/// Keeps an input's placeholder in the current language; touches it only when the text changes.
pub fn sync_placeholder(input: &Entity<InputState>, key: &str, window: &mut Window, cx: &mut App) {
    let text = t!(key);
    if input.read(cx).presentation().placeholder().as_ref() != text.as_ref() {
        input.update(cx, |input, cx| {
            input.set_placeholder(text.into_owned(), window, cx)
        });
    }
}
