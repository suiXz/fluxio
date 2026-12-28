//! A card over the window that its title moves, to see what it hides.

use gpui_kit::{
    App, Bounds, CursorStyle, Div, DragMoveEvent, Empty, Entity, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, Stateful, Window, div, point, prelude::*, px,
};

/// Close to the middle, the card goes back to it.
const PULL: Pixels = px(6.);

/// What the mouse carries while a card moves.
struct CarriedCard;

/// Where a card is. It lives as long as the card is shown: the next one opens in the middle.
struct Place<Q> {
    question: Option<Q>,
    from_middle: Point<Pixels>,
    /// How far the card can go on each side without leaving the window.
    room: Point<Pixels>,
    grip: Option<Grip>,
}

/// The press that may start a move.
#[derive(Clone, Copy)]
struct Grip {
    mouse: Point<Pixels>,
    from_middle: Point<Pixels>,
}

impl<Q: PartialEq> Place<Q> {
    /// Another question in the same place opens in the middle too.
    fn follow(&mut self, question: Q) {
        if self.question.as_ref() != Some(&question) {
            self.question = Some(question);
            self.from_middle = Point::default();
            self.grip = None;
        }
    }
}

impl<Q> Place<Q> {
    fn hold(&mut self, mouse: Point<Pixels>) {
        let from_middle = self.shown();
        self.grip = Some(Grip { mouse, from_middle });
    }

    /// Whether the card moved.
    fn carry(&mut self, mouse: Point<Pixels>) -> bool {
        let Some(grip) = self.grip else {
            return false;
        };
        let wanted = within(grip.from_middle + (mouse - grip.mouse), self.room);
        let is_close = wanted.x.abs() <= PULL && wanted.y.abs() <= PULL;
        let wanted = if is_close { Point::default() } else { wanted };
        std::mem::replace(&mut self.from_middle, wanted) != wanted
    }

    /// The window may have shrunk, or the card grown, since the move.
    fn shown(&self) -> Point<Pixels> {
        within(self.from_middle, self.room)
    }
}

fn within(place: Point<Pixels>, room: Point<Pixels>) -> Point<Pixels> {
    point(
        place.x.clamp(-room.x, room.x),
        place.y.clamp(-room.y, room.y),
    )
}

fn room(window: Bounds<Pixels>, card: Bounds<Pixels>) -> Point<Pixels> {
    let free = |all: Pixels, taken: Pixels| ((all - taken) / 2.).max(px(0.));
    point(
        free(window.size.width, card.size.width),
        free(window.size.height, card.size.height),
    )
}

/// Covers the window, with `card` in the middle until its title moves it. A new `question` puts it
/// back there. What is behind takes no click, and shows better once the card has moved.
pub(super) fn movable<Q: PartialEq + 'static>(
    id: &'static str,
    question: Q,
    card: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let place: Entity<Place<Q>> = window.use_keyed_state(id, cx, |_, _| Place {
        question: None,
        from_middle: Point::default(),
        room: Point::default(),
        grip: None,
    });
    let shown = place.update(cx, |place, _| {
        place.follow(question);
        place.shown()
    });
    let (released, held, carried, measured) = (place.clone(), place.clone(), place.clone(), place);
    let let_go = move |_: &MouseUpEvent, _: &mut Window, cx: &mut App| {
        released.update(cx, |place, _| place.grip = None);
    };
    // Moved as a whole, for the card to keep the sizes it takes from the window.
    let frame = div()
        .absolute()
        .size_full()
        .left(shown.x)
        .top(shown.y)
        .p_4()
        .flex()
        .items_center()
        .justify_center()
        .on_children_prepainted(move |bounds, _, cx| {
            let [whole, card] = bounds[..] else {
                return;
            };
            measured.update(cx, |place, cx| {
                place.room = room(whole, card);
                if place.shown() == shown {
                    return;
                }
                // A frame being drawn cannot ask for the next one.
                let place = cx.entity();
                cx.defer(move |cx| place.update(cx, |_, cx| cx.notify()));
            });
        })
        .child(div().absolute().top_0().left_0().size_full())
        .child(card);
    div()
        .id(id)
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .occlude()
        .bg(backdrop(shown != Point::default(), cx))
        // Wherever the mouse is let go: a later press on a card over this one must not move this one.
        .capture_any_mouse_up(let_go.clone())
        .on_mouse_up_out(MouseButton::Left, let_go)
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            held.update(cx, |place, _| place.hold(event.position));
        })
        .on_drag_move(
            move |event: &DragMoveEvent<CarriedCard>, window, cx: &mut App| {
                let has_moved = carried.update(cx, |place, cx| {
                    let has_moved = place.carry(event.event.position);
                    if has_moved {
                        cx.notify();
                    }
                    has_moved
                });
                if has_moved {
                    cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
                }
            },
        )
        .child(frame)
}

/// Color over what a card hides, lighter once the card is out of the way.
fn backdrop(is_moved: bool, cx: &App) -> gpui_kit::Hsla {
    let color = super::branch_actions::backdrop(cx);
    if is_moved { color.opacity(0.3) } else { color }
}

/// Makes `part` of a card what moves it.
pub(super) fn grip(part: Stateful<Div>) -> Stateful<Div> {
    part.cursor_grab()
        .on_drag(CarriedCard, |_, _, _, cx| cx.new(|_| Empty))
}

/// The top of a card that has a padding of 4, edges included: what moves it.
pub(super) fn handle(id: &'static str, content: impl IntoElement) -> impl IntoElement {
    grip(div().id(id))
        .flex_none()
        .mt_neg_4()
        .mx_neg_4()
        .pt_4()
        .px_4()
        .child(content)
}
