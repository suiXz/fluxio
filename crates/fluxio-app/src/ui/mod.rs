//! GPUI views; they only display the model and wire user input.

pub mod actions;
pub mod blame_view;
pub mod commit_list;
pub mod detail_panel;
pub mod diff_view;
pub mod file_history;
pub mod graph_cell;
pub mod highlight;
pub mod icons;
pub mod refs_panel;
pub mod repo_view;
pub mod search_bar;
pub mod settings_window;
pub mod tab_bar;
pub mod theme;
pub mod welcome;
pub mod workspace;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{VirtualList, VirtualListScrollHandle};
use gpui_kit::{Context, Pixels, TestSupportExt, Window, div, prelude::*};

/// Padding of the right panel; the scrollbar of its lists goes over it, not over their text.
const PANEL_PADDING: f32 = 12.0;

/// A list that fills the remaining height, with a scrollbar in the `gutter` at its right.
fn scrolling(
    id: &'static str,
    list: VirtualList,
    handle: &VirtualListScrollHandle,
    gutter: Pixels,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .relative()
        .flex_1()
        .min_h_0()
        .mr(-gutter)
        .pr(gutter)
        .child(list.track_scroll(handle).size_full())
        .vertical_scrollbar(handle)
}

/// Temporary content until the repository view exists.
pub struct Placeholder;

impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("placeholder")
            .test_support()
            .aria_label("Fluxio")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child("Fluxio")
    }
}
