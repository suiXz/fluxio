use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, WindowAppearance};

use crate::model::skin::{LAGON, Skin};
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

struct CurrentSkin(&'static Skin);

impl Global for CurrentSkin {}

/// Sizes and lane colors of the current theme.
pub fn skin(cx: &App) -> &'static Skin {
    cx.try_global::<CurrentSkin>()
        .map_or(&LAGON, |current| current.0)
}

/// Shows `skin` in every window.
pub fn apply_skin(skin: &'static Skin, cx: &mut App) {
    cx.set_global(CurrentSkin(skin));
    cx.refresh_windows();
}

/// Color of a lane of the graph, on the background in use.
pub fn lane_hsla(lane: usize, cx: &App) -> Hsla {
    rgb_hex(skin(cx).lanes.color(lane, cx.theme().is_dark()))
}

/// Converts a `0xRRGGBB` palette color.
pub fn rgb_hex(color: u32) -> Hsla {
    gpui_kit::rgb(color).into()
}
