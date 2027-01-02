//! Several commits chosen in the graph: clicks and keys, the panel on the right and their menu.

use std::rc::Rc;

use fluxio_core::{Commit, CommitId, RebaseAction};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Modifiers, SharedString, TestSupportExt, WeakEntity,
    Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{ExtendDown, ExtendUp};
use super::branch_actions::{Look, button};
use super::patch_export::commit_export;
use super::picking::{Pick, PickEntry, pick_menu};
use super::repo_view::RepoView;
use super::signs::{Sign, sign_button};
use super::theme::skin;
use super::{PANEL_PADDING, scrolling, together, zoomed};
use crate::model::selection::Selection;
use crate::model::snapshot::RepoSnapshot;

/// Commits listed without scrolling: the files below need the room.
const LISTED: usize = 5;

/// The first entries of the menu are also buttons of the panel.
const IN_PANEL: usize = 3;

impl RepoView {
    /// Rows of the selected commits, in the order of the graph: one, or several chosen together.
    pub fn chosen_rows(&self) -> Vec<usize> {
        match (self.snapshot(), self.has_several()) {
            (Some(snapshot), true) => self.selection.rows(snapshot),
            _ => self.selected.into_iter().collect(),
        }
    }

    /// Whether several commits are selected.
    pub(super) fn has_several(&self) -> bool {
        self.selected
            .is_some_and(|row| self.is_one_of_several(row, row))
    }

    pub(super) fn is_chosen(&self, row: usize) -> bool {
        let Some(current) = self.selected else {
            return false;
        };
        current == row || self.is_one_of_several(current, row)
    }

    fn is_one_of_several(&self, current: usize, row: usize) -> bool {
        let Some(snapshot) = self.snapshot() else {
            return false;
        };
        let holds = |row: usize| {
            let commits = &snapshot.commits;
            row < commits.len() && self.selection.holds(&commits.id(row))
        };
        holds(current) && holds(row)
    }

