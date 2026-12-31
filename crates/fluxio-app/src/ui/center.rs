//! What stands in the middle of a repository: the commit list, or what takes its place.

use gpui_kit::{Context, Window};

use super::actions::CloseOverlay;
use super::blame_view::OpenBlame;
use super::conflict_editor::OpenConflict;
use super::conflict_list::OpenList;
use super::file_editor::{OpenEdit, Then};
use super::rebase_plan::OpenPlan;
use super::repo_view::{OpenDiff, RepoView};

/// The commit list, the plan of a rebase or the files in conflict, and the file open over it: there
/// is one at most.
#[derive(Default)]
pub(super) struct Center {
    plan: Option<OpenPlan>,
    /// Every file in conflict: it shows again once the one opened from it is closed.
    conflicts: Option<OpenList>,
    file: Option<OpenFile>,
    /// The file being edited, alone or with its diff.
    edit: Option<OpenEdit>,
}

enum OpenFile {
    Diff(OpenDiff),
    /// A blame, and the diff it was opened from: it shows again once the blame is closed.
    Blame(OpenBlame, Option<OpenDiff>),
    /// A file in conflict being resolved.
    Conflict(Box<OpenConflict>),
}

/// What the middle shows.
pub(super) enum Shown<'a> {
    List,
    Plan(&'a OpenPlan),
    Diff,
    Blame,
    Conflict,
    Conflicts,
    Edit,
}

