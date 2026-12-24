//! Windows of the application itself, one of each kind at a time: the settings, *About Fluxio*.

use std::any::TypeId;
use std::collections::HashMap;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Global, Pixels, Render, SharedString, Size,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use super::shell;

/// The window opened last for each content.
#[derive(Default)]
struct Opened(HashMap<TypeId, AnyWindowHandle>);

impl Global for Opened {}

/// Who draws the top of a window.
pub enum Frame {
    /// The title bar of the system.
    System,
    /// The content itself, with the frame of the main window.
    Own,
}

/// Brings the window of this content forward on the screen in use, opening it first if needed.
pub fn show<V: Render>(
    title: SharedString,
    size: Size<Pixels>,
    frame: Frame,
    build: fn(&mut Window, &mut Context<V>) -> V,
    cx: &mut App,
) {
    let screen = cx.active_display().map(|display| display.id());
    let opened = cx.default_global::<Opened>().0.get(&TypeId::of::<V>());
    // The handle may be busy (the command came from that window): only its existence counts.
    if let Some(handle) = opened.copied()
        && cx.windows().contains(&handle)
    {
        let stays = handle.update(cx, |_, window, cx| {
            let shown_on = window.display(cx).map(|display| display.id());
            if screen.is_some() && shown_on != screen {
                window.remove_window();
                return false;
            }
            window.activate_window();
            true
        });
        if stays.unwrap_or(true) {
            return;
        }
    }
    let options = match frame {
        Frame::Own => shell::window_options(title, cx),
        Frame::System => WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title),
                ..Default::default()
            }),
            ..Default::default()
        },
    };
    let options = WindowOptions {
        display_id: screen,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(screen, size, cx))),
        ..options
    };
    if let Ok((handle, _)) =
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| build(window, cx)))
    {
        if matches!(frame, Frame::Own) {
            let _ = handle.update(cx, |_, window, cx| shell::clear_background(window, cx));
        }
        cx.default_global::<Opened>()
            .0
            .insert(TypeId::of::<V>(), handle);
    }
}
