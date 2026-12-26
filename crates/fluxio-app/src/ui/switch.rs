//! Ways to show the same thing, side by side: the one in use is lit.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, SharedString, TestSupportExt, div, prelude::*};

use super::diff_view::{BUTTON_HEIGHT, BUTTON_TEXT};
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;

pub(super) fn switch<T: Copy + PartialEq + 'static>(
    options: impl IntoIterator<Item = (&'static str, T, SharedString)>,
    current: T,
    choose: fn(&mut RepoView, T, &mut Context<RepoView>),
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let (idle, active, on_active, hover) = {
        let theme = cx.theme();
        (
            theme.muted,
            theme.primary,
            theme.primary_foreground,
            theme.accent,
        )
    };
    let option = |(id, value, label): (&'static str, T, SharedString)| {
        div()
            .id(id)
            .test_support()
            .aria_label(label.clone())
            .h_full()
            .px(zoomed(10.))
            .flex()
            .items_center()
            .rounded(zoomed(skin(cx).button_radius))
            .cursor_pointer()
            .when(value == current, |d| d.bg(active).text_color(on_active))
            .when(value != current, |d| d.hover(move |d| d.bg(hover)))
            .on_click(cx.listener(move |view, _, _, cx| choose(view, value, cx)))
            .child(label)
    };
    div()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .flex()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(idle)
        .text_size(zoomed(BUTTON_TEXT))
        .children(options.into_iter().map(option))
}
