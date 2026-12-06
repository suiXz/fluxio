use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla};

/// Fluxio always uses the dark theme in v1.
pub fn apply_dark(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
}

/// Converts a `0xRRGGBB` palette color.
pub fn rgb_hex(color: u32) -> Hsla {
    gpui_kit::rgb(color).into()
}
