//! Every file in conflict, in place of the commit list: a side for whole files, one or several at
//! once, and the way back for the resolved ones.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

use fluxio_core::{ChangeArea, CommitId, Conflicts, SideLabel};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::external_tools::has_conflict_marks;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, FontWeight, SharedString, Task, TestSupportExt, Window,
    div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, button, button_with};
use super::conflict_editor::{operation_text, side_title};
use super::conflict_sides::short_name;
use super::file_editor::Then;
use super::repo_view::RepoView;
use super::signs::{Sign, sign_button};
use super::theme::{selection, skin};
use super::working::{files_label, small_button};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_read_error;
use crate::model::conflict_list::{Change, ConflictList, Row, RowState, index_of, stage_of};
use crate::model::merge_result::Side;

/// Width of what each side did, and of the last button of a row.
const SIDE: f32 = 176.;

/// The files in conflict, read again each time the repository changes.
#[derive(Default)]
pub(super) struct OpenList {
    list: ConflictList,
    left: SideLabel,
    right: SideLabel,
    left_is_ours: bool,
    /// What was last read of each file on the disk.
    seen: Vec<(String, OnDisk)>,
    /// The files, and what they held, when the user was told that taking a side replaces them.
    overwrite_asked: Option<Vec<(String, OnDisk)>>,
    error: Option<String>,
    is_read: bool,
    _load: Option<Task<()>>,
}

/// A file on the disk, without keeping its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OnDisk {
    content: Option<u64>,
    has_marks: bool,
}

impl OnDisk {
    fn read(root: &Path, path: &str) -> Self {
        let bytes = std::fs::read(root.join(path)).ok();
        let content = bytes.as_ref().map(|bytes| {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            hasher.finish()
        });
        Self {
            content,
            has_marks: bytes.is_none_or(|bytes| has_conflict_marks(&bytes)),
        }
    }
}

/// What a reading brings.
struct Read {
    left: SideLabel,
    right: SideLabel,
    left_is_ours: bool,
    rows: Vec<Row>,
    seen: Vec<(String, OnDisk)>,
}

impl RepoView {
    /// The files listed, in order, with what is left to do in each.
    pub fn conflict_rows(&self) -> Vec<Row> {
        let open = self.center.conflicts();
        open.map_or_else(Vec::new, |open| open.list.rows().to_vec())
    }

    /// Whether the simple conflicts of this file are resolved as soon as it opens.
    pub(super) fn is_prepared(&self, path: &str) -> bool {
        let open = self.center.conflicts();
        open.is_some_and(|open| open.list.is_prepared(path))
    }

    /// Shows every file in conflict, once the open one may be left.
    pub fn show_conflict_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then: Then = Box::new(|view, window, cx| view.show_conflict_list(window, cx));
        if !self.may_leave_file(Some(then), cx) {
            return;
        }
        self.code_selection.clear();
        match self.center.conflicts().is_some() {
            true => self.close_file(cx),
            false => self.center.show_conflicts(OpenList::default()),
        }
        self.read_conflict_list(cx);
        self.diff_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_conflict_list(&mut self, cx: &mut Context<Self>) {
        if self.center.close_conflicts() {
            self.refocus = true;
            cx.notify();
        }
    }

    /// Leaves the chosen files first, then the list.
    pub(super) fn leave_conflict_list(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.center.conflicts_mut()
            && !open.list.chosen().is_empty()
        {
            open.list.choose_none();
            return cx.notify();
        }
        self.close_conflict_list(cx);
    }

