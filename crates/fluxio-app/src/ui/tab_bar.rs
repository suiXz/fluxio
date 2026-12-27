//! Tabs of a window: one per open repository, plus a blank one while the welcome screen is shown.
//!
//! The bar moves the window; what takes clicks in it hides it from the pointer (`occlude`).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, FontWeight, SharedString, TestSupportExt, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::actions::OpenRepo;
use super::clone_view::CloneView;
use super::favorites::tab_menu;
use super::icons;
use super::repo_view::RepoView;
use super::shell;
use super::shortcuts::written_for;
use super::theme::skin;
use super::workspace::Workspace;
use super::zoomed;

const MAX_TAB_WIDTH: f32 = 220.0;
const TAB_HEIGHT: f32 = 28.0;

/// A repository open in a window.
pub struct RepoTab {
    pub path: PathBuf,
    /// `None` until the tab is first shown.
    pub view: Option<Entity<RepoView>>,
    /// Set while the repository is being cloned, or could not be.
    pub clone: Option<Entity<CloneView>>,
}

/// A tab being moved with the mouse; also what follows the pointer.
#[derive(Clone)]
struct DraggedTab {
    path: PathBuf,
    name: String,
    from: usize,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .max_w(zoomed(MAX_TAB_WIDTH))
            .px_3()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .truncate()
            .child(self.name.clone())
    }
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

/// Folder name of the repository a linked worktree belongs to; `None` for any other folder.
pub fn worktree_of(path: &Path) -> Option<String> {
    let link = std::fs::read_to_string(path.join(".git")).ok()?;
    let git_dir = PathBuf::from(link.strip_prefix("gitdir:")?.trim());
    // `<repository>/.git/worktrees/<id>`, or `<bare repository>/worktrees/<id>`.
    let shared = git_dir
        .parent()
        .filter(|dir| dir.ends_with("worktrees"))?
        .parent()?;
    let repository = match shared.file_name()? == ".git" {
        true => shared.parent()?,
        false => shared,
    };
    Some(repository.file_name()?.to_string_lossy().into_owned())
}

/// Folder name of the repository a submodule belongs to; `None` for any other folder.
pub fn submodule_of(path: &Path) -> Option<String> {
    if !fluxio_git::is_submodule_folder(path) {
        return None;
    }
    let parent = path
        .ancestors()
        .skip(1)
        .find(|dir| dir.join(".git").exists())?;
    Some(parent.file_name()?.to_string_lossy().into_owned())
}

/// A tab dropped beside the others goes after them.
fn drop_last(
    workspace: &mut Workspace,
    dragged: &DraggedTab,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.move_tab(&dragged.path, usize::MAX, cx)
}

