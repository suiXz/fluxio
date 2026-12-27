use std::borrow::Cow;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    Action, AnyElement, App, Context, ElementId, FontWeight, Hsla, SharedString, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloneRepo, NewRepo, OpenRepo};
use super::favorites::{FavoriteCommand, folder_of};
use super::icons;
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
    let (muted, danger) = (shell::quiet_text(cx), theme.danger);

    let keys = |action: &dyn Action| written_for(action, cx).unwrap_or_default();
    let open = t!("welcome.open_repo", keys = keys(&OpenRepo));
    let clone = t!("welcome.clone_repo", keys = keys(&CloneRepo));
    let new = t!("welcome.new_repo", keys = keys(&NewRepo));
    let favorites = favorite_rows(workspace, &filter, cx);
    let recent = recent_rows(workspace, &filter, cx);

    div()
        .id("welcome")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .pt(zoomed(80.))
        .pb_4()
        .gap_4()
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(logo(zoomed(72.)))
                .child(div().text_2xl().child("Fluxio")),
        )
        .child(
            div()
                .flex_none()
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
                .flex_none()
                .w(zoomed(560.))
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    Input::new(&workspace.welcome_filter)
                        .id("welcome-search")
                        .context_menu(edit_menu),
                )
                .when(!favorites.is_empty(), |page| {
                    page.child(group(t!("welcome.favorites"), favorites, muted))
                })
                .child(group(t!("welcome.recent"), recent, muted)),
        )
        .into_any_element()
}

/// A way to get a repository.
fn entry(
    id: &'static str,
    text: Cow<'static, str>,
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

/// Repositories under a title.
fn group(title: Cow<'static, str>, rows: Vec<AnyElement>, muted: Hsla) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .child(div().px_2().pb_1().text_sm().text_color(muted).child(title))
        .children(rows)
}

fn is_filtered_out(path: &Path, filter: &str) -> bool {
    !path.display().to_string().to_lowercase().contains(filter)
}

fn favorite_rows(
    workspace: &Workspace,
    filter: &str,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let favorites = &workspace.settings.favorites;
    // The order is the one of the whole list: it is not changed from a part of it.
    let (is_whole, last) = (filter.is_empty(), favorites.len().saturating_sub(1));
    let mut rows = Vec::new();
    for (i, path) in favorites.iter().enumerate() {
        if is_filtered_out(path, filter) {
            continue;
        }
        let row = row("favorite", i, path, true, cx);
        if !is_whole {
            rows.push(row.into_any_element());
            continue;
        }
        let step = |id, name: Cow<'static, str>, icon, to: Option<usize>| {
            let path = path.clone();
            small_button((id, i).into(), name, cx)
                .child(Icon::new(icon).xsmall())
                .when(to.is_none(), |button| button.invisible())
                .when_some(to, |button, to| {
                    button.on_click(cx.listener(move |workspace, _, _, cx| {
                        workspace.move_favorite(&path, to, cx)
                    }))
                })
        };
        let up = i.checked_sub(1);
        let down = (i < last).then_some(i + 1);
        let up = step("favorite-up", t!("favorite.move_up"), icons::MOVE_UP, up);
        let down = step(
            "favorite-down",
            t!("favorite.move_down"),
            icons::MOVE_DOWN,
            down,
        );
        let dragged = DraggedFavorite {
            path: path.clone(),
            from: i,
        };
        let border = cx.theme().drag_border;
        rows.push(
            row.child(up)
                .child(down)
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                // The line shows on which side of this row the other one will land.
                .drag_over::<DraggedFavorite>(move |row, dragged, _, _| {
                    let row = row.border_color(border);
                    match dragged.from.cmp(&i) {
                        Ordering::Less => row.border_b_2(),
                        Ordering::Equal => row,
                        Ordering::Greater => row.border_t_2(),
                    }
                })
                .on_drop(
                    cx.listener(move |workspace, dragged: &DraggedFavorite, _, cx| {
                        workspace.move_favorite(&dragged.path, i, cx)
                    }),
                )
                .into_any_element(),
        );
    }
    rows
}

fn recent_rows(
    workspace: &Workspace,
    filter: &str,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let settings = &workspace.settings;
    let mut rows = Vec::new();
    for (i, path) in settings.recent.iter().enumerate() {
        if settings.is_favorite(path) || is_filtered_out(path, filter) {
            continue;
        }
        let forgotten = path.clone();
        // Every entry can be removed, even one that exists but no longer opens.
        let forget = small_button(("recent-forget", i).into(), t!("welcome.forget"), cx)
            .child(t!("welcome.forget"))
            .on_click(cx.listener(move |workspace, _, _, cx| workspace.forget(&forgotten, cx)));
        rows.push(
            row("recent", i, path, false, cx)
                .child(forget)
                .into_any_element(),
        );
    }
    rows
}

/// A favorite being moved with the mouse; also what follows the pointer.
#[derive(Clone)]
struct DraggedFavorite {
    path: PathBuf,
    from: usize,
}

impl Render for DraggedFavorite {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(name_of(&self.path))
    }
}

fn name_of(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

/// An element that can still be added to.
trait Row: StatefulInteractiveElement + ParentElement + Styled + IntoElement {}

impl<E: StatefulInteractiveElement + ParentElement + Styled + IntoElement> Row for E {}

/// The star of a repository, then its name and its folder, which open it.
fn row(
    list: &'static str,
    i: usize,
    path: &Path,
    is_favorite: bool,
    cx: &Context<Workspace>,
) -> impl Row + use<> {
    let theme = cx.theme();
    let (muted, hover, yellow) = (shell::quiet_text(cx), theme.list_hover, theme.yellow);
    let id = |part: &str| ElementId::from((SharedString::from(format!("{list}-{part}")), i));
    let exists = path.is_dir();
    let repo = path.to_path_buf();
    let (icon, says, change) = match is_favorite {
        true => (
            icons::FAVORITE,
            t!("favorite.remove"),
            FavoriteCommand::Remove(repo),
        ),
        false => (
            icons::NOT_FAVORITE,
            t!("favorite.add"),
            FavoriteCommand::Add(repo),
        ),
    };
    let star =
        small_button(id("star"), says, cx)
            .child(Icon::new(icon).small())
            .when(is_favorite, |star| star.text_color(yellow))
            .on_click(cx.listener(move |workspace, _, window, cx| {
                workspace.run_favorite(&change, window, cx)
            }));
    let open_path = path.to_path_buf();
    let repo = div()
        .id(id("repo"))
        .test_support()
        .aria_label(path.display().to_string())
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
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
        .child(
            div()
                .flex_none()
                .max_w(zoomed(280.))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(name_of(path)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ellipsis_start()
                .text_color(muted)
                .child(folder_of(path)),
        );
    div()
        .id(id("row"))
        .test_support()
        .flex()
        .items_center()
        .gap_1()
        .child(star)
        .child(repo)
        .when(!exists, |row| {
            row.child(
                div()
                    .id(id("missing"))
                    .test_support()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("welcome.missing")),
            )
        })
}

fn small_button(
    id: ElementId,
    name: Cow<'static, str>,
    cx: &Context<Workspace>,
) -> impl Row + use<> {
    let hover = cx.theme().list_hover;
    div()
        .id(id)
        .test_support()
        .aria_label(name.into_owned())
        .flex_none()
        .p_1()
        .rounded(zoomed(skin(cx).row_radius))
        .text_xs()
        .text_color(shell::quiet_text(cx))
        .cursor_pointer()
        .hover(move |button| button.bg(hover))
}
