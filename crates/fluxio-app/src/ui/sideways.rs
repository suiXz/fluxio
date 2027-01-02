//! Scrolls the columns of the commit list sideways when they do not fit: wheel, trackpad, keys or bar.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::ScrollbarHandle;
use gpui_kit::{
    Bounds, Context, DispatchPhase, HitboxBehavior, IntoElement, Pixels, Point, ScrollEvent, Size,
    Window, canvas, point, prelude::*, px, size,
};

use super::actions::{ScrollLeft, ScrollRight};
use super::repo_view::RepoView;

/// What a key scrolls, at 100 % zoom.
const STEP: f32 = 80.0;

#[derive(Default)]
struct Place {
    /// How far the columns went to the left.
    scrolled: Pixels,
    content: Pixels,
    viewport: Bounds<Pixels>,
}

/// Where the columns are. Its copies share the same place, as the scrollbar needs.
#[derive(Clone, Default)]
pub(super) struct Sideways(Rc<RefCell<Place>>);

impl Sideways {
    /// Takes the width of the columns, and gives how far they are scrolled.
    pub fn fit(&self, content: Pixels, room: Pixels) -> Pixels {
        let mut place = self.0.borrow_mut();
        place.content = content;
        place.scrolled = place.scrolled.min(content - room).max(px(0.));
        place.scrolled
    }

    pub fn see(&self, viewport: Bounds<Pixels>) {
        self.0.borrow_mut().viewport = viewport;
    }

    fn hidden(&self) -> Pixels {
        let place = self.0.borrow();
        (place.content - place.viewport.size.width).max(px(0.))
    }

    fn scroll_by(&self, distance: Pixels) {
        let most = self.hidden();
        let mut place = self.0.borrow_mut();
        place.scrolled = (place.scrolled + distance).min(most).max(px(0.));
    }
}

impl ScrollbarHandle for Sideways {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().viewport
    }

    fn offset(&self) -> Point<Pixels> {
        point(-self.0.borrow().scrolled, px(0.))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let distance = -offset.x - self.0.borrow().scrolled;
        self.scroll_by(distance);
    }

    fn content_size(&self) -> Size<Pixels> {
        let place = self.0.borrow();
        size(
            place.content.max(place.viewport.size.width),
            place.viewport.size.height,
        )
    }
}

/// Takes the sideways moves of the wheel before the list, which would scroll up or down.
pub(super) fn wheel(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement + use<> {
    let (place, entity) = (view.sideways.clone(), cx.entity().downgrade());
    let layer = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let line = window.line_height();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture
                    || !hitbox.should_handle_scroll(window)
                    // This one zooms.
                    || event.modifiers.secondary(cx)
                    || place.hidden() <= px(0.)
                {
                    return;
                }
                let delta = event.delta.pixel_delta(line);
                // Off macOS, the wheel still says "down" while Shift is held.
                let across = match event.modifiers.shift && delta.x == px(0.) {
                    true => delta.y,
                    false if delta.x.abs() > delta.y.abs() => delta.x,
                    false => return,
                };
                place.scroll_by(-across);
                cx.stop_propagation();
                let _ = entity.update(cx, |_, cx| cx.notify());
            });
        },
    );
    layer.absolute().top_0().left_0().size_full()
}

impl RepoView {
    pub(super) fn on_scroll_left(
        &mut self,
        _: &ScrollLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sideways.scroll_by(px(-STEP * self.zoom()));
        cx.notify();
    }

    pub(super) fn on_scroll_right(
        &mut self,
        _: &ScrollRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sideways.scroll_by(px(STEP * self.zoom()));
        cx.notify();
    }
}