pub fn render(workspace: &Workspace, cx: &mut Context<Workspace>) -> AnyElement {
    let names = workspace.tab_titles(cx);
    let shown = workspace.shown_tab();
    let (drop_target, drag_border) = (cx.theme().drop_target, cx.theme().drag_border);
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
            let dragged = DraggedTab {
                path: workspace.tab_path(i).to_path_buf(),
                name: name.clone(),
                from: i,
            };
            let path = workspace.tab_path(i);
            let worktree = worktree_of(path)
                .map(|main| (t!("worktree.tab_tip", name = main), icons::WORKTREE));
            let submodule = submodule_of(path)
                .map(|parent| (t!("submodule.tab_tip", name = parent), icons::SUBMODULE));
            let mark = worktree
                .or(submodule)
                .map(|(tip, icon)| (SharedString::from(tip), icon));
            let icon = mark.clone().map(|(tip, icon)| tab_icon(i, tip, icon));
            // The one on screen shows the question itself.
            let asks = shown != Some(i) && workspace.is_asking(i, cx);
            let dot = asks.then(|| asking_dot(i, cx));
            let icons = icon.into_iter().chain(dot);
            let mark = match asks {
                true => Some(t!("ask.tab_tip").into()),
                false => mark.map(|(tip, _)| tip),
            };
            tab(("tab", i).into(), name, shown == Some(i), icons, close, cx)
                .when_some(mark, |tab, tip: SharedString| {
                    tab.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                // The line shows on which side of this tab the other one will land.
                .drag_over::<DraggedTab>(move |tab, dragged, _, _| {
                    let tab = tab.bg(drop_target).border_color(drag_border);
                    match dragged.from.cmp(&i) {
                        Ordering::Less => tab.border_r_2(),
                        Ordering::Equal => tab,
                        Ordering::Greater => tab.border_l_2(),
                    }
                })
                .on_drop(cx.listener(move |workspace, dragged: &DraggedTab, _, cx| {
                    workspace.move_tab(&dragged.path, i, cx)
                }))
                .on_click(
                    cx.listener(move |workspace, _, window, cx| workspace.show_tab(i, window, cx)),
                )
                .context_menu(tab_menu(workspace, i, cx))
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
        let blank = tab("tab-blank".into(), name, true, [], close, cx);
        tabs.push(blank.on_drop(cx.listener(drop_last)).into_any_element());
    }
    let shell::Header {
        hover,
        quiet: muted,
        ..
    } = shell::header(cx);
    let radius = skin(cx).row_radius;
    let keys = written_for(&OpenRepo, cx).unwrap_or_default();
    let open = SharedString::from(t!("tabs.open_repo", keys = keys));
    div()
        .id("tab-bar")
        .test_support()
        .flex_none()
        .h(zoomed(skin(cx).tab_bar_height))
        .w_full()
        .px(zoomed(skin(cx).gutter))
        .flex()
        .items_center()
        .gap_1()
        .text_size(zoomed(skin(cx).text))
        .on_drop(cx.listener(drop_last))
        .child(
            div()
                .id("tab-open")
                .test_support()
                .aria_label(open.clone())
                .flex_none()
                .h(zoomed(TAB_HEIGHT))
                .px_2()
                .flex()
                .items_center()
                .rounded(zoomed(radius))
                .text_color(muted)
                .cursor_pointer()
                .occlude()
                .hover(move |d| d.bg(hover))
                .tooltip(move |window, cx| Tooltip::new(open.clone()).build(window, cx))
                .on_click(cx.listener(|workspace, _, window, cx| workspace.prompt_open(window, cx)))
                .on_drop(cx.listener(|workspace, dragged: &DraggedTab, _, cx| {
                    workspace.move_tab(&dragged.path, 0, cx)
                }))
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
                    .h(zoomed(TAB_HEIGHT))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(zoomed(radius))
                    .text_color(muted)
                    .cursor_pointer()
                    .occlude()
                    .hover(move |d| d.bg(hover))
                    .on_drop(cx.listener(drop_last))
                    .on_click(
                        cx.listener(|workspace, _, window, cx| workspace.show_welcome(window, cx)),
                    )
                    .child(Icon::new(icons::NEW_TAB).small()),
            )
        })
        .into_any_element()
}

/// Mark of a tab showing a linked worktree or a submodule.
fn tab_icon(i: usize, tip: SharedString, icon: gpui_kit::assets::IconName) -> AnyElement {
    let id = match icon == icons::WORKTREE {
        true => "tab-worktree",
        false => "tab-submodule",
    };
    div()
        .id((id, i))
        .test_support()
        .aria_label(tip)
        .flex_none()
        .child(Icon::new(icon).xsmall())
        .into_any_element()
}

/// Mark of a tab, out of sight, where git waits for an answer.
fn asking_dot(i: usize, cx: &Context<Workspace>) -> AnyElement {
    div()
        .id(("tab-asks", i))
        .test_support()
        .aria_label(t!("ask.tab_tip"))
        .flex_none()
        .size(zoomed(6.))
        .rounded_full()
        .bg(cx.theme().primary)
        .into_any_element()
}

fn tab<I: IntoIterator<Item = AnyElement>>(
    id: ElementId,
    name: String,
    shown: bool,
    icons: I,
    close: AnyElement,
    cx: &Context<Workspace>,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<I> {
    let shell::Header {
        active,
        hover,
        quiet: muted,
        ..
    } = shell::header(cx);
    div()
        .id(id)
        .test_support()
        .aria_label(name.clone())
        .h(zoomed(TAB_HEIGHT))
        .min_w_0()
        .max_w(zoomed(MAX_TAB_WIDTH))
        .pl_3()
        .pr_1()
        .flex()
        .items_center()
        .gap_1()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .occlude()
        .when(shown, |tab| tab.bg(active).font_weight(FontWeight::MEDIUM))
        .when(!shown, |tab| {
            tab.text_color(muted).hover(move |d| d.bg(hover))
        })
        .children(icons)
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(close)
}

fn close_button(
    id: ElementId,
    cx: &Context<Workspace>,
) -> impl StatefulInteractiveElement + IntoElement + use<> {
    let shell::Header {
        active: hover,
        quiet: muted,
        ..
    } = shell::header(cx);
    div()
        .id(id)
        .test_support()
        .aria_label(t!("tabs.close"))
        .flex_none()
        .px_1()
        .py_1()
        .rounded_full()
        .text_color(muted)
        .hover(move |d| d.bg(hover))
        .child(Icon::new(icons::CLOSE).xsmall())
}