impl Center {
    pub fn shown(&self) -> Shown<'_> {
        if self.edit.as_ref().is_some_and(|edit| edit.shown) {
            return Shown::Edit;
        }
        match (&self.file, &self.plan) {
            (Some(OpenFile::Diff(_)), _) => Shown::Diff,
            (Some(OpenFile::Blame(..)), _) => Shown::Blame,
            (Some(OpenFile::Conflict(_)), _) => Shown::Conflict,
            (None, _) if self.conflicts.is_some() => Shown::Conflicts,
            (None, Some(plan)) => Shown::Plan(plan),
            (None, None) => Shown::List,
        }
    }

    /// Whether a file, or the files in conflict, cover the commit list or the plan.
    pub fn is_covered(&self) -> bool {
        self.file.is_some() || self.edit.is_some() || self.conflicts.is_some()
    }

    pub fn conflicts(&self) -> Option<&OpenList> {
        self.conflicts.as_ref()
    }

    pub fn conflicts_mut(&mut self) -> Option<&mut OpenList> {
        self.conflicts.as_mut()
    }

    /// Shows the files in conflict, in place of the open file.
    pub fn show_conflicts(&mut self, list: OpenList) {
        self.edit = None;
        self.file = None;
        self.conflicts = Some(list);
    }

    /// Closes the files in conflict; says whether they were open.
    pub fn close_conflicts(&mut self) -> bool {
        self.conflicts.take().is_some()
    }

    pub fn plan(&self) -> Option<&OpenPlan> {
        self.plan.as_ref()
    }

    pub fn plan_mut(&mut self) -> Option<&mut OpenPlan> {
        self.plan.as_mut()
    }

    /// The open diff, also when a blame covers it.
    pub fn diff(&self) -> Option<&OpenDiff> {
        match self.file.as_ref()? {
            OpenFile::Diff(diff) => Some(diff),
            OpenFile::Blame(_, under) => under.as_ref(),
            OpenFile::Conflict(_) => None,
        }
    }

    pub fn diff_mut(&mut self) -> Option<&mut OpenDiff> {
        match self.file.as_mut()? {
            OpenFile::Diff(diff) => Some(diff),
            OpenFile::Blame(_, under) => under.as_mut(),
            OpenFile::Conflict(_) => None,
        }
    }

    pub fn blame(&self) -> Option<&OpenBlame> {
        match self.file.as_ref()? {
            OpenFile::Blame(blame, _) => Some(blame),
            OpenFile::Diff(_) | OpenFile::Conflict(_) => None,
        }
    }

    pub fn blame_mut(&mut self) -> Option<&mut OpenBlame> {
        match self.file.as_mut()? {
            OpenFile::Blame(blame, _) => Some(blame),
            OpenFile::Diff(_) | OpenFile::Conflict(_) => None,
        }
    }

    pub fn conflict(&self) -> Option<&OpenConflict> {
        match self.file.as_ref()? {
            OpenFile::Conflict(conflict) => Some(conflict),
            OpenFile::Diff(_) | OpenFile::Blame(..) => None,
        }
    }

    pub fn conflict_mut(&mut self) -> Option<&mut OpenConflict> {
        match self.file.as_mut()? {
            OpenFile::Conflict(conflict) => Some(conflict),
            OpenFile::Diff(_) | OpenFile::Blame(..) => None,
        }
    }

    pub fn edit(&self) -> Option<&OpenEdit> {
        self.edit.as_ref()
    }

    pub fn edit_mut(&mut self) -> Option<&mut OpenEdit> {
        self.edit.as_mut()
    }

    /// Shows a file being edited over its diff, if it is open.
    pub fn show_edit(&mut self, edit: OpenEdit) {
        self.edit = Some(edit);
    }

    /// Closes the diff behind the editor.
    pub fn close_diff_only(&mut self) {
        self.file = None;
    }

    pub fn show_plan(&mut self, plan: OpenPlan) {
        self.edit = None;
        self.file = None;
        self.conflicts = None;
        self.plan = Some(plan);
    }

    /// Shows a diff; the text typed in the same file stays behind it.
    pub fn show_diff(&mut self, diff: OpenDiff) {
        let edit = self.edit.take();
        self.edit = edit.filter(|edit| diff.may_hide(&edit.path));
        if let Some(edit) = &mut self.edit {
            edit.shown = false;
        }
        self.file = Some(OpenFile::Diff(diff));
    }

    /// Shows a blame over the open diff, if there is one.
    pub fn show_blame(&mut self, blame: OpenBlame) {
        let under = self.take_diff();
        self.edit = None;
        self.file = Some(OpenFile::Blame(blame, under));
    }

    pub fn show_conflict(&mut self, conflict: OpenConflict) {
        self.edit = None;
        self.file = Some(OpenFile::Conflict(Box::new(conflict)));
    }

    pub fn close_plan(&mut self) {
        self.plan = None;
    }

    /// Closes the open file; says whether there was one.
    pub fn close_file(&mut self) -> bool {
        let edit = self.edit.take();
        self.file.take().is_some() || edit.is_some()
    }

    /// Closes the blame, back to the diff under it; says whether there was one.
    pub fn close_blame(&mut self) -> bool {
        let open = self.blame().is_some();
        if open {
            self.file = self.take_diff().map(OpenFile::Diff);
        }
        open
    }

    /// Drops the diff under a blame, so that closing the blame shows the graph.
    pub fn forget_diff(&mut self) {
        if let Some(OpenFile::Blame(_, under)) = &mut self.file {
            *under = None;
        }
    }

    /// Takes the open file out, and keeps its diff.
    fn take_diff(&mut self) -> Option<OpenDiff> {
        match self.file.take()? {
            OpenFile::Diff(diff) => Some(diff),
            OpenFile::Blame(_, under) => under,
            OpenFile::Conflict(_) => None,
        }
    }
}

impl RepoView {
    /// Closes the file that covers the graph; `false` while a plan, or a conflict not saved, keeps
    /// its place.
    pub(super) fn free_graph(&mut self, cx: &mut Context<Self>) -> bool {
        let is_free = self.center.plan().is_none() && self.leave_file(cx);
        if is_free {
            self.close_conflict_list(cx);
        }
        is_free
    }

    /// Closes the open file; `false` while a text not saved keeps its place.
    pub(super) fn leave_file(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.may_leave_file(None, cx) {
            return false;
        }
        self.close_file(cx);
        true
    }

