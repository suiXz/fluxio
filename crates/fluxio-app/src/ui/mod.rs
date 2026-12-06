//! GPUI views; they only display the model and wire user input.

pub mod actions;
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
pub mod theme;
pub mod welcome;
pub mod workspace;

use gpui_kit::{Context, TestSupportExt, Window, div, prelude::*};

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
