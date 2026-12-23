//! *About Fluxio*: the version in use, and where to find the others. It connects to nothing itself.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, ClipboardItem, Context, FocusHandle, Image, ImageFormat, TestSupportExt, Window, div, img,
    prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{CloseTab, CloseWindow};
use super::app_window;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Drawn by `scripts/make-icon.py`, then reduced.
static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../../assets/icon.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

pub fn open_about(cx: &mut App) {
    app_window::show(
        t!("about.title").into(),
        size(px(420.), px(340.)),
        AboutView::new,
        cx,
    );
}

/// The kind of processor this build is for, in the words of its users.
fn processor() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "Apple silicon",
        ("macos", "x86_64") => "Intel",
        (_, arch) => arch,
    }
}

/// The licenses put in the app by `make dmg`, from the path of the program.
pub fn bundled_licenses(program: &Path) -> Option<PathBuf> {
    let contents = program.parent()?.parent()?;
    let licenses = contents.join("Resources/licenses.txt");
    licenses.is_file().then_some(licenses)
}

fn open_licenses(cx: &mut App) {
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|program| bundled_licenses(&program));
    match bundled {
        Some(file) => cx.open_with_system(&file),
        None => cx.open_url(&format!("{REPOSITORY}#license")),
    }
}

pub struct AboutView {
    focus: FocusHandle,
}

impl AboutView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self { focus }
    }
}

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&t!("about.title"));
        let theme = cx.theme();
        let (muted, border, link) = (theme.muted_foreground, theme.border, theme.link);
        let version = t!("about.version", version = VERSION, processor = processor());
        let button = |id: &'static str, text: String| {
            div()
                .id(id)
                .test_support()
                .px_3()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .child(text)
        };
        let text_link = |id: &'static str, text: String| {
            div()
                .id(id)
                .test_support()
                .text_color(link)
                .cursor_pointer()
                .hover(|style| style.underline())
                .child(text)
        };
        div()
            .id("about-window")
            .size_full()
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &CloseTab, window, _| window.remove_window())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .text_sm()
            .child(img(ICON.clone()).size(px(80.)))
            .child(div().text_xl().child("Fluxio"))
            .child(
                div()
                    .id("about-version")
                    .test_support()
                    .aria_label(version.to_string())
                    .text_color(muted)
                    .child(version.to_string()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("about-copy", t!("about.copy").into()).on_click(|_, _, cx| {
                            let text = format!(
                                "Fluxio {VERSION} ({}, {})",
                                std::env::consts::OS,
                                std::env::consts::ARCH
                            );
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }),
                    )
                    .child(
                        button("about-versions", t!("about.versions").into())
                            .on_click(|_, _, cx| cx.open_url(&format!("{REPOSITORY}/releases"))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(
                        text_link("about-source", t!("about.source").into())
                            .on_click(|_, _, cx| cx.open_url(REPOSITORY)),
                    )
                    .child(
                        text_link("about-licenses", t!("about.licenses").into())
                            .on_click(|_, _, cx| open_licenses(cx)),
                    ),
            )
    }
}
