//! Windows of the application itself, one of each kind at a time: the settings, *About Fluxio*.

use std::any::TypeId;
use std::collections::HashMap;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, DisplayId, Entity, Global, Pixels, Render,
    SharedString, Size, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*,
};

use super::shell;

/// The window opened last for each content, none while it is on its way.
#[derive(Default)]
struct Opened(HashMap<TypeId, Option<AnyWindowHandle>>);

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
    let content = TypeId::of::<V>();
    match cx.default_global::<Opened>().0.get(&content).copied() {
        Some(None) => return,
        Some(Some(handle)) if bring_forward(handle, screen, cx) => return,
        _ => {}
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
    let framed = move |window: &mut Window, cx: &mut App| {
        if is_own {
            shell::clear_background(window, cx);
        }
        let content = cx.new(|cx| build(window, cx));
        cx.new(|_| Framed { title, content })
    };
    cx.default_global::<Opened>().0.insert(content, None);
    let opening = gpui_kit::open_window(options, cx, framed);
    cx.spawn(async move |cx| {
        let handle = opening.await.ok().map(|(handle, _)| handle);
        cx.update(|cx| {
            let opened = &mut cx.default_global::<Opened>().0;
            match handle {
                Some(_) => opened.insert(content, handle),
                None => opened.remove(&content),
            };
        });
    })
    .detach();
}

/// Whether the window is still there, and stays: on another screen it is closed, to open again on this one.
fn bring_forward(handle: AnyWindowHandle, screen: Option<DisplayId>, cx: &mut App) -> bool {
    if !cx.windows().contains(&handle) {
        return false;
    }
    let stays = handle.update(cx, |_, window, cx| {
        let shown_on = window.display(cx).map(|display| display.id());
        if screen.is_some() && shown_on != screen {
            window.remove_window();
            return false;
        }
        window.activate_window();
        true
    });
    // The handle is busy when the command came from that window.
    stays.unwrap_or(true)
}
