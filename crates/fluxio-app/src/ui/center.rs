//! What stands in the middle of a repository: the commit list, or what takes its place.

use gpui_kit::{Context, Window};

use super::actions::CloseOverlay;
use super::blame_view::OpenBlame;
use super::conflict_editor::OpenConflict;
use super::rebase_plan::OpenPlan;
use super::repo_view::{OpenDiff, RepoView};

/// The commit list or the plan of a rebase, and the file open over it: there is one at most.
#[derive(Default)]
pub(super) struct Center {
    plan: Option<OpenPlan>,
    file: Option<OpenFile>,
}

enum OpenFile {
    Diff(OpenDiff),
    /// A blame, and the diff it was opened from: it shows again once the blame is closed.
    Blame(OpenBlame, Option<OpenDiff>),
    /// A file in conflict being resolved.
    Conflict(OpenConflict),
}

/// What the middle shows.
pub(super) enum Shown<'a> {
    List,
    Plan(&'a OpenPlan),
    Diff,
    Blame,
    Conflict,
}

impl Center {
    pub fn shown(&self) -> Shown<'_> {
        match (&self.file, &self.plan) {
            (Some(OpenFile::Diff(_)), _) => Shown::Diff,
            (Some(OpenFile::Blame(..)), _) => Shown::Blame,
            (Some(OpenFile::Conflict(_)), _) => Shown::Conflict,
            (None, Some(plan)) => Shown::Plan(plan),
            (None, None) => Shown::List,
        }
    }

    /// Whether a file covers the list or the plan.
    pub fn has_file(&self) -> bool {
        self.file.is_some()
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

    pub fn show_plan(&mut self, plan: OpenPlan) {
        self.file = None;
        self.plan = Some(plan);
    }

    pub fn show_diff(&mut self, diff: OpenDiff) {
        self.file = Some(OpenFile::Diff(diff));
    }

    /// Shows a blame over the open diff, if there is one.
    pub fn show_blame(&mut self, blame: OpenBlame) {
        let under = self.take_diff();
        self.file = Some(OpenFile::Blame(blame, under));
    }

    pub fn show_conflict(&mut self, conflict: OpenConflict) {
        self.file = Some(OpenFile::Conflict(conflict));
    }

    pub fn close_plan(&mut self) {
        self.plan = None;
    }

    /// Closes the open file; says whether there was one.
    pub fn close_file(&mut self) -> bool {
        self.file.take().is_some()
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
        self.center.plan().is_none() && self.leave_file(cx)
    }

    /// Closes the open file; `false` while a conflict not saved keeps its place.
    pub(super) fn leave_file(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.may_leave_conflict(cx) {
            return false;
        }
        self.close_file(cx);
        true
    }

    fn close_file(&mut self, cx: &mut Context<Self>) {
        if self.center.close_file() {
            self.code_selection.clear();
            self.refocus = true;
            cx.notify();
        }
    }

    /// Closes the diff, and the blame opened over it; a conflict stays.
    pub fn close_diff(&mut self, cx: &mut Context<Self>) {
        if self.center.conflict().is_none() {
            self.close_file(cx);
        }
    }

    /// Closes the blame, back to the diff it was opened from.
    pub fn close_blame(&mut self, cx: &mut Context<Self>) {
        if self.center.close_blame() {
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
        let focus = match self.center.shown() {
            Shown::List => &self.list_focus,
            Shown::Plan(plan) => &plan.focus,
            Shown::Diff | Shown::Blame | Shown::Conflict => &self.diff_focus,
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
        match self.center.shown() {
            Shown::Conflict => {
                self.leave_file(cx);
            }
            Shown::Diff | Shown::Blame if !self.code_selection.is_empty() => {
                self.clear_code_selection(cx)
            }
            Shown::Blame => self.close_blame(cx),
            Shown::Diff if !self.line_selection.is_empty() => self.clear_line_selection(cx),
            Shown::Diff => self.close_diff(cx),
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
