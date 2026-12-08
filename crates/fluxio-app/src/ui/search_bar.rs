use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::Input;
use gpui_kit::{AnyElement, Context, KeyDownEvent, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::commit_list::HEADER_HEIGHT;
use super::repo_view::RepoView;
use super::zoomed;
use crate::i18n::edit_menu;

/// "2/5", or "0 results" when nothing matches.
pub fn count_label(current: Option<usize>, total: usize) -> String {
    match current {
        Some(current) if total > 0 => format!("{}/{total}", current + 1),
        _ => t!("search.no_results").into_owned(),
    }
}

pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let Some((input, state)) = view.search_ui() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let (border, background) = (theme.border, theme.popover);
    let count = count_label(state.current, state.matches.len());
    let step = |id: &'static str, text: &'static str, delta: isize, cx: &mut Context<RepoView>| {
        div()
            .id(id)
            .px_1()
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| view.step_search(delta, cx)))
            .child(text)
    };
    div()
        .id("search-bar")
        .test_support()
        .absolute()
        .top(zoomed(HEADER_HEIGHT + 8.))
        .right_4()
        .w(zoomed(360.))
        .p_1()
        .flex()
        .items_center()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(background)
        .shadow_md()
        // Caught before the input: ↑ and ↓ move between matches, like the arrow buttons.
        .capture_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let delta = match event.keystroke.key.as_str() {
                "down" => 1,
                "up" => -1,
                _ => return,
            };
            view.step_search(delta, cx);
            cx.stop_propagation();
        }))
        .child(
            div()
                .flex_1()
                .child(Input::new(input).id("search-input").context_menu(edit_menu)),
        )
        .child(
            div()
                .id("search-count")
                .test_support()
                .aria_label(count.clone())
                .text_xs()
                .child(count),
        )
        .child(step("search-prev", "↑", -1, cx))
        .child(step("search-next", "↓", 1, cx))
        .child(
            div()
                .id("search-close")
                .px_1()
                .cursor_pointer()
                .on_click(cx.listener(|view, _, _, cx| view.close_search(cx)))
                .child("✕"),
        )
        .into_any_element()
}