    /// Reads the open list again; it closes once the operation is over.
    pub(super) fn read_conflict_list(&mut self, cx: &mut Context<Self>) {
        if self.center.conflicts().is_none() {
            return;
        }
        let conflicts = self.reading(|reader| reader.conflicts(), cx);
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        let modules = self.snapshot().map_or_else(Vec::new, |snapshot| {
            let modules = snapshot.submodules.iter();
            modules.map(|module| module.path.clone()).collect()
        });
        let load = cx.spawn(async move |this, cx| {
            let git = git.await;
            let conflicts = match conflicts.await {
                Ok(conflicts) => conflicts,
                Err(err) => {
                    let _ = this.update(cx, |view, cx| {
                        if let Some(open) = view.center.conflicts_mut() {
                            open.error = Some(explain_read_error(&err));
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let read = cx.background_spawn(async move {
                let git = git.map(|(program, env)| Git {
                    program: program.path,
                    env,
                    root: root.clone(),
                });
                read_rows(conflicts, git.as_ref(), &root, &modules)
            });
            let read = read.await;
            let _ = this.update(cx, |view, cx| view.show_rows(read, cx));
        });
        if let Some(open) = self.center.conflicts_mut() {
            open._load = Some(load);
        }
    }

    fn show_rows(&mut self, read: Read, cx: &mut Context<Self>) {
        let is_over = read.rows.iter().all(Row::is_resolved) && self.operation().is_none();
        // Git tells of the resolved files even once they are committed.
        if is_over || read.rows.is_empty() {
            return self.close_conflict_list(cx);
        }
        let right = self.named_right(read.right);
        if let Some(open) = self.center.conflicts_mut() {
            open.list.read_again(read.rows);
            (open.left, open.right) = (read.left, right);
            (open.left_is_ours, open.seen) = (read.left_is_ours, read.seen);
            (open.error, open.is_read) = (None, true);
        }
        cx.notify();
    }

    /// Resolves whole files with what a side made of them: its version, or their deletion.
    fn take_files(&mut self, paths: Vec<String>, side: Side, cx: &mut Context<Self>) {
        if self.is_acting() {
            return self.say_busy(cx);
        }
        if !self.may_replace(&paths, cx) {
            return;
        }
        let Some(open) = self.center.conflicts_mut() else {
            return;
        };
        let rows = open.list.left().filter(|row| paths.contains(&row.path));
        let (mut keep, mut delete, mut module) = (Vec::new(), Vec::new(), None);
        for row in rows {
            let commit = row.commits.as_ref();
            match commit.and_then(|commits| commits[index_of(side)].clone()) {
                _ if row.is_deleted_by(side) => delete.push(row.path.clone()),
                // Git has no file to check out.
                Some(commit) => module = Some((row.path.clone(), commit)),
                None => keep.push(row.path.clone()),
            }
        }
        let stage = stage_of(side, open.left_is_ours);
        open.list.choose_none();
        open.overwrite_asked = None;
        let action = match module {
            Some((path, commit)) => GitAction::ResolveSubmodule {
                path,
                commit: CommitId::new(commit),
            },
            None if keep.is_empty() && delete.is_empty() => return,
            None => GitAction::ResolveWhole {
                stage,
                keep,
                delete,
            },
        };
        self.run_action(action, cx);
    }

    /// Says once that some of these files were worked on elsewhere: the same gesture goes on.
    fn may_replace(&mut self, paths: &[String], cx: &mut Context<Self>) -> bool {
        let root = self.path().to_path_buf();
        let Some(open) = self.center.conflicts_mut() else {
            return false;
        };
        let mut touched = Vec::new();
        let mut has_changed = false;
        for row in open.list.left().filter(|row| paths.contains(&row.path)) {
            let now = OnDisk::read(&root, &row.path);
            let seen = open.seen.iter().find(|(path, _)| *path == row.path);
            let changed = seen.is_some_and(|(_, seen)| *seen != now);
            let is_text = matches!(row.state, RowState::Text { .. });
            if changed || is_text && !now.has_marks {
                has_changed |= changed;
                touched.push((row.path.clone(), now));
            }
        }
        if touched.is_empty() || open.overwrite_asked.as_ref() == Some(&touched) {
            return true;
        }
        let title = match touched.as_slice() {
            [(path, _)] if has_changed => t!("conflict.changed_on_disk.title", path = path),
            [(path, _)] => t!("conflict.edited_outside.title", path = path),
            _ => t!("conflict.list.touched", files = files_label(touched.len())),
        };
        let title = title.into_owned();
        open.overwrite_asked = Some(touched);
        self.show_failure(title, t!("conflict.list.replace").into_owned(), cx);
        false
    }

    /// Puts resolved files back in conflict; `false` while it only warns that the result the user
    /// made goes away.
    pub(super) fn put_back_in_conflict(
        &mut self,
        paths: Vec<String>,
        is_own: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_acting() {
            self.say_busy(cx);
            return false;
        }
        let unstaged = self.working.files(ChangeArea::Unstaged);
        let edited = |path: &&String| unstaged.iter().any(|file| file.path == **path);
        let lost = match is_own {
            true => paths.first(),
            false => paths.iter().find(edited),
        };
        if let Some(path) = lost.filter(|path| self.unresolve_asked.as_ref() != Some(*path)) {
            let title = t!("conflict.unresolve_ask.title", path = path).into_owned();
            self.unresolve_asked = Some(path.clone());
            self.show_failure(title, t!("conflict.unresolve_ask.text").into_owned(), cx);
            return false;
        }
        self.unresolve_asked = None;
        self.run_action(GitAction::Unresolve { paths }, cx);
        true
    }

    /// Says that the file saved from the editor is resolved, with the way back.
    pub(super) fn tell_conflict_saved(&mut self, action: &GitAction, cx: &mut Context<Self>) {
        let GitAction::Stage { paths } = action else {
            return;
        };
        let saved = self.saving_conflict.take();
        let Some(path) = saved.filter(|path| paths.as_slice() == [path.as_str()]) else {
            return;
        };
        let title = t!("outside.resolved.title", path = path).into_owned();
        self.announce(title, t!("conflict.saved").into_owned(), cx);
        self.offer_unresolve_on_last(vec![path], true);
    }

    fn click_conflict(
        &mut self,
        path: &str,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.center.conflicts_mut() else {
            return;
        };
        let keys = event.modifiers();
        if keys.secondary(cx) {
            open.list.toggle(path);
        } else if keys.shift {
            open.list.extend_to(path);
        } else if event.click_count() == 2 {
            return self.open_conflict(path.to_owned(), window, cx);
        } else {
            open.list.choose(path);
        }
        cx.notify();
    }

    fn take_chosen_conflicts(&mut self, side: Side, cx: &mut Context<Self>) {
        let chosen = self.center.conflicts().map(|open| open.list.chosen());
        let paths = chosen.into_iter().flatten().map(|row| row.path.clone());
        self.take_files(paths.collect(), side, cx);
    }
}

fn read_rows(conflicts: Conflicts, git: Option<&Git>, root: &Path, modules: &[String]) -> Read {
    let files = conflicts.files.iter();
    let mut rows: Vec<Row> = files
        .map(|file| Row::new(file, modules.contains(&file.path)))
        .collect();
    let paths = rows.iter().map(|row| row.path.clone());
    let seen = paths.map(|path| (path.clone(), OnDisk::read(root, &path)));
    let seen = seen.collect();
    let resolved = git.map_or_else(Vec::new, Git::resolved_conflicts);
    let resolved = resolved.into_iter();
    rows.extend(resolved.map(|file| Row::resolved(file, conflicts.left_is_ours)));
    Read {
        left: conflicts.left,
        right: conflicts.right,
        left_is_ours: conflicts.left_is_ours,
        rows,
        seen,
    }
}

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(open) = view.center.conflicts() else {
        return div().into_any_element();
    };
    let page = div()
        .id("conflict-list")
        .test_support()
        .track_focus(&view.diff_focus)
        .size_full()
        .flex()
        .flex_col()
        .text_sm();
    if let Some(error) = &open.error {
        let text = div().p_4().text_color(cx.theme().danger);
        return page.child(text.child(error.clone())).into_any_element();
    }
    if !open.is_read {
        return page.into_any_element();
    }
    let rows = open.list.rows().iter().enumerate();
    let rows: Vec<_> = rows.map(|(i, row)| row_of(open, i, row, cx)).collect();
    page.child(header(view, open, cx))
        .child(titles(open, cx))
        .child(
            div()
                .id("conflict-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_2()
                .children(rows),
        )
        .children(chosen_bar(open, cx))
        .into_any_element()
}

fn header(view: &RepoView, open: &OpenList, cx: &Context<RepoView>) -> AnyElement {
    let left = match open.list.left().count() {
        0 => t!("conflict.list.none_left"),
        1 => t!("conflict.list.left.one"),
        count => t!("conflict.list.left.other", count = count),
    };
    let details = format!("{} — {left}", operation_text(view, &open.left, &open.right));
    let count = open.list.simple_count();
    let text = match count {
        0 => t!("conflict.simple.none"),
        1 => t!("conflict.simple.one"),
        _ => t!("conflict.simple.other", count = count),
    };
    let look = if count > 0 { Look::Plain } else { Look::Off };
    let wand = button_with(
        Some(Sign::Wand),
        "conflicts-prepare-simple",
        text,
        look,
        cx,
        |view, _, cx| {
            if let Some(open) = view.center.conflicts_mut() {
                open.list.prepare_simple();
                cx.notify();
            }
        },
    );
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .child(
            div()
                .id("conflict-list-title")
                .test_support()
                .aria_label(details.clone())
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("conflict.list.title")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(details),
                ),
        )
        .child(div().text_xs().child(wand))
        .child(
            sign_button("conflict-list-close", Sign::Close, t!("branch.close"), cx)
                .on_click(cx.listener(|view, _, _, cx| view.close_conflict_list(cx))),
        )
        .into_any_element()
}

fn cell() -> Div {
    div().flex_none().w(zoomed(SIDE)).min_w_0().pr_2()
}

/// Who the two columns come from.
fn titles(open: &OpenList, cx: &Context<RepoView>) -> AnyElement {
    let side = |id: &'static str, label: &SideLabel| {
        let title = SharedString::from(side_title(label));
        cell()
            .id(id)
            .test_support()
            .aria_label(title)
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(short_name(label))
    };
    div()
        .flex_none()
        .flex()
        .px_4()
        .pb_1()
        .text_xs()
        .child(
            div()
                .flex_1()
                .text_color(cx.theme().muted_foreground)
                .child(t!("conflict.list.file")),
        )
        .child(side("conflicts-left", &open.left))
        .child(side("conflicts-right", &open.right))
        .child(cell())
        .into_any_element()
}

/// What is left to do in a file, or what became of it.
fn state_text(open: &OpenList, row: &Row) -> String {
    let text = match row.state {
        RowState::Text { conflicts, simple } if open.list.is_prepared(&row.path) => {
            match conflicts - simple {
                0 => t!("conflict.list.to_read"),
                1 => t!("conflict.list.prepared.one", simple = simple),
                left => t!(
                    "conflict.list.prepared.other",
                    count = left,
                    simple = simple
                ),
            }
        }
        RowState::Text { conflicts, simple } => {
            let count = match conflicts {
                1 => t!("conflict.list.count.one"),
                _ => t!("conflict.list.count.other", count = conflicts),
            };
            match simple {
                1 if conflicts == 1 => t!("conflict.list.all_simple.one"),
                _ if simple == conflicts => t!("conflict.list.all_simple.other", count = simple),
                0 => count,
                1 => t!("conflict.list.with_simple.one", conflicts = count),
                _ => t!(
                    "conflict.list.with_simple.other",
                    conflicts = count,
                    count = simple
                ),
            }
        }
        RowState::Whole if row.commits.is_some() => t!("conflict.list.submodule"),
        RowState::Whole => match [Side::Left, Side::Right].map(|side| row.is_deleted_by(side)) {
            [false, false] => t!("conflict.list.whole"),
            _ => t!("conflict.list.deleted_on_one"),
        },
        RowState::Taken(side) => {
            let label = match side {
                Side::Left => &open.left,
                Side::Right => &open.right,
            };
            t!("conflict.list.taken_from", name = short_name(label))
        }
        RowState::Deleted => t!("conflict.deleted"),
        RowState::Own => t!("conflict.list.resolved"),
    };
    text.into_owned()
}

fn row_of(open: &OpenList, index: usize, row: &Row, cx: &Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let is_chosen = open.list.is_chosen(&row.path);
    let state = state_text(open, row);
    let is_ready = row.is_resolved() || is_to_read(open, row);
    let (folder, name) = match row.path.rfind('/') {
        Some(end) => row.path.split_at(end + 1),
        None => ("", row.path.as_str()),
    };
    let label = format!("{} — {state}", row.path);
    let file = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(folder.to_owned()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.to_owned()),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(match is_ready {
                    true => theme.success,
                    false => theme.muted_foreground,
                })
                .children(row.is_resolved().then_some(Sign::Check))
                .child(div().min_w_0().truncate().child(state)),
        );
    let path = row.path.clone();
    div()
        .id(("conflict-row", index))
        .test_support()
        .aria_label(label)
        .aria_selected(is_chosen)
        .flex()
        .items_center()
        .px_2()
        .py_2()
        .rounded(zoomed(skin(cx).row_radius))
        .when(is_chosen, |line| line.bg(selection(cx)))
        .when(!row.is_resolved(), |line| {
            line.on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                view.click_conflict(&path, event, window, cx)
            }))
        })
        .child(file)
        .child(side_cell(open, index, row, Side::Left, cx))
        .child(side_cell(open, index, row, Side::Right, cx))
        .child(
            cell()
                .flex()
                .justify_end()
                .text_xs()
                .child(last_button(open, index, row, cx)),
        )
        .into_any_element()
}

