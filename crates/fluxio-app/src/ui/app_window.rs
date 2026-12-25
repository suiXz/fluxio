//! Windows of the application itself, one of each kind at a time: the settings, *About Fluxio*.

use std::any::TypeId;
use std::collections::HashMap;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Global, Pixels, Render,
    SharedString, Size, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*,
};

use super::shell;

/// The window opened last for each content.
#[derive(Default)]
struct Opened(HashMap<TypeId, AnyWindowHandle>);

impl Global for Opened {}

/// Who draws the top of a window on macOS; elsewhere it is the strip of `Framed`.
pub enum Frame {
    /// The title bar of the system.
    System,
    /// The content itself, with the frame of the main window.
    Own,
}

/// The content of a window, under its title where the system shows none.
struct Framed<V> {
    title: fn() -> SharedString,
    content: Entity<V>,
}

impl<V: Render> Render for Framed<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.content.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            // On a Mac the background is the system's, or the content's own.
            .when(!shell::is_mac(cx), |framed| framed.bg(shell::color(cx)))
            .children(shell::title_strip((self.title)(), window, cx))
            .child(content)
    }
}

/// Brings the window of this content forward on the screen in use, opening it first if needed.
pub fn show<V: Render>(
    title: fn() -> SharedString,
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
    let is_own = matches!(frame, Frame::Own) || !shell::is_mac(cx);
    let options = match is_own {
        true => shell::window_options(title(), cx),
        false => WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title()),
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
    let framed = |window: &mut Window, cx: &mut App| {
        let content = cx.new(|cx| build(window, cx));
        cx.new(|_| Framed { title, content })
    };
    if let Ok((handle, _)) = gpui_kit::open_window(options, cx, framed) {
        if is_own {
            let _ = handle.update(cx, |_, window, cx| shell::clear_background(window, cx));
        }
        cx.default_global::<Opened>()
            .0
            .insert(TypeId::of::<V>(), handle);
    }
}
