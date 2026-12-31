//! How much of a file its diff shows: the "Display" menu, and the lines hidden between the hunks.

use std::collections::BTreeSet;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{AnyElement, Context, IntoElement, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::actions::{ToggleDiffWrap, ToggleWholeFile};
use super::diff_view::{BUTTON_HEIGHT, BUTTON_TEXT, DiffDocument, DiffItem, SplitItem, Unfolded};
use super::outside::diff_entry;
use super::patch_export::entry;
use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::skin;
use super::{icons, zoomed};
use crate::settings::DiffLayout;

impl RepoView {
    pub fn diff_wrap(&self) -> bool {
        self.diff_wrap
    }

    pub fn diff_whole_file(&self) -> bool {
        self.diff_whole_file
    }

    pub(super) fn toggle_diff_wrap(&mut self, cx: &mut Context<Self>) {
        self.set_diff_wrap(!self.diff_wrap, cx);
    }

    /// Wraps the long lines of every diff or not, and remembers it; the same line stays on top.
    pub fn set_diff_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        if wrap == self.diff_wrap {
            return;
        }
        self.change_settings(|settings| settings.diff_wrap = wrap, cx);
        let (row, _) = self.first_diff_row(cx);
        self.diff_wrap = wrap;
        self.scroll_diff_to(row, cx);
        cx.notify();
    }

    pub(super) fn toggle_whole_file(&mut self, cx: &mut Context<Self>) {
        self.set_whole_file(!self.diff_whole_file, cx);
    }

    /// Shows whole files in every diff or not, and remembers it.
    pub fn set_whole_file(&mut self, whole: bool, cx: &mut Context<Self>) {
        if whole == self.diff_whole_file {
            return;
        }
        self.change_settings(|settings| settings.diff_whole_file = whole, cx);
        self.diff_whole_file = whole;
        cx.notify();
    }

    /// Shows the lines hidden before a hunk, or after the last one.
    pub fn unfold(&mut self, gap: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.diff_document() else {
            return;
        };
        let mut unfolded = doc.unfolded.clone();
        unfolded.gaps.insert(gap);
        self.prepare_diff(unfolded, cx);
    }

    /// Shows every line of the file, this time only.
    pub(super) fn unfold_all(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.diff_document() else {
            return;
        };
        let gaps = (0..doc.diff.gaps.len()).collect();
        let whole = doc.unfolded.whole;
        self.prepare_diff(Unfolded { whole, gaps }, cx);
    }

    /// Prepares the open diff again when the theme or the choice of whole files has changed.
    pub(super) fn rebuild_diff(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.diff_document() else {
            return;
        };
        let whole = self.diff_whole_file;
        if doc.dark == cx.theme().is_dark() && doc.unfolded.whole == whole {
            return;
        }
        // What was opened by hand closes with the rest.
        let gaps = match doc.unfolded.whole == whole {
            true => doc.unfolded.gaps.clone(),
            false => BTreeSet::new(),
        };
        self.prepare_diff(Unfolded { whole, gaps }, cx);
    }

    /// Prepares the open diff in the background; its scroll and current hunk are kept.
    fn prepare_diff(&mut self, unfolded: Unfolded, cx: &mut Context<Self>) {
        let wanted = (unfolded, cx.theme().is_dark());
        if self.diff_wanted.as_ref() == Some(&wanted) {
            return;
        }
        let Some(open) = self.center.diff() else {
            return;
        };
        let Some(doc) = &open.document else {
            return;
        };
        let (path, diff) = (open.path.clone(), doc.diff.clone());
        let (submodule, pictures) = (doc.submodule.clone(), doc.pictures.clone());
        let searched = open.searched.clone();
        self.diff_wanted = Some(wanted.clone());
        let (unfolded, dark) = wanted;
        let task = cx.background_spawn(async move {
            let document = DiffDocument::unfolded(diff, dark, unfolded);
            let mut document = document.with_finds(searched.as_ref());
            document.submodule = submodule;
            document.pictures = pictures;
            document
        });
        self._diff_rebuild = Some(cx.spawn(async move |this, cx| {
            let document = task.await;
            let _ = this.update(cx, |view, cx| {
                view.diff_wanted = None;
                view.replace_document(&path, document, cx);
                cx.notify();
            });
        }));
    }

    /// Shows the same diff prepared in another way, unless the file has changed meanwhile.
    fn replace_document(&mut self, path: &str, document: DiffDocument, cx: &mut Context<Self>) {
        let top = self.line_on_top(cx);
        let open = self.center.diff_mut().filter(|open| open.path == path);
        let Some(open) = open else {
            return;
        };
        let Some(shown) = open
            .document
            .as_ref()
            .filter(|doc| doc.diff == document.diff)
        else {
            return;
        };
        let refolded = shown.unfolded.whole != document.unfolded.whole;
        let moved = shown.unfolded != document.unfolded;
        let found_none = shown.finds.is_empty();
        open.document = Some(document);
        self.mark_diff_again(cx);
        if moved {
            // Rows are counted from the top of the list.
            self.code_selection.clear();
        }
        if let Some((line, past)) = top.filter(|_| refolded)
            && let Some(doc) = self.diff_document()
            && let Some(row) = doc.line_row(line.0, line.1, self.diff_layout())
        {
            self.scroll_diff_past(row, past, cx);
        }
        // The lines just unfolded were asked for to find it there.
        if found_none && moved && self.is_searching_file() {
            self.show_find(0, cx);
        }
    }

    /// The first line of a hunk in sight, and how far it is above the top of the diff.
    pub(super) fn line_on_top(
        &self,
        cx: &Context<Self>,
    ) -> Option<((usize, usize), gpui_kit::Pixels)> {
        let (first, past) = self.first_diff_row(cx);
        let doc = self.diff_document()?;
        let of_hunk = |block: usize| block < doc.diff.hunks.len();
        let (row, line) = match self.diff_layout() {
            DiffLayout::Unified => {
                let rows = doc.items.iter().enumerate().skip(first);
                let mut lines = rows.filter_map(|(row, item)| match *item {
                    DiffItem::Line(block, line) => Some((row, (block, line))),
                    _ => None,
                });
                lines.find(|(_, (block, _))| of_hunk(*block))?
            }
            DiffLayout::Split => {
                let rows = doc.split_items.iter().enumerate().skip(first);
                let mut lines = rows.filter_map(|(row, item)| match *item {
                    SplitItem::Pair(block, old, new) => Some((row, (block, old.or(new)?))),
                    _ => None,
                });
                lines.find(|(_, (block, _))| of_hunk(*block))?
            }
        };
        let below = self.diff_row_top(row, cx) - self.diff_row_top(first, cx);
        Some((line, past - gpui_kit::px(below)))
    }
}

