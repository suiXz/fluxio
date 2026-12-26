//! The branch under the pointer: its commits stay bright in the graph, the other ones fade.
//! The branch kept in the first column of the graph.

use std::time::Duration;

use fluxio_core::GitRef;
use gpui_kit::{App, Context, Task, WeakEntity, prelude::*};

use super::commit_list::DIMMED;
use super::ref_commands::is_branch;
use super::repo_view::RepoView;
use crate::model::snapshot::BranchLine;
use crate::settings::Settings;

/// How long the pointer rests on a branch before the others fade: passing by changes nothing.
pub const HOVER_DELAY: Duration = Duration::from_millis(300);
/// What is left of the commits of the other branches.
pub(super) const FADED: f32 = 0.28;

/// The branch the pointer is on.
#[derive(Default)]
pub(super) struct BranchHover {
    /// Its full name, from the moment the pointer is on it.
    on: Option<String>,
    /// Its line, once the pointer has rested on it.
    line: Option<BranchLine>,
    _wait: Option<Task<()>>,
}

/// Lets a row or a label that stands for a branch bring out its commits.
pub(super) fn hoverable<E>(row: E, git_ref: &GitRef, view: WeakEntity<RepoView>) -> E
where
    E: StatefulInteractiveElement,
{
    if !is_branch(git_ref) {
        return row;
    }
    let git_ref = git_ref.clone();
    row.on_hover(move |hovered, _, cx: &mut App| {
        let _ = view.update(cx, |view, cx| match hovered {
            true => view.hover_branch(&git_ref, cx),
            false => view.leave_branch(&git_ref.full_name, cx),
        });
    })
}

impl RepoView {
    fn hover_branch(&mut self, git_ref: &GitRef, cx: &mut Context<Self>) {
        // While a branch is dragged, the labels say where it can go.
        if cx.has_active_drag() {
            return;
        }
        let tip = git_ref.target.clone();
        let wait = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_DELAY).await;
            let _ = this.update(cx, |view, cx| {
                if Settings::load(view.settings_dir()).hover_dims_nothing {
                    return;
                }
                view.hover.line = view.snapshot().and_then(|s| s.branch_line(&tip));
                cx.notify();
            });
        });
        self.stop_hover(cx);
        self.hover.on = Some(git_ref.full_name.clone());
        self.hover._wait = Some(wait);
    }

    /// The pointer may already be on another branch: only its own is left.
    fn leave_branch(&mut self, full_name: &str, cx: &mut Context<Self>) {
        if self.hover.on.as_deref() == Some(full_name) {
            self.stop_hover(cx);
        }
    }

    /// Every commit is bright again.
    pub(super) fn stop_hover(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.hover).line.is_some() {
            cx.notify();
        }
    }

    /// The line brought out in the graph.
    pub(super) fn bright_line(&self) -> Option<&BranchLine> {
        self.hover.line.as_ref()
    }

    /// Whether the branch under the pointer leaves this commit out.
    pub fn is_faded(&self, row: usize) -> bool {
        let line = self.bright_line();
        line.is_some_and(|line| !line.rows.contains(&row))
    }

    /// Whether the uncommitted changes fade: they go with the branch checked out.
    pub fn is_working_faded(&self) -> bool {
        let head = self.snapshot().and_then(|s| s.head_row());
        let line = self.bright_line();
        line.is_some_and(|line| line.rows.first() != head.as_ref())
    }

    /// How much of a row is left, when another branch is brought out or a search left it out.
    pub(super) fn row_opacity(&self, row: usize) -> Option<f32> {
        if self.is_faded(row) {
            return Some(FADED);
        }
        let left_out = !self.is_chosen(row)
            && self
                .search()
                .is_some_and(|search| search.is_active() && !search.is_match(row));
        left_out.then_some(DIMMED)
    }

    pub(super) fn working_opacity(&self) -> Option<f32> {
        self.is_working_faded().then_some(FADED)
    }

    pub(super) fn is_pinned(&self, git_ref: &GitRef) -> bool {
        self.pinned.as_ref() == Some(&git_ref.full_name)
    }

    /// Keeps this branch, by its full name, in the first column of the graph, or none.
    pub fn pin(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        self.keep_pinned(branch, cx);
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        // The rows keep their order: only the lanes move.
        let snapshot = snapshot
            .as_ref()
            .clone()
            .with_pinned(self.pinned.as_deref());
        self.set_snapshot(snapshot);
        self.stop_hover(cx);
        cx.notify();
    }

    pub(super) fn keep_pinned(&mut self, branch: Option<String>, cx: &mut App) {
        if branch == self.pinned {
            return;
        }
        self.pinned = branch.clone();
        let path = self.path().to_path_buf();
        self.change_settings(|settings| settings.pin_branch(&path, branch), cx);
    }
}
