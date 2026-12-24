use std::rc::Rc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, ThemeSet};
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
    load_palette(skin(cx), cx);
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

struct CurrentTransparency(Option<u8>);

impl Global for CurrentTransparency {}

/// How opaque the frame of the windows is, where the system blurs what is behind them.
pub fn frame_opacity(cx: &App) -> f32 {
    let chosen = cx.try_global::<CurrentTransparency>();
    skin(cx).opacity_at(chosen.and_then(|current| current.0))
}

/// The same as a percentage of transparency.
pub fn transparency(cx: &App) -> u8 {
    ((1.0 - frame_opacity(cx)) * 100.0).round() as u8
}

/// Shows this transparency in every window; `None` is the one of the theme.
pub fn apply_transparency(percent: Option<u8>, cx: &mut App) {
    cx.set_global(CurrentTransparency(percent));
    cx.refresh_windows();
}

/// Saves `percent` then shows it at once.
pub fn change_transparency(percent: u8, cx: &mut App) {
    let dir = settings_dir(cx);
    let mut settings = Settings::load(&dir);
    settings.transparency = Some(percent);
    let _ = settings.save(&dir);
    apply_transparency(Some(percent), cx);
}

/// Shows `skin` in every window.
pub fn apply_skin(skin: &'static Skin, cx: &mut App) {
    cx.set_global(CurrentSkin(skin));
    load_palette(skin, cx);
    let mode = cx.theme().mode;
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

/// Hands both color sets of `skin` to GPUI Kit, which shows one at the next change of mode.
fn load_palette(skin: &Skin, cx: &mut App) {
    let set: ThemeSet = match serde_json::from_str(skin.palette) {
        Ok(set) => set,
        Err(err) => {
            // Shipped with the app and read by a test: only the look would be lost.
            eprintln!("unreadable theme: {err}");
            return;
        }
    };
    let theme = Theme::global_mut(cx);
    for mut config in set.themes {
        // The theme decides the frame of an editor; the colors of the code stay those of the kit.
        let code = match config.mode {
            ThemeMode::Light => HighlightTheme::default_light(),
            ThemeMode::Dark => HighlightTheme::default_dark(),
        };
        let style = config.highlight.get_or_insert_with(|| code.style.clone());
        style.syntax = code.style.syntax.clone();
        style.status = code.style.status.clone();
        match config.mode {
            ThemeMode::Light => theme.light_theme = Rc::new(config),
            ThemeMode::Dark => theme.dark_theme = Rc::new(config),
        }
    }
}

/// Background of a selected row. GPUI Kit has a token for it, but keeps it almost transparent.
pub fn selection(cx: &App) -> Hsla {
    let shades = &skin(cx).selection;
    rgb_hex(match cx.theme().is_dark() {
        true => shades.on_dark,
        false => shades.on_light,
    })
}

/// Color of the less important text of a row: darker or lighter on a selected one.
pub fn muted_on(selected: bool, cx: &App) -> Hsla {
    match selected {
        true => cx.theme().foreground.opacity(0.8),
        false => cx.theme().muted_foreground,
    }
}

/// Color of a lane of the graph, on the background in use.
pub fn lane_hsla(lane: usize, cx: &App) -> Hsla {
    rgb_hex(skin(cx).lanes.color(lane, cx.theme().is_dark()))
}

/// Converts a `0xRRGGBB` palette color.
pub fn rgb_hex(color: u32) -> Hsla {
    gpui_kit::rgb(color).into()
}
