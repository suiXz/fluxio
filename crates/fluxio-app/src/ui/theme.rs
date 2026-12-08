use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, WindowAppearance};

use crate::settings::{Appearance, Settings, settings_dir};

/// The appearance chosen in Settings, kept so that windows know whether to follow macOS.
pub struct CurrentAppearance(pub Appearance);

impl Global for CurrentAppearance {}

pub fn current_appearance(cx: &App) -> Appearance {
    cx.try_global::<CurrentAppearance>()
        .map_or(Appearance::default(), |current| current.0)
}

/// Applies an appearance to every window; System reads the current macOS appearance.
pub fn apply_appearance(appearance: Appearance, cx: &mut App) {
    cx.set_global(CurrentAppearance(appearance));
    // The native title bar follows the chosen theme too, not only the window content.
    cx.set_window_appearance(match appearance {
        Appearance::System => None,
        Appearance::Light => Some(WindowAppearance::Light),
        Appearance::Dark => Some(WindowAppearance::Dark),
    });
    match appearance {
        Appearance::System => Theme::sync_system_appearance(None, cx),
        Appearance::Light => Theme::change(ThemeMode::Light, None, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, None, cx),
    }
}

/// Dark colors; used by tests that need a fixed look.
pub fn apply_dark(cx: &mut App) {
    apply_appearance(Appearance::Dark, cx);
}

/// Saves `appearance` then shows it at once in every window.
pub fn change_appearance(appearance: Appearance, cx: &mut App) {
    let dir = settings_dir(cx);
    let mut settings = Settings::load(&dir);
    settings.appearance = appearance;
    let _ = settings.save(&dir);
    apply_appearance(appearance, cx);
    cx.refresh_windows();
}

/// Follows a change of the macOS appearance, when the user chose System.
pub fn follow_system(cx: &mut App) {
    if cx
        .try_global::<CurrentAppearance>()
        .is_some_and(|current| current.0 == Appearance::System)
    {
        Theme::sync_system_appearance(None, cx);
    }
}

/// Converts a `0xRRGGBB` palette color.
pub fn rgb_hex(color: u32) -> Hsla {
    gpui_kit::rgb(color).into()
}
