//! The frame of a window: what is behind its panels, and its top strip.

use std::rc::Rc;

use gpui_kit::base::{ResizeHandleRenderer, Root};
use gpui_kit::component::{ActiveTheme, TitleBar};
use gpui_kit::{
    AnyElement, App, Global, Hsla, IntoElement, SharedString, Styled, TestSupportExt,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowOptions, div, point, prelude::*, px,
    transparent_black,
};
use rust_i18n::t;

use super::theme::{frame_opacity, rgb_hex, skin};
use super::zoomed;
use crate::model::skin::quiet_text_boost;
use crate::settings::save_failure;

/// macOS blurs what is behind the window, and draws its three buttons over our content.
const NATIVE_FRAME: bool = cfg!(target_os = "macos");

/// Draws the windows as macOS does, or not; set in tests to see both.
pub struct NativeFrame(pub bool);

impl Global for NativeFrame {}

fn is_native(cx: &App) -> bool {
    cx.try_global::<NativeFrame>()
        .map_or(NATIVE_FRAME, |native| native.0)
}

/// Whether the desktop can show through the frame, here and with this theme.
pub fn shows_desktop(cx: &App) -> bool {
    is_native(cx) && skin(cx).is_translucent()
}

const WINDOW_BUTTONS_LEFT: f32 = 18.0;
const WINDOW_BUTTONS_HEIGHT: f32 = 14.0;
/// Room of the three buttons of macOS, which do not follow the zoom.
const WINDOW_BUTTONS_WIDTH: f32 = 84.0;
const GRIP: f32 = 4.0;

/// Options of a window that draws its own top strip.
pub fn window_options(title: impl Into<SharedString>, cx: &App) -> WindowOptions {
    if !is_native(cx) {
        return WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            ..Default::default()
        };
    }
    let top = (skin(cx).tab_bar_height - WINDOW_BUTTONS_HEIGHT) / 2.0;
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(WINDOW_BUTTONS_LEFT), px(top))),
        }),
        window_background: WindowBackgroundAppearance::Blurred,
        ..TitleBar::window_options()
    }
}

/// Lets what is behind the window show through: the root paints an opaque background otherwise.
pub fn clear_background(window: &mut Window, cx: &mut App) {
    Root::update(window, cx, |root, _, _| {
        root.style().background = Some(transparent_black().into());
    });
}

/// Color of the frame, around the panels.
pub fn color(cx: &App) -> Hsla {
    let color = cx.theme().title_bar;
    match is_native(cx) {
        true => color.opacity(frame_opacity(cx)),
        false => color,
    }
}

/// The less important text laid on the frame, readable whatever the desktop behind it.
pub fn quiet_text(cx: &App) -> Hsla {
    let theme = cx.theme();
    let boost = match is_native(cx) {
        true => quiet_text_boost(frame_opacity(cx)),
        false => 0.0,
    };
    theme
        .muted_foreground
        .blend(theme.foreground.opacity(boost))
}

/// Colors of what is laid on the top of the main window: the tabs and the actions.
pub struct Header {
    /// Behind it; without any, the frame shows.
    pub fill: Option<Hsla>,
    pub ink: Hsla,
    pub quiet: Hsla,
    pub hover: Hsla,
    /// Behind the current tab.
    pub active: Hsla,
}

pub fn header(cx: &App) -> Header {
    let theme = cx.theme();
    match skin(cx).vivid {
        Some(vivid) => {
            let ink = rgb_hex(vivid.ink);
            Header {
                fill: Some(rgb_hex(vivid.fill)),
                ink,
                quiet: ink.opacity(0.85),
                hover: ink.opacity(0.09),
                active: ink.opacity(0.13),
            }
        }
        None => Header {
            fill: None,
            ink: theme.foreground,
            quiet: quiet_text(cx),
            hover: theme.list_hover,
            active: theme.accent,
        },
    }
}

/// The strip at the top of a window, that moves it on macOS. The content that takes clicks calls
/// `prevent_default` when the mouse is pressed.
pub fn top_strip(content: impl IntoElement, window: &Window, cx: &App) -> AnyElement {
    let height = skin(cx).tab_bar_height;
    if !is_native(cx) {
        return div()
            .flex_none()
            .h(zoomed(height))
            .w_full()
            .child(content)
            .into_any_element();
    }
    let left = match window.is_fullscreen() {
        true => 0.0,
        false => WINDOW_BUTTONS_WIDTH,
    };
    TitleBar::new()
        .h(zoomed(height))
        .min_h(px(height))
        .pl(px(left))
        .border_b_0()
        .bg(transparent_black())
        .child(content)
        .into_any_element()
}

/// On macOS, room for the buttons of a window that shows no tab.
pub fn bare_strip(window: &Window, cx: &App) -> Option<AnyElement> {
    is_native(cx).then(|| top_strip(div(), window, cx))
}

/// A line across a window that tells what is wrong, for as long as it is.
pub fn failure_line(id: &'static str, text: String, cx: &App) -> AnyElement {
    let danger = cx.theme().danger;
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .px_2()
        .py_1()
        .text_xs()
        .bg(danger.opacity(0.15))
        .text_color(danger)
        .child(text)
        .into_any_element()
}

/// Tells why the settings are not saved, when they are not.
pub fn unsaved_settings(cx: &App) -> Option<AnyElement> {
    let error = save_failure(cx)?;
    let text = t!("settings.not_saved", error = error).into_owned();
    Some(failure_line("settings-not-saved", text, cx))
}

/// Between two panels: nothing, then a small grip under the pointer.
pub fn quiet_handle() -> ResizeHandleRenderer {
    Rc::new(|handle, _, cx| {
        use gpui_kit::base::ResizeHandleState::{Dragging, Hovered, Idle, Pressed};
        let (length, opacity) = match handle.state() {
            Idle => (0.0, 0.0),
            Hovered => (28.0, 0.4),
            Pressed | Dragging => (44.0, 0.8),
        };
        let grip = div()
            .flex_none()
            .w(px(GRIP))
            .h(px(length))
            .ml(px((1.0 - GRIP) / 2.0))
            .rounded_full()
            .bg(cx.theme().muted_foreground.opacity(opacity));
        let line = div().flex_none().w(px(1.)).h_full().flex().items_center();
        Some(line.child(grip).into_any_element())
    })
}