    /// The selected commits, in the order of the graph.
    pub(super) fn chosen_commits(&self) -> Vec<&Commit> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let rows = self.chosen_rows().into_iter();
        rows.filter_map(|row| snapshot.commits.get(row)).collect()
    }

    /// A click on a row: ⌘, or Ctrl, adds or takes out its commit, ⇧ goes on to it.
    pub(super) fn click_row(&mut self, row: usize, keys: Modifiers, cx: &mut Context<Self>) {
        if keys.secondary(cx) {
            self.toggle_row(row, cx);
        } else if keys.shift {
            self.change_selection(cx, |selection, snapshot, current| {
                selection.extend_to(snapshot, current, row)
            });
        } else {
            self.select_row(row, cx);
        }
    }

    /// Adds the commit of a row to the selected ones, or takes it out.
    pub fn toggle_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.change_selection(cx, |selection, snapshot, current| {
            selection.toggle(snapshot, current, row)
        });
    }

    /// Changes the selection; `act` gives the row that becomes the current one, if any does.
    fn change_selection(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Selection, &RepoSnapshot, Option<usize>) -> Option<usize>,
    ) {
        let Some(snapshot) = self.shared_snapshot() else {
            return;
        };
        let mut selection = self.selection.clone();
        let Some(row) = act(&mut selection, &snapshot, self.selected) else {
            return;
        };
        self.pass_row(row, cx);
        self.selection = selection;
        self.comparison = None;
        self.history = None;
        cx.notify();
    }

    /// Goes back to the current commit alone.
    pub(super) fn leave_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        cx.notify();
    }

    /// Row selected in a new reading of the graph: the same commit, else another selected one,
    /// else HEAD's.
    pub(super) fn row_kept(
        &self,
        snapshot: &RepoSnapshot,
        previous: Option<&CommitId>,
    ) -> Option<usize> {
        let renamed = self.renamed_stash.as_ref();
        let renamed = renamed.filter(|(old, _)| Some(old) == previous);
        let previous = renamed.map(|(_, new)| new).or(previous);
        let same = previous.and_then(|id| snapshot.row_of(id));
        let others = previous.filter(|_| self.has_several());
        same.or_else(|| others.and_then(|_| self.selection.rows(snapshot).first().copied()))
            .or_else(|| snapshot.head_row())
            .or((!snapshot.commits.is_empty()).then_some(0))
    }

    pub(super) fn on_extend_down(
        &mut self,
        extend: &ExtendDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on_working() {
            return self.on_extend_files_down(extend, window, cx);
        }
        self.change_selection(cx, |selection, snapshot, current| {
            selection.step(snapshot, current, true)
        });
    }

    pub(super) fn on_extend_up(
        &mut self,
        extend: &ExtendUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on_working() {
            return self.on_extend_files_up(extend, window, cx);
        }
        self.change_selection(cx, |selection, snapshot, current| {
            selection.step(snapshot, current, false)
        });
    }

    /// What can be done with the selected commits, for the menu and the panel.
    pub fn selection_entries(&self) -> Vec<PickEntry> {
        let (Some(snapshot), commits) = (self.snapshot(), self.chosen_commits()) else {
            return Vec::new();
        };
        let (count, name) = (commits.len(), self.head_name());
        let merges = commits.iter().any(|commit| commit.parents.len() > 1);
        let blocked = self
            .busy_reason()
            .or_else(|| merges.then(|| t!("selection.has_merge").into_owned()));
        let inside = commits
            .iter()
            .filter(|c| snapshot.is_in_head(&c.id))
            .count();
        let outside = count - inside;
        let already = match inside {
            0 => None,
            1 => Some(t!("selection.already_in.one", count = inside, name = name)),
            _ => Some(t!(
                "selection.already_in.other",
                count = inside,
                name = name
            )),
        };
        let absent = match outside {
            0 => None,
            1 => Some(t!("selection.not_in.one", count = outside, name = name)),
            _ => Some(t!("selection.not_in.other", count = outside, name = name)),
        };
        // A revert undoes the newest first, a cherry-pick starts from the oldest.
        let newest_first: Vec<CommitId> = commits.iter().map(|c| c.id.clone()).collect();
        let oldest_first = newest_first.iter().rev().cloned().collect();
        let mut entries = vec![
            PickEntry {
                label: t!("selection.cherry_pick", count = count, name = name).into_owned(),
                reason: blocked.clone().or(already.map(Into::into)),
                pick: Pick::CherryPickAll(oldest_first),
            },
            PickEntry {
                label: t!("selection.revert", count = count).into_owned(),
                reason: blocked.or(absent.clone().map(Into::into)),
                pick: Pick::RevertAll(newest_first.clone()),
            },
        ];
        let oldest = commits.last();
        let base = oldest.and_then(|commit| commit.parents.first().cloned());
        let reason = self
            .busy_reason()
            .or_else(|| absent.map(Into::into))
            .or_else(|| match &base {
                Some(base) => self.rebase_reason(base),
                None => Some(t!("selection.first_commit").into_owned()),
            });
        let Some(base) = base.or_else(|| newest_first.last().cloned()) else {
            return entries;
        };
        let labels = [
            (RebaseAction::Squash, t!("selection.squash")),
            (RebaseAction::Fixup, t!("selection.fixup")),
            (RebaseAction::Drop, t!("selection.drop", count = count)),
        ];
        entries.extend(labels.map(|(action, label)| PickEntry {
            label: label.into_owned(),
            reason: reason.clone(),
            pick: Pick::RebaseAll {
                base: base.clone(),
                commits: newest_first.clone(),
                action,
            },
        }));
        entries
    }

    /// Compares two selected commits, from the oldest to the newest.
    fn compare_chosen(&mut self, cx: &mut Context<Self>) {
        let (rows, commits) = (self.chosen_rows(), self.chosen_commits());
        let (&[newest, oldest], [new, old]) = (rows.as_slice(), commits.as_slice()) else {
            return;
        };
        let (base, target) = (old.id.clone(), new.id.clone());
        let label = |row| self.row_label(row).unwrap_or_default();
        let (base_label, target_label) = (label(oldest), label(newest));
        self.compare_commits(base, base_label, target, target_label, cx);
    }
}

