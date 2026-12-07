//! Tabs of a window: one per open repository, plus a blank one while the welcome screen is shown.

use std::path::{Path, PathBuf};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, SharedString, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::icons;
use super::repo_view::RepoView;
use super::workspace::Workspace;
use super::zoomed;

const TAB_BAR_HEIGHT: f32 = 32.0;
const MAX_TAB_WIDTH: f32 = 220.0;

/// A repository open in a window.
pub struct RepoTab {
    pub path: PathBuf,
    /// `None` until the tab is first shown.
    pub view: Option<Entity<RepoView>>,
}

/// Name of each repository: its folder, after its parent folder when another one has the same.
pub fn tab_names(paths: &[&Path]) -> Vec<String> {
    let folder = |path: &Path| match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    };
    let folders: Vec<String> = paths.iter().map(|path| folder(path)).collect();
    folders
        .iter()
        .zip(paths)
        .map(|(name, path)| {
            let shared = folders.iter().filter(|other| *other == name).count() > 1;
            match path.parent().filter(|_| shared) {
                Some(parent) => format!("{}/{name}", folder(parent)),
                None => name.clone(),
            }
        })
        .collect()
}

pub fn render(workspace: &Workspace, cx: &mut Context<Workspace>) -> AnyElement {
    let names = workspace.tab_names();
    let shown = workspace.shown_tab();
    let mut tabs: Vec<AnyElement> = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let close = close_button(("tab-close", i).into(), cx)
                .on_click(cx.listener(move |workspace, _, window, cx| {
                    cx.stop_propagation();
                    workspace.close_tab(i, window, cx)
                }))
                .into_any_element();
            tab(("tab", i).into(), name, shown == Some(i), close, cx)
                .on_click(
                    cx.listener(move |workspace, _, window, cx| workspace.show_tab(i, window, cx)),
                )
                .into_any_element()
        })
        .collect();
    if shown.is_none() {
        let close = close_button("tab-blank-close".into(), cx)
            .on_click(cx.listener(|workspace, _, window, cx| {
                cx.stop_propagation();
                workspace.close_shown_tab(window, cx)
            }))
            .into_any_element();
        let name = t!("tabs.new").into_owned();
        tabs.push(tab("tab-blank".into(), name, true, close, cx).into_any_element());
    }
    let theme = cx.theme();
    let (hover, muted) = (theme.list_hover, theme.muted_foreground);
    div()
        .id("tab-bar")
        .test_support()
        .flex_none()
        .h(zoomed(TAB_BAR_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .bg(theme.sidebar)
        .border_b_1()
        .border_color(theme.border)
        .text_sm()
        .child(
            div()
                .id("tab-open")
                .test_support()
                .aria_label(t!("tabs.open_repo"))
                .flex_none()
                .h_full()
                .px_3()
                .flex()
                .items_center()
                .border_r_1()
                .border_color(theme.border)
                .text_color(muted)
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .tooltip(|window, cx| {
                    Tooltip::new(SharedString::from(t!("tabs.open_repo"))).build(window, cx)
                })
                .on_click(cx.listener(|workspace, _, window, cx| workspace.prompt_open(window, cx)))
                .child(Icon::new(icons::OPEN_REPO).small()),
        )
        .children(tabs)
        .when(shown.is_some(), |bar| {
            bar.child(
                div()
                    .id("tab-new")
                    .test_support()
                    .aria_label(t!("tabs.new"))
                    .flex_none()
                    .mx_1()
                    .px_2()
                    .rounded_sm()
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .on_click(
                        cx.listener(|workspace, _, window, cx| workspace.show_welcome(window, cx)),
                    )
                    .child("+"),
            )
        })
        .into_any_element()
}

fn tab(
    id: ElementId,
    name: String,
    shown: bool,
    close: AnyElement,
    cx: &Context<Workspace>,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let theme = cx.theme();
    let (background, hover, muted) = (theme.background, theme.list_hover, theme.muted_foreground);
    div()
        .id(id)
        .test_support()
        .aria_label(name.clone())
        .h_full()
        .flex_1()
        .min_w_0()
        .max_w(zoomed(MAX_TAB_WIDTH))
        .pl_3()
        .pr_1()
        .flex()
        .items_center()
        .gap_1()
        .border_r_1()
        .border_color(theme.border)
        .cursor_pointer()
        .when(shown, |tab| tab.bg(background))
        .when(!shown, |tab| {
            tab.text_color(muted).hover(move |d| d.bg(hover))
        })
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(close)
}

fn close_button(
    id: ElementId,
    cx: &Context<Workspace>,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let theme = cx.theme();
    let (hover, muted) = (theme.list_active, theme.muted_foreground);
    div()
        .id(id)
        .test_support()
        .aria_label(t!("tabs.close"))
        .flex_none()
        .px_1()
        .rounded_sm()
        .text_xs()
        .text_color(muted)
        .hover(move |d| d.bg(hover))
        .child("✕")
}
