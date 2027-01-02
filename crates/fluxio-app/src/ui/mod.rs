//! GPUI views; they only display the model and wire user input.

pub mod about_window;
mod action_names;
pub mod actions;
mod after_checkout;
pub mod app_menu;
pub mod app_window;
pub mod ask_card;
mod auto_fetch;
mod before_rebase;
pub mod blame_view;
pub mod branch_actions;
mod branch_drop;
pub mod branch_hover;
mod branch_picks;
mod center;
pub mod clone_form;
mod clone_scope;
pub mod clone_view;
pub mod cloning;
pub mod code_selection;
mod column_resize;
pub mod command_palette;
pub mod command_window;
pub mod commands;
pub mod commit_files;
mod commit_form;
pub mod commit_graph;
pub mod commit_list;
mod computer_step;
pub mod conflict_editor;
mod conflict_list;
pub mod conflict_margins;
mod conflict_sides;
pub mod connections;
mod delete_branch;
pub mod detail_panel;
mod diff_display;
pub mod diff_view;
mod diff_wrap;
mod discarding;
pub mod favorites;
pub mod file_commands;
mod file_editor;
pub mod file_history;
mod file_picks;
mod file_search;
mod file_tree;
mod file_versions;
pub mod finish_prompt;
pub mod folders_prompt;
mod form;
pub mod gitflow;
mod gitflow_rows;
pub mod graph_cell;
pub mod highlight;
pub mod history_search;
pub mod hook_cards;
mod hooks_drawing;
mod hooks_window;
pub mod icons;
pub mod identity_form;
mod ignoring;
pub mod image_diff;
mod incomplete;
pub mod init_form;
pub mod journal_panel;
mod lfs_prompts;
mod line_reverting;
pub mod line_staging;
pub mod logo;
mod marks;
mod merges_prompt;
mod movable;
mod move_commit;
pub mod notifications;
mod on_demand;
mod open_branch;
mod open_commit;
pub mod operation_banner;
mod outside;
mod past_rebases;
mod patch_apply;
mod patch_export;
pub mod picking;
mod profile;
mod profiles_page;
pub mod push_actions;
mod rebase_forecast;
pub mod rebase_plan;
pub mod ref_commands;
pub mod reflog_actions;
pub mod reflog_panel;
pub mod refs_panel;
pub mod remote_actions;
pub mod repo_view;
pub mod reset_prompt;
pub mod search_bar;
pub mod selection_panel;
pub mod settings_window;
pub mod setup;
pub mod shell;
pub mod shortcut_list;
pub mod shortcuts;
mod sideways;
mod signing_form;
pub mod signs;
pub mod squash_prompt;
mod stash_files;
mod submodule_actions;
pub mod switch;
mod tab_bar;
pub mod tag_actions;
mod template_prompt;
mod terminal_drawing;
pub mod terminal_panel;
pub mod terminal_view;
pub mod theme;
pub mod theme_picker;
mod together;
pub mod toolbar;
pub mod uncommit;
pub mod undo;
pub mod update_card;
pub mod update_pill;
mod upstream_prompt;
pub mod welcome;
pub mod working;
pub mod workspace;
pub mod worktree_actions;
mod worktree_prompts;

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{VirtualList, VirtualListScrollHandle};
use gpui_kit::{Context, Pixels, Rems, TestSupportExt, Window, div, prelude::*, px, rems};

/// Text size at 100 % zoom, in pixels; every other size is also given for this zoom.
const BASE_REM: f32 = 16.0;

/// A size that follows the zoom, from its pixels at 100 %.
fn zoomed(size: f32) -> Rems {
    rems(size / BASE_REM)
}

/// Around a menu as tall as the window, its edges included.
const MENU_MARGIN: f32 = 20.0;

/// A menu of commands takes the room it needs, up to the size of the window, before it scrolls.
fn roomy(menu: PopupMenu, window: &Window) -> PopupMenu {
    let room = window.viewport_size().map(|side| side - px(MENU_MARGIN));
    menu.max_w(room.width).max_h(room.height)
}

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
