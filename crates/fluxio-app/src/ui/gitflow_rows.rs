//! The section of GitFlow in the left panel.

use fluxio_core::{FlowKind, GitRef};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, TestSupportExt, WeakEntity, div, prelude::*,
};
use rust_i18n::t;

use super::commands::{RepoCommand, item_of};
use super::repo_view::RepoView;
use super::theme::skin;
use super::{icons, shell, zoomed};
use crate::model::ref_tree::{SectionKind, section_label};

/// The name of the section, and the button that starts a branch.
pub(super) fn header(collapsed: bool, cx: &mut Context<RepoView>) -> AnyElement {
    let entity = cx.entity().downgrade();
    let start = Button::new("flow-start-button")
        .label(t!("flow.start.button"))
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, cx| start_menu(menu, &entity, cx));
    let label = section_label(SectionKind::Flow);
    let title = div()
        .id("section:GitFlow")
        .test_support()
        .aria_label(label.clone())
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(shell::quiet_text(cx))
        .on_click(cx.listener(|view, _, _, cx| view.toggle_section(SectionKind::Flow, cx)))
        .child(label)
        .when(collapsed, |title| {
            title.child(Icon::new(icons::FOLDED).xsmall())
        });
    div()
        .h(zoomed(skin(cx).ref_row))
        .w_full()
        .pl(zoomed(20.))
        .pr(zoomed(12.))
        .flex()
        .items_center()
        .child(title)
        .child(div().id("flow-start").test_support().child(start))
        .into_any_element()
}

/// The button that finishes the branch of a row.
pub(super) fn finish_button(git_ref: &GitRef, cx: &mut Context<RepoView>) -> AnyElement {
    let branch = git_ref.name.clone();
    let id = ElementId::Name(format!("finish:{branch}").into());
    let finish = Button::new("finish")
        .label(t!("flow.finish.button"))
        .ghost()
        .xsmall()
        .on_click(cx.listener(move |view, _, window, cx| {
            // The row under it would show the branch.
            cx.stop_propagation();
            view.ask_finish_flow(&branch, window, cx);
        }));
    let label = t!("flow.finish.button").into_owned();
    let button = div().id(id).test_support().aria_label(label);
    button.flex_none().child(finish).into_any_element()
}

/// What can be started and from where, then the settings.
fn start_menu(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let Some(flow) = view.upgrade().and_then(|v| v.read(cx).flow().cloned()) else {
        return menu;
    };
    let menu = FlowKind::ALL.into_iter().fold(menu, |menu, kind| {
        let from = flow.start(kind);
        let name = match kind {
            FlowKind::Feature => t!("flow.start.feature_menu", from = from),
            FlowKind::Release => t!("flow.start.release_menu", from = from),
            FlowKind::Hotfix => t!("flow.start.hotfix_menu", from = from),
        };
        let view = view.clone();
        menu.item(PopupMenuItem::new(name).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| view.ask_start_flow(kind, window, cx));
        }))
    });
    let settings = item_of(view, RepoCommand::Flow, cx);
    settings.into_iter().fold(menu.separator(), PopupMenu::item)
}

/// The name of a kind of branches, and that there are none if so.
pub(super) fn group(kind: FlowKind, is_empty: bool, cx: &mut Context<RepoView>) -> AnyElement {
    let (id, name) = match kind {
        FlowKind::Feature => ("flow-group:feature", t!("flow.group.feature")),
        FlowKind::Release => ("flow-group:release", t!("flow.group.release")),
        FlowKind::Hotfix => ("flow-group:hotfix", t!("flow.group.hotfix")),
    };
    let none = is_empty.then(|| t!("flow.group.none").into_owned());
    let label = match &none {
        Some(none) => format!("{name}, {none}"),
        None => name.to_string(),
    };
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .h(zoomed(skin(cx).ref_row))
        .w_full()
        .px(zoomed(10.))
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(shell::quiet_text(cx))
        .child(name.into_owned())
        .children(none)
        .into_any_element()
}
