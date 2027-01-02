//! The graph reduced to the current branch and its base: the button over the graph, then the line
//! that says what is shown, where the base can be changed.

use fluxio_core::{GitRef, RefKind};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, SharedString, TestSupportExt, WeakEntity, Window, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::theme::skin;
use super::{icons, zoomed};
use crate::model::focus::{Focused, GraphFocus};

/// Under it, the button over the graph is only its icon.
const BUTTON_ROOM: f32 = 560.0;

/// Tallest list of branches to choose a base from.
const MENU_HEIGHT: f32 = 420.0;

impl RepoView {
    /// Reduces the graph to the current branch and its base, or shows it whole again.
    pub fn focus_graph(&mut self, on: bool, cx: &mut Context<Self>) {
        self.change_focus(cx, |focus| focus.on = on);
    }

    /// Shows the commits of the branches merged in the base, or folds them.
    pub fn show_merged(&mut self, merged: bool, cx: &mut Context<Self>) {
        self.change_focus(cx, |focus| focus.asked.merged = merged);
    }

    /// Compares the current branch with this one from now on, or with the one Fluxio finds.
    pub fn choose_base(&mut self, base: Option<&str>, cx: &mut Context<Self>) {
        let focused = self.snapshot().and_then(|snapshot| snapshot.focused());
        let Some(branch) = focused.and_then(|focused| focused.branch.as_ref()) else {
            return;
        };
        let branch = branch.full_name.clone();
        self.change_focus(cx, |focus| {
            match base {
                Some(base) => focus.asked.bases.insert(branch, base.to_owned()),
                None => focus.asked.bases.remove(&branch),
            };
        });
    }

    fn change_focus(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut GraphFocus)) {
        let before = self.graph_focus.clone();
        change(&mut self.graph_focus);
        if self.graph_focus == before {
            return;
        }
        let (path, focus) = (self.path().to_path_buf(), self.graph_focus.clone());
        self.change_settings(|settings| settings.focus_graph(&path, focus), cx);
        self.reshape(cx);
        cx.notify();
    }
}

/// The button that reduces the graph, while it is whole.
pub(super) fn button(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let snapshot = view.snapshot()?;
    if snapshot.focused().is_some() || snapshot.head.target().is_none() {
        return None;
    }
    let text: SharedString = t!("focus.reduce").into();
    let has_room = view.list_width.is_none_or(|width| width >= BUTTON_ROOM);
    let button = Button::new("graph-focus")
        .icon(icons::BRANCH)
        .ghost()
        .xsmall()
        .on_click(cx.listener(|view, _, _, cx| view.focus_graph(true, cx)));
    let button = match has_room {
        true => button.label(text),
        false => button.tooltip(text),
    };
    Some(
        div()
            .flex_none()
            .mr(zoomed(24.))
            .child(button)
            .into_any_element(),
    )
}

/// What the graph shows while it is reduced.
pub(super) fn banner(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let snapshot = view.snapshot()?;
    let focused = snapshot.focused()?;
    let theme = cx.theme();
    let (muted, link, ground) = (theme.muted_foreground, theme.link, theme.muted);
    let name = match &focused.branch {
        Some(branch) => branch.name.clone(),
        None => view.head_name(),
    };
    let merged = view.graph_focus.asked.merged;
    let (also, choice, count) = match &focused.base {
        Some(base) => {
            let form = if focused.since == 1 { "one" } else { "other" };
            let key = format!("focus.since.{form}");
            let count = t!(key, count = focused.since, base = base.name);
            let also = Some(t!("focus.and_base"));
            (also, base.name.clone(), Some(count))
        }
        None => {
            let key = match merged {
                true => "focus.merged_shown",
                false => "focus.merged_folded",
            };
            (None, t!(key).into_owned(), None)
        }
    };
    let entity = cx.entity().downgrade();
    let text = [Some(name.clone().into()), count.clone()];
    let text: Vec<_> = text.into_iter().flatten().collect();
    Some(
        div()
            .id("graph-focus-banner")
            .test_support()
            .aria_label(text.join(", "))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .mx_2()
            .mt_2()
            .px_3()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .bg(ground)
            .text_xs()
            .child(Icon::new(icons::BRANCH).xsmall())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .children(also.map(|also| div().flex_none().text_color(muted).child(also)))
            .child(
                Button::new("graph-base")
                    .label(choice)
                    .dropdown_caret(true)
                    .outline()
                    .xsmall()
                    .tooltip(t!("focus.choose"))
                    .dropdown_menu(move |menu, window, cx| base_menu(menu, &entity, window, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .children(count),
            )
            .child(
                div()
                    .id("show-whole-graph")
                    .test_support()
                    .flex_none()
                    .cursor_pointer()
                    .text_color(link)
                    .on_click(cx.listener(|view, _, _, cx| view.focus_graph(false, cx)))
                    .child(t!("filter.show_all")),
            )
            .into_any_element(),
    )
}

/// The bases to choose from, then whether the merged branches are shown.
fn base_menu(
    menu: PopupMenu,
    entity: &WeakEntity<RepoView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(view) = entity.upgrade() else {
        return menu;
    };
    let view = view.read(cx);
    let Some((snapshot, focused)) = view.snapshot().and_then(|s| Some((s, s.focused()?))) else {
        return menu;
    };
    let merged = view.graph_focus.asked.merged;
    let focused = focused.clone();
    let others = other_bases(&focused, &snapshot.refs);
    let mut menu = menu;
    if let Some(branch) = &focused.branch {
        menu = menu.label(t!("focus.base_of", branch = branch.name));
        if let Some(found) = &focused.found {
            let label = t!("focus.found", base = found.name);
            let is_it = focused.base.as_ref() == Some(found);
            menu = menu.item(base_item(label.into(), is_it, None, entity));
        }
        let chosen = focused.base.as_ref();
        if let Some(base) = chosen.filter(|base| focused.found.as_ref() != Some(*base)) {
            let name = Some(base.full_name.clone());
            menu = menu.item(base_item(base.name.clone().into(), true, name, entity));
        }
        if !others.is_empty() {
            let view = entity.clone();
            menu = menu.submenu(t!("focus.other"), window, cx, move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(MENU_HEIGHT));
                others.iter().fold(menu, |menu, other| {
                    let name = Some(other.full_name.clone());
                    menu.item(base_item(other.name.clone().into(), false, name, &view))
                })
            });
        }
        menu = menu.separator();
    }
    let view = entity.clone();
    menu.item(
        PopupMenuItem::new(t!("focus.show_merged"))
            .checked(merged)
            .on_click(move |_, _, cx: &mut App| {
                let _ = view.update(cx, |view, cx| view.show_merged(!merged, cx));
            }),
    )
}

/// The branches that are not already in the menu, the local ones first.
fn other_bases(focused: &Focused, refs: &[GitRef]) -> Vec<GitRef> {
    let listed = [&focused.branch, &focused.base, &focused.found];
    let is_listed = |r: &GitRef| listed.iter().any(|known| known.as_ref() == Some(r));
    let others = refs.iter().filter(|r| !is_listed(r));
    let (local, rest): (Vec<_>, Vec<_>) = others.partition(|r| r.kind == RefKind::LocalBranch);
    let remote = rest.into_iter();
    let remote = remote.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
    local.into_iter().chain(remote).cloned().collect()
}

fn base_item(
    label: SharedString,
    checked: bool,
    base: Option<String>,
    view: &WeakEntity<RepoView>,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, _, cx: &mut App| {
            let _ = view.update(cx, |view, cx| view.choose_base(base.as_deref(), cx));
        })
}
