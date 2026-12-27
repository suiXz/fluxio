//! Taking a side for every conflict left, or for the whole file, from the title of its column.

use fluxio_core::{ConflictFile, SideLabel};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    AnyElement, Context, SharedString, TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::model::merge_result::Side;

/// How much of a side goes to the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    /// Only where a choice is left.
    OpenConflicts,
    /// The file as this side has it, without anything of the other one.
    WholeFile,
}

impl RepoView {
    /// Takes a side in the result; nothing is written before the save, and one undo takes it back.
    pub fn take_side(
        &mut self,
        side: Side,
        extent: Extent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_many(
            |result, three| match extent {
                Extent::OpenConflicts => result.take_open(side, three),
                Extent::WholeFile => result.take_file(side, three),
            },
            window,
            cx,
        );
    }
}

/// The name of a side, without the title of its commit.
fn name_of(file: &ConflictFile, side: Side) -> String {
    match side {
        Side::Left => short_name(&file.left),
        Side::Right => short_name(&file.right),
    }
}

pub(super) fn short_name(label: &SideLabel) -> String {
    match label.name.is_empty() {
        true => t!("conflict.other_version").into_owned(),
        false => label.name.clone(),
    }
}

/// Button of a column that takes its side for more than one conflict.
pub(super) fn take_menu(side: Side, file: &ConflictFile, cx: &Context<RepoView>) -> AnyElement {
    let (name, other) = (name_of(file, side), name_of(file, side.other()));
    let (id, button_id) = match side {
        Side::Left => ("conflict-take-all-left", "take-all-left"),
        Side::Right => ("conflict-take-all-right", "take-all-right"),
    };
    let text = t!("conflict.take_all");
    let text = SharedString::from(match side {
        Side::Left => format!("{text} »"),
        Side::Right => format!("« {text}"),
    });
    let label = t!("conflict.take_all_of", name = name).into_owned();
    let view = cx.entity().downgrade();
    let button = Button::new(button_id)
        .label(text)
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, _| {
            let open = t!("conflict.take_open_note", name = name);
            let whole = t!("conflict.take_file_note", name = name, other = other);
            menu.item(entry(
                &view,
                (side, Extent::OpenConflicts),
                t!("conflict.take_open").into_owned(),
                open.into_owned(),
            ))
            .separator()
            .item(entry(
                &view,
                (side, Extent::WholeFile),
                t!("conflict.take_file").into_owned(),
                whole.into_owned(),
            ))
        });
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .flex_none()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(cx.theme().muted)
        .child(button)
        .into_any_element()
}

/// An entry of the menu: what it takes, and what becomes of the rest below.
fn entry(
    view: &WeakEntity<RepoView>,
    (side, extent): (Side, Extent),
    title: String,
    note: String,
) -> PopupMenuItem {
    let view = view.clone();
    let id = match extent {
        Extent::OpenConflicts => "take-open-conflicts",
        Extent::WholeFile => "take-whole-file",
    };
    PopupMenuItem::element(move |_, cx| {
        div()
            .id(id)
            .test_support()
            .aria_label(title.clone())
            .w(zoomed(320.))
            .py_1()
            .flex()
            .flex_col()
            .child(title.clone())
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(note.clone()),
            )
    })
    .on_click(move |_, window, cx| {
        let _ = view.update(cx, |view, cx| view.take_side(side, extent, window, cx));
    })
}
