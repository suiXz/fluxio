use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::Input;
use gpui_kit::{Action, AnyElement, App, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::{CloneRepo, NewRepo, OpenRepo};
use super::logo::logo;
use super::shell;
use super::shortcuts::written_for;
use super::theme::skin;
use super::workspace::Workspace;
use super::zoomed;
use crate::i18n::edit_menu;

pub fn render(workspace: &Workspace, _: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let filter = workspace.welcome_filter.read(cx).value().to_lowercase();
    let theme = cx.theme();
    let (muted, danger, hover) = (shell::quiet_text(cx), theme.danger, theme.list_hover);

    let keys = |action: &dyn Action| written_for(action, cx).unwrap_or_default();
    let open = t!("welcome.open_repo", keys = keys(&OpenRepo));
    let clone = t!("welcome.clone_repo", keys = keys(&CloneRepo));
    let new = t!("welcome.new_repo", keys = keys(&NewRepo));
    let mut recent = Vec::new();
    for (i, path) in workspace.settings.recent.iter().enumerate() {
        let shown = path.display().to_string();
        if !filter.is_empty() && !shown.to_lowercase().contains(&filter) {
            continue;
        }
        let exists = path.is_dir();
        let open_path = path.clone();
        let forget_path = path.clone();
        recent.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(("recent-repo", i))
                        .test_support()
                        .aria_label(shown.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_start()
                        .px_2()
                        .py_1()
                        .rounded(zoomed(skin(cx).row_radius))
                        .when(exists, |row| {
                            row.cursor_pointer()
                                .hover(move |row| row.bg(hover))
                                .on_click(cx.listener(move |workspace, _, window, cx| {
                                    workspace.open_recent(&open_path, window, cx)
                                }))
                        })
                        .when(!exists, |row| row.text_color(muted))
                        .child(shown),
                )
                .when(!exists, |row| {
                    row.child(
                        div()
                            .id(("recent-missing", i))
                            .test_support()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("welcome.missing")),
                    )
                })
                // Every entry can be removed, even one that exists but no longer opens.
                .child(
                    div()
                        .id(("recent-forget", i))
                        .test_support()
                        .px_2()
                        .text_xs()
                        .when(exists, |button| button.text_color(muted))
                        .cursor_pointer()
                        .on_click(cx.listener(move |workspace, _, _, cx| {
                            workspace.forget(&forget_path, cx)
                        }))
                        .child(t!("welcome.forget")),
                ),
        );
    }

    div()
        .id("welcome")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .pt(zoomed(80.))
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(logo(zoomed(72.)))
                .child(div().text_2xl().child("Fluxio")),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(entry("open-repo", open, cx).on_click(
                    cx.listener(|workspace, _, window, cx| workspace.prompt_open(window, cx)),
                ))
                .child(entry("clone-repo", clone, cx).on_click(
                    cx.listener(|workspace, _, window, cx| workspace.ask_clone(window, cx)),
                ))
                .child(entry("new-repo", new, cx).on_click(cx.listener(
                    |workspace, _, window, cx| workspace.ask_new_repo(None, window, cx),
                ))),
        )
        .when_some(workspace.error.as_ref(), |page, error| {
            page.child(
                div()
                    .id("welcome-error")
                    .test_support()
                    .aria_label(error.text.clone())
                    .text_color(danger)
                    .child(error.text.clone()),
            )
            .children(error.plain_folder.clone().map(|folder| {
                entry("create-here", t!("welcome.create_here"), cx).on_click(cx.listener(
                    move |workspace, _, window, cx| {
                        workspace.ask_new_repo(Some(&folder), window, cx)
                    },
                ))
            }))
        })
        .child(
            div()
                .w(zoomed(560.))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("welcome.recent")),
                )
                .child(
                    Input::new(&workspace.welcome_filter)
                        .id("welcome-search")
                        .context_menu(edit_menu),
                )
                .children(recent),
        )
        .into_any_element()
}

/// A way to get a repository.
fn entry(
    id: &'static str,
    text: std::borrow::Cow<'static, str>,
    cx: &App,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let theme = cx.theme();
    let hover = theme.accent;
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .px_4()
        .py_2()
        .rounded(zoomed(skin(cx).button_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
        .hover(move |entry| entry.bg(hover))
        .cursor_pointer()
        .child(text.into_owned())
}