fn is_to_read(open: &OpenList, row: &Row) -> bool {
    let all_simple = match row.state {
        RowState::Text { conflicts, simple } => conflicts == simple,
        _ => false,
    };
    all_simple && open.list.is_prepared(&row.path)
}

/// What a side did to the file, and the button that keeps it.
fn side_cell(
    open: &OpenList,
    index: usize,
    row: &Row,
    side: Side,
    cx: &Context<RepoView>,
) -> AnyElement {
    let Some(changes) = row.changes else {
        return cell().into_any_element();
    };
    let change = changes[index_of(side)];
    let did = match change {
        Change::Added => t!("conflict.list.added"),
        Change::Modified => t!("conflict.list.modified"),
        Change::Deleted => t!("conflict.list.deleted"),
    };
    let (id, name) = match side {
        Side::Left => ("conflicts-take-left", short_name(&open.left)),
        Side::Right => ("conflicts-take-right", short_name(&open.right)),
    };
    let (text, label) = match change {
        Change::Deleted => (
            t!("conflict.list.delete"),
            t!("conflict.list.delete_label", path = row.path, name = name),
        ),
        _ => (
            t!("conflict.list.take"),
            t!("conflict.list.take_label", path = row.path, name = name),
        ),
    };
    let path = row.path.clone();
    cell()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(did)
        .child(small_button(
            (id, index).into(),
            label.into_owned(),
            text.into_owned(),
            cx,
            move |view, _, cx| view.take_files(vec![path.clone()], side, cx),
        ))
        .into_any_element()
}