    /// Whether nothing would be lost by closing the open file; `then` goes on once the user, asked
    /// about a text being edited, has chosen.
    pub(super) fn may_leave_file(&mut self, then: Option<Then>, cx: &mut Context<Self>) -> bool {
        self.may_leave_conflict(cx) && self.may_leave_edit(then, cx)
    }

    pub(super) fn close_file(&mut self, cx: &mut Context<Self>) {
        if self.center.close_file() {
            self.code_selection.clear();
            self.refocus = true;
            cx.notify();
        }
    }

    /// Closes the diff, and the blame opened over it; a conflict stays, and a text being edited.
    pub fn close_diff(&mut self, cx: &mut Context<Self>) {
        let is_unsaved = self.edit_unsaved();
        if let Some(edit) = self.center.edit_mut().filter(|e| e.shown || is_unsaved) {
            edit.shown = true;
            self.center.close_diff_only();
            cx.notify();
        } else if self.center.conflict().is_none() {
            self.close_file(cx);
        }
    }

    /// Closes the blame, back to the diff it was opened from.
    pub fn close_blame(&mut self, cx: &mut Context<Self>) {
        if self.center.close_blame() {
            self.mark_diff_again(cx);
            self.code_selection.clear();
            self.refocus = true;
            cx.notify();
        }
    }

    pub fn close_conflict(&mut self, cx: &mut Context<Self>) {
        if self.center.conflict().is_some() {
            self.close_file(cx);
        }
    }

    pub fn close_plan(&mut self, cx: &mut Context<Self>) {
        self.center.close_plan();
        self.refocus = true;
        cx.notify();
    }

    /// Gives the keyboard to what stands in the middle.
    pub(super) fn focus_center(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_editor(window, cx) {
            return;
        }
        let focus = match self.center.shown() {
            Shown::List => &self.list_focus,
            Shown::Plan(plan) => &plan.focus,
            Shown::Diff | Shown::Blame | Shown::Conflict | Shown::Conflicts | Shown::Edit => {
                &self.diff_focus
            }
        };
        focus.focus(window, cx);
    }

    /// Closes one thing at a time: what git or Fluxio asks, what stands in the middle, then the
    /// panels.
    pub(super) fn on_close_overlay(
        &mut self,
        _: &CloseOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.stop_active_drag(window) {
            return;
        }
        if let Some(card) = &self.ask {
            return card.update(cx, |card, _| card.cancel());
        }
        if self.prompt.is_some() {
            return self.close_prompt(cx);
        }
        if let Some(hooks) = &self.hooks {
            return hooks.close(cx);
        }
        if self.file_search.is_some() {
            return self.close_file_search(cx);
        }
        match self.center.shown() {
            Shown::Conflict | Shown::Edit => {
                self.leave_file(cx);
            }
            Shown::Diff | Shown::Blame if !self.code_selection.is_empty() => {
                self.clear_code_selection(cx)
            }
            Shown::Blame => self.close_blame(cx),
            Shown::Diff if !self.line_selection.is_empty() => self.clear_line_selection(cx),
            Shown::Diff => {
                self.leave_file(cx);
            }
            Shown::Conflicts => self.leave_conflict_list(cx),
            Shown::Plan(_) => self.close_plan(cx),
            Shown::List if self.search.is_some() => self.close_search(cx),
            Shown::List => self.close_panel(cx),
        }
    }

    /// Closes what the side panel shows besides a commit, or the last message.
    fn close_panel(&mut self, cx: &mut Context<Self>) {
        if self.has_several_branches() {
            self.leave_branches(cx);
        } else if self.history.is_some() {
            self.close_history(cx);
        } else if self.reflog.is_some() {
            self.close_reflog(cx);
        } else if self.comparison.is_some() {
            self.close_comparison(cx);
        } else if self.has_several() {
            self.leave_selection(cx);
        } else if self.has_several_files() {
            self.leave_files(cx);
        } else {
            self.close_last_notification(cx);
        }
    }
}