/// How many commits are selected, their list, what can be done, then what they change together.
pub(super) fn render(
    view: &RepoView,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let rows = Rc::new(view.chosen_rows());
    let title: SharedString = t!("selection.title", count = rows.len()).into();
    let muted = cx.theme().muted_foreground;
    let row_height = px(skin(cx).file_row * view.zoom());
    let height = row_height * rows.len().min(LISTED) as f32;
    let sizes = Rc::new(vec![size(px(1.), row_height); rows.len()]);
    let list = v_virtual_list(
        cx.entity(),
        "selection-commits",
        sizes,
        move |view, range, _, cx| range.map(|i| commit_row(view, i, rows[i], cx)).collect(),
    );
    panel
        .child(
            div()
                .id("selection-title")
                .test_support()
                .aria_label(title.clone())
                .flex_none()
                .text_color(muted)
                .child(title),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .h(height)
                .child(scrolling(
                    "selection-scroll",
                    list,
                    &view.chosen_scroll,
                    px(PANEL_PADDING * view.zoom()),
                )),
        )
        .child(actions(view, cx))
        .child(together::render(view, cx))
        .into_any_element()
}

/// What can be done with the commits; an action that cannot says why under its button.
fn actions(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let entries = view.selection_entries().into_iter().take(IN_PANEL);
    let buttons: Vec<AnyElement> = entries
        .enumerate()
        .map(|(i, entry)| {
            let look = match entry.reason {
                Some(_) => Look::Off,
                None => Look::Plain,
            };
            let pick = entry.pick;
            // The title above says how many they are.
            let label = match &pick {
                Pick::CherryPickAll(_) => t!("pick.cherry_pick", name = view.head_name()).into(),
                Pick::RevertAll(_) => t!("selection.revert_these").into(),
                _ => entry.label,
            };
            let act = button(
                ("selection-action", i),
                label,
                look,
                cx,
                move |view, window, cx| view.start_pick(pick.clone(), window, cx),
            );
            let reason = entry.reason.map(|reason| {
                div()
                    .id(("selection-reason", i))
                    .test_support()
                    .aria_label(reason.clone())
                    .px_1()
                    .text_color(muted)
                    .child(reason)
            });
            div().child(act).children(reason).into_any_element()
        })
        .collect();
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .children(buttons)
}

/// SHA and summary of a selected commit, with a button to take it out.
fn commit_row(view: &RepoView, i: usize, row: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let commit = view.snapshot().and_then(|s| s.commits.get(row));
    let Some(commit) = commit else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let summary: SharedString = commit.summary.clone().into();
    let sha = commit.id.short().to_owned();
    let remove = t!("selection.remove", sha = sha);
    div()
        .id(("selected-commit", i))
        .test_support()
        .aria_label(summary.clone())
        .h(zoomed(skin(cx).file_row))
        .w_full()
        .flex()
        .gap_2()
        .items_center()
        .child(div().flex_none().text_xs().text_color(muted).child(sha))
        .child(div().flex_1().min_w_0().truncate().child(summary))
        .child(
            sign_button(("selection-remove", i), Sign::Close, remove, cx)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_row(row, cx))),
        )
        .into_any_element()
}

/// Right-click menu of several commits: only what applies to all of them.
pub(super) fn selection_menu(
    menu: PopupMenu,
    view: &WeakEntity<RepoView>,
    commits: &[&Commit],
    entries: Vec<PickEntry>,
) -> PopupMenu {
    let copy = |label: SharedString, lines: Vec<&str>| {
        let text = lines.join("\n");
        PopupMenuItem::new(label).on_click(move |_, _, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
    };
    let count = commits.len();
    let shas = commits.iter().map(|commit| commit.id.as_str()).collect();
    let summaries = commits.iter().map(|commit| &*commit.summary).collect();
    let copy_shas = copy(t!("selection.copy_shas", count = count).into(), shas);
    let copy_summaries = t!("selection.copy_summaries", count = count);
    let menu = menu
        .item(copy_shas)
        .item(copy(copy_summaries.into(), summaries));
    let menu = pick_menu(menu, entries, view);
    let merge = commits.iter().any(|commit| commit.parents.len() > 1);
    let menu = menu.separator().item(commit_export(view, merge));
    if count != 2 {
        return menu;
    }
    let view = view.clone();
    menu.separator()
        .item(
            PopupMenuItem::new(t!("selection.compare")).on_click(move |_, _, cx: &mut App| {
                let _ = view.update(cx, |view, cx| view.compare_chosen(cx));
            }),
        )
}
