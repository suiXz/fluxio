//! The icon of Fluxio, for its windows and for the screens that introduce it.

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    App, Image, ImageFormat, IntoElement, Length, OperatingSystem, TestSupportExt, div, img,
    prelude::*,
};
use image::RgbaImage;

/// Drawn from `packaging/icon.svg`, without its margins.
const PNG: &[u8] = include_bytes!("../../assets/icon.png");

static ICON: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, PNG.to_vec())));

/// What Linux shows for a window, before Fluxio is in its menu; the other systems find the icon in
/// the application.
pub fn window_icon(cx: &App) -> Option<Arc<RgbaImage>> {
    static PIXELS: LazyLock<Option<Arc<RgbaImage>>> = LazyLock::new(|| {
        let icon = image::load_from_memory_with_format(PNG, image::ImageFormat::Png).ok()?;
        Some(Arc::new(icon.into_rgba8()))
    });
    let is_linux = cx.platform_info().os == OperatingSystem::Linux;
    is_linux.then(|| PIXELS.clone()).flatten()
}

pub fn logo(size: impl Into<Length>) -> impl IntoElement {
    let size = size.into();
    div()
        .id("logo")
        .test_support()
        .flex_none()
        .size(size)
        .child(img(ICON.clone()).size_full())
}