/// Opens the file, or puts it back in conflict once it is resolved.
fn last_button(open: &OpenList, index: usize, row: &Row, cx: &Context<RepoView>) -> AnyElement {
    let path = row.path.clone();
    if row.is_resolved() {
        let is_own = row.state == RowState::Own;
        return button(
            ("conflicts-unresolve", index),
            t!("conflict.unresolve"),
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.put_back_in_conflict(vec![path.clone()], is_own, cx);
            },
        );
    }
    let (text, look) = match row.state {
        RowState::Text { .. } if is_to_read(open, row) => (t!("conflict.list.read"), Look::Main),
        RowState::Text { .. } => (t!("conflict.list.resolve"), Look::Plain),
        _ => (t!("conflict.list.see"), Look::Plain),
    };
    button(
        ("conflicts-open", index),
        text,
        look,
        cx,
        move |view, window, cx| view.open_conflict(path.clone(), window, cx),
    )
}

/// What can be done with several files at once.
fn chosen_bar(open: &OpenList, cx: &Context<RepoView>) -> Option<AnyElement> {
    let count = open.list.chosen().len();
    if count < 2 {
        return None;
    }
    let label = t!("conflict.list.chosen", count = count);
    let take = |id: &'static str, label: &SideLabel, side| {
        let text = t!("conflict.list.take_from", name = short_name(label));
        button(id, text, Look::Plain, cx, move |view, _, cx| {
            view.take_chosen_conflicts(side, cx)
        })
    };
    Some(
        div()
            .id("conflicts-chosen")
            .test_support()
            .aria_label(label.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .m_3()
            .px_3()
            .py_2()
            .rounded(zoomed(skin(cx).card_radius))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_xs()
            .child(div().flex_1().child(label))
            .child(take("conflicts-take-chosen-left", &open.left, Side::Left))
            .child(take(
                "conflicts-take-chosen-right",
                &open.right,
                Side::Right,
            ))
            .into_any_element(),
    )
}