/// Button of the header that opens the "Display" menu.
pub(super) fn menu_button(view: &RepoView, cx: &Context<RepoView>) -> impl IntoElement {
    let (wrap, whole) = (view.diff_wrap, view.diff_whole_file);
    let (focus, entity) = (view.diff_focus.clone(), cx.entity().downgrade());
    // Neither git nor another tool can read what is not saved.
    let is_unsaved = view.open_diff_source().is_none();
    let button = Button::new("diff-display")
        .icon(Icon::new(icons::DISPLAY).text_color(cx.theme().foreground))
        .ghost()
        .xsmall()
        .tooltip(t!("diff.display"))
        .dropdown_menu(move |menu, _, cx| {
            menu.action_context(focus.clone())
                .menu_with_check(t!("diff.wrap"), wrap, Box::new(ToggleDiffWrap))
                .menu_with_check(t!("diff.whole_file"), whole, Box::new(ToggleWholeFile))
                .when(!is_unsaved, |menu| {
                    menu.separator()
                        .item(diff_entry(&entity, cx))
                        .item(entry(&entity, |view, window, cx| {
                            view.export_open_file(window, cx)
                        }))
                })
        });
    div()
        .id("diff-display-menu")
        .test_support()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .px(zoomed(4.))
        .flex()
        .items_center()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(cx.theme().muted)
        // The menu is not code.
        .font_family(cx.theme().font_family.clone())
        .child(button)
}

/// Shows the lines hidden above a hunk; nothing when there are none.
pub(super) fn unfold_button(
    gap: usize,
    hidden: usize,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    if hidden == 0 {
        return None;
    }
    let form = if hidden == 1 { "one" } else { "other" };
    let text = t!(format!("diff.unfold.{form}"), count = hidden).into_owned();
    let button = div()
        .id(("diff-unfold", gap))
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap(zoomed(6.))
        .text_size(zoomed(BUTTON_TEXT))
        .text_color(cx.theme().link)
        .cursor_pointer()
        .hover(|button| button.underline())
        .on_click(cx.listener(move |view, _, _, cx| view.unfold(gap, cx)))
        .child(Sign::Add)
        .child(text);
    Some(button.into_any_element())
}
