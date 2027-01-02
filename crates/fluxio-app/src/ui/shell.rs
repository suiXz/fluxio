//! The frame of a window: what is behind its panels, and its top strip.

use std::rc::Rc;

use gpui_kit::base::{ResizeHandleRenderer, Root};
use gpui_kit::component::{ActiveTheme, TitleBar};
use gpui_kit::{
    AnyElement, App, Bounds, DEFAULT_WINDOW_SIZE, Decorations, Hsla, IntoElement, OperatingSystem,
    Pixels, SharedString, Size, Styled, TestSupportExt, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions, div, point,
    prelude::*, px, size, transparent_black,
};
use rust_i18n::t;

use super::actions::CloseWindow;
use super::logo::window_icon;
use super::theme::{frame_opacity, rgb_hex, skin};
use super::zoomed;
use crate::model::skin::quiet_text_boost;
use crate::settings::save_failure;

/// macOS blurs what is behind the window, draws its three buttons over our content and has a bar for
/// the menus. Elsewhere the strip of the window holds them all.
pub fn is_mac(cx: &App) -> bool {
    cx.platform_info().os == OperatingSystem::Mac
}

/// Whether the desktop can show through the frame, here and with this theme.
pub fn shows_desktop(cx: &App) -> bool {
    is_mac(cx) && skin(cx).is_translucent()
}

const WINDOW_BUTTONS_LEFT: f32 = 18.0;
const WINDOW_BUTTONS_HEIGHT: f32 = 14.0;
/// Room of the three buttons of macOS, which do not follow the zoom.
const WINDOW_BUTTONS_WIDTH: f32 = 84.0;
const GRIP: f32 = 4.0;
/// The most a first window takes of a screen: Linux does not tell what its bars leave free.
const SCREEN_SHARE: f32 = 0.9;

/// How the desktops of Linux know the windows of Fluxio, whose menu entry has this name.
pub const APP_ID: &str = "io.github.suixz.fluxio";

/// Room for the actions, both side panels and some commits, in half of a laptop screen.
pub const MIN_WINDOW: Size<Pixels> = size(px(860.), px(560.));

/// Options of a window that draws its own top strip.
pub fn window_options(title: impl Into<SharedString>, cx: &App) -> WindowOptions {
    let top = (skin(cx).tab_bar_height - WINDOW_BUTTONS_HEIGHT) / 2.0;
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(WINDOW_BUTTONS_LEFT), px(top))),
        }),
        window_background: match is_mac(cx) {
            true => WindowBackgroundAppearance::Blurred,
            false => WindowBackgroundAppearance::default(),
        },
        // Some Linux desktops give a window no title bar at all: the strip has its buttons then.
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.to_owned()),
        icon: window_icon(cx),
        ..TitleBar::window_options()
    }
}

/// Where a main window opens off macOS: at its usual size, or inside a smaller screen.
pub fn first_bounds(cx: &App) -> Option<WindowBounds> {
    let known = cx.active_display().or_else(|| cx.primary_display());
    // Wayland never tells which screen the window will be on.
    let screen = known.or_else(|| cx.displays().into_iter().next())?;
    let free = screen.visible_bounds();
    let size = DEFAULT_WINDOW_SIZE.min(&free.size.map(|side| side * SCREEN_SHARE));
    let bounds = Bounds::centered_at(free.center(), size);
    (!is_mac(cx)).then_some(WindowBounds::Windowed(bounds))
}

/// Lets what is behind a window being built show through: its root paints an opaque background otherwise.
pub fn clear_background(window: &mut Window, cx: &mut App) {
    // The root is there once the content is built.
    window.defer(cx, |window, cx| {
        Root::update(window, cx, |root, _, _| {
            root.style().background = Some(transparent_black().into());
        });
    });
}

/// Color of the frame, around the panels.
pub fn color(cx: &App) -> Hsla {
    let color = cx.theme().title_bar;
    match is_mac(cx) {
        true => color.opacity(frame_opacity(cx)),
        false => color,
    }
}

/// The less important text laid on the frame, readable whatever the desktop behind it.
pub fn quiet_text(cx: &App) -> Hsla {
    let theme = cx.theme();
    let boost = match is_mac(cx) {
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

/// The strip at the top of a window: it moves the window, and has its buttons, of the color `ink`,
/// where the system draws none. The content that takes clicks is an obstacle (`occlude`).
pub fn top_strip(content: impl IntoElement, ink: Hsla, window: &Window, cx: &App) -> AnyElement {
    let height = skin(cx).tab_bar_height;
    let left = match is_mac(cx) && !window.is_fullscreen() {
        true => WINDOW_BUTTONS_WIDTH,
        false => 0.0,
    };
    // As wide as what is left, whatever the width of its content.
    let content = div().flex_1().w_0().h_full().child(content);
    TitleBar::new()
        .h(zoomed(height))
        .min_h(px(height))
        .pl(px(left))
        .border_b_0()
        .bg(transparent_black())
        .text_color(ink)
        .on_close_window(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx))
        .child(content)
        .into_any_element()
}

/// On macOS, room for the buttons of a window that shows no tab.
pub fn bare_strip(window: &Window, cx: &App) -> Option<AnyElement> {
    let ink = cx.theme().foreground;
    is_mac(cx).then(|| top_strip(div(), ink, window, cx))
}

/// The title of a window that has no other one, over its content.
pub fn title_strip(title: SharedString, window: &Window, cx: &App) -> Option<AnyElement> {
    let is_drawn = match cx.platform_info().os {
        OperatingSystem::Mac => false,
        OperatingSystem::Linux => window.window_decorations() != Decorations::Server,
        _ => true,
    };
    let title = div()
        .id("window-title")
        .test_support()
        .aria_label(title.clone())
        .h_full()
        .flex()
        .items_center()
        .px_4()
        .text_size(zoomed(skin(cx).text))
        .child(title);
    let ink = cx.theme().foreground;
    is_drawn.then(|| top_strip(title, ink, window, cx))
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
