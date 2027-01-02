//! Drags the edge of a column of the commit list to change its width.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, CursorStyle, DispatchPhase, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, SharedString, TestSupportExt, canvas, div, prelude::*, px,
};

use super::commit_list::{column_width, width_range};
use super::repo_view::RepoView;
use super::zoomed;
use crate::model::column_widths::SizedColumn;

/// Width that takes the mouse, around the edge.
pub(super) const HANDLE: f32 = 8.0;
const LINE: f32 = 2.0;

/// The edge being dragged.
#[derive(Clone, Copy, Debug)]
pub(super) struct Resizing {
    column: SizedColumn,
    from_x: Pixels,
    from_width: f32,
    moved: bool,
}

/// The branches and the graph are before the message, the other columns after it: their left edge moves.
fn grows_rightward(column: SizedColumn) -> bool {
    matches!(column, SizedColumn::Refs | SizedColumn::Graph)
}

fn handle_id(column: SizedColumn) -> &'static str {
    match column {
        SizedColumn::Refs => "resize-refs",
        SizedColumn::Graph => "resize-graph",
        SizedColumn::Author => "resize-author",
        SizedColumn::Date => "resize-date",
        SizedColumn::Sha => "resize-sha",
    }
}

/// The edge of a column, centered on `x`: a drag moves it, a double click gives the first width back.
/// The rows under it still take the clicks that move nothing.
pub(super) fn handle(
    column: SizedColumn,
    x: f32,
    view: &RepoView,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let id = handle_id(column);
    let group = SharedString::from(id);
    let color = cx.theme().primary;
    let dragged = view.resizing.is_some_and(|r| r.column == column);
    div()
        .id(id)
        .test_support()
        .group(group.clone())
        .absolute()
        .top_0()
        .left(zoomed(x - HANDLE / 2.0))
        .w(zoomed(HANDLE))
        .h_full()
        .flex()
        .justify_center()
        .cursor_col_resize()
        .child(
            div()
                .w(zoomed(LINE))
                .h_full()
                .when(dragged, |line| line.bg(color))
                .group_hover(group, move |line| line.bg(color)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                if event.click_count == 2 {
                    view.resizing = None;
                    view.set_column_width(column, None, cx);
                    view.save_column_widths(cx);
                    return;
                }
                view.resizing = Some(Resizing {
                    column,
                    from_x: event.position.x,
                    from_width: column_width(view, column, cx),
                    moved: false,
                });
                cx.notify();
            }),
        )
}

/// Notes the width of the list, for the columns to fit in it from the next frame.
pub(super) fn measure(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement + use<> {
    let (known, zoom) = (view.list_width, view.zoom());
    let (entity, sideways) = (cx.entity().downgrade(), view.sideways.clone());
    let layer = canvas(
        move |bounds, _, cx| {
            sideways.see(bounds);
            let width = Some(bounds.size.width / px(zoom));
            if width == known {
                return;
            }
            // A frame being drawn cannot ask for the next one.
            cx.defer(move |cx| {
                let _ = entity.update(cx, |view, cx| {
                    view.list_width = width;
                    cx.notify();
                });
            });
        },
        |_, _, _, _| {},
    );
    layer.absolute().top_0().left_0().size_full()
}

/// Follows the mouse everywhere in the window while an edge is dragged.
pub(super) fn tracker(
    view: &RepoView,
    cx: &mut Context<RepoView>,
) -> Option<impl IntoElement + use<>> {
    let resizing = view.resizing?;
    let entity = cx.entity().downgrade();
    let layer = canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.set_window_cursor_style(CursorStyle::ResizeColumn);
            let moved = entity.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = moved.update(cx, |view, cx| match event.pressed_button {
                    Some(MouseButton::Left) => drag_to(view, resizing, event.position.x, cx),
                    // The button was released out of the window.
                    _ => stop(view, cx),
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                let _ = entity.update(cx, |view, cx| {
                    // The end of a drag is not a click on the row under it.
                    if view.resizing.is_some_and(|resizing| resizing.moved) {
                        cx.stop_propagation();
                    }
                    stop(view, cx);
                });
            });
        },
    );
    Some(layer.absolute().top_0().left_0().size_full())
}

fn drag_to(view: &mut RepoView, resizing: Resizing, x: Pixels, cx: &mut Context<RepoView>) {
    // Several moves may come before the next frame, even after the end of the drag.
    let Some(current) = &mut view.resizing else {
        return;
    };
    if !current.moved && x == resizing.from_x {
        return;
    }
    current.moved = true;
    let moved = (x - resizing.from_x) / px(view.zoom());
    let moved = match grows_rightward(resizing.column) {
        true => moved,
        false => -moved,
    };
    let list_width = view.list_width.unwrap_or(f32::INFINITY);
    let (min, max) = width_range(view, resizing.column, list_width, cx);
    // In a list too narrow for its columns, a drag never shrinks the one it widens.
    let max = max.max(resizing.from_width);
    let width = (resizing.from_width + moved).min(max).max(min).round();
    view.set_column_width(resizing.column, Some(width), cx);
}

fn stop(view: &mut RepoView, cx: &mut Context<RepoView>) {
    if view.resizing.take().is_some() {
        view.save_column_widths(cx);
        cx.notify();
    }
}
