//! The icon of Fluxio, for the screens that introduce it.

use std::sync::{Arc, LazyLock};

use gpui_kit::{Image, ImageFormat, IntoElement, Length, TestSupportExt, div, img, prelude::*};

/// Drawn from `packaging/icon.svg`, without its margins.
static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../../assets/icon.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

pub fn logo(size: impl Into<Length>) -> impl IntoElement {
    let size = size.into();
    div()
        .id("logo")
        .test_support()
        .flex_none()
        .size(size)
        .child(img(ICON.clone()).size_full())
}
