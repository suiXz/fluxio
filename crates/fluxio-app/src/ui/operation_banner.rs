//! Says that a merge or a rebase waits for the user, and ends it.

use fluxio_core::{ChangeArea, ChangeStatus, Operation, OperationKind, Stop};
use fluxio_git::actions::GitAction;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, Context, SharedString, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::repo_view::RepoView;
use crate::open_with::{AppKind, current_app, working_file};

impl RepoView {
    pub(super) fn operation(&self) -> Option<Operation> {
        self.snapshot()?.operation.clone()
    }

    /// Files git left for the user to resolve.
    pub(super) fn conflicts(&self) -> Vec<String> {
        let files = self.working.files(ChangeArea::Unstaged).iter();
        let files = files.filter(|file| file.status == ChangeStatus::Conflicted);
        files.map(|file| file.path.clone()).collect()
    }

    pub fn abort_operation(&mut self, cx: &mut Context<Self>) {
        if let Some(operation) = self.operation() {
            self.run_action(GitAction::Abort(operation.kind), cx);
        }
    }

    pub fn continue_operation(&mut self, cx: &mut Context<Self>) {
        if let Some(operation) = self.operation() {
            self.run_action(GitAction::Continue(operation.kind), cx);
        }
    }

    pub fn skip_commit(&mut self, cx: &mut Context<Self>) {
        if let Some(operation) = self.operation() {
            self.run_action(GitAction::SkipCommit(operation.kind), cx);
        }
    }

    pub fn keep_empty_commit(&mut self, cx: &mut Context<Self>) {
        self.run_action(GitAction::KeepEmpty, cx);
    }

    /// A cherry-pick whose changes are already here: nothing is left to commit.
    pub(super) fn is_empty_pick(&self, operation: &Operation, conflicts: usize) -> bool {
        let staged = self.working.files(ChangeArea::Staged).is_empty();
        operation.kind == OperationKind::CherryPick && conflicts == 0 && staged
    }

    /// Opens every file in conflict in the editor chosen in Settings.
    fn open_conflicts(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = current_app(AppKind::Editor, cx) else {
            return;
        };
        for path in self.conflicts() {
            if let Some(file) = working_file(self.path(), &path) {
                editor.open(&file, cx);
            }
        }
    }
}

/// What git stopped in, and at which commit.
pub(super) fn operation_title(operation: &Operation) -> String {
    let sha = operation.commit.as_ref().map_or("", |id| id.short());
    match (operation.kind, operation.step) {
        (OperationKind::Merge, _) => t!("operation.merge.title"),
        (OperationKind::Rebase, Some((step, total))) => {
            t!("operation.rebase.step", step = step, total = total)
        }
        (OperationKind::Rebase, None) => t!("operation.rebase.title"),
        (OperationKind::CherryPick, _) => t!("operation.cherry_pick.title", sha = sha),
        (OperationKind::Revert, _) => t!("operation.revert.title", sha = sha),
    }
    .into_owned()
}

/// Whether the commit can be left out; an edit stop would lose the changes made to it.
pub(super) fn can_skip(operation: &Operation, conflicts: usize) -> bool {
    let editing = matches!(operation.stopped, Some(Stop::Edit(_))) && conflicts == 0;
    let kinds = [OperationKind::Rebase, OperationKind::CherryPick];
    !editing && kinds.contains(&operation.kind)
}

/// Where the operation is, then what is left to do.
fn summary(operation: &Operation, conflicts: usize, empty: bool) -> String {
    let what = operation_title(operation);
    let state = match conflicts {
        _ if empty => t!("operation.empty"),
        0 => t!("operation.resolved"),
        1 => t!("operation.conflicts.one", count = conflicts),
        _ => t!("operation.conflicts.other", count = conflicts),
    };
    t!("operation.summary", what = what, state = state).into_owned()
}

/// A rebase stopped on an `edit`: which commit, and what Continue does with the staged files.
fn edit_stop(view: &RepoView, operation: &Operation) -> Option<(String, String)> {
    let Some(Stop::Edit(id)) = &operation.stopped else {
        return None;
    };
    let title = view.commit_title(id).unwrap_or_default();
    let (step, total) = operation.step.unwrap_or((0, 0));
    let text = t!(
        "operation.rebase.edit",
        sha = id.short(),
        title = title,
        step = step,
        total = total
    );
    let note = t!("operation.rebase.edit_note", sha = id.short());
    Some((text.into_owned(), note.into_owned()))
}

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let operation = view.operation()?;
    let conflicts = view.conflicts().len();
    let empty = view.is_empty_pick(&operation, conflicts);
    let stop = edit_stop(view, &operation).filter(|_| conflicts == 0);
    let text = SharedString::from(match &stop {
        Some((text, _)) => text.clone(),
        None => summary(&operation, conflicts, empty),
    });
    let note = stop.map(|(_, note)| {
        div()
            .id("operation-note")
            .test_support()
            .aria_label(note.clone())
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(note)
    });
    let theme = cx.theme();
    let warning = theme.warning;
    let usable = !view.is_acting();
    let look = |usable: bool, look: Look| if usable { look } else { Look::Off };
    let editor = current_app(AppKind::Editor, cx).filter(|_| conflicts > 0);
    let open = editor.map(|editor| {
        let text = t!("operation.open", name = editor.name);
        button("operation-open", text, Look::Plain, cx, |view, _, cx| {
            view.open_conflicts(cx)
        })
    });
    let resolve = (conflicts > 0).then(|| {
        let text = t!("conflict.resolve");
        button(
            "operation-resolve",
            text,
            look(usable, Look::Main),
            cx,
            |view, window, cx| view.resolve_first(window, cx),
        )
    });
    let skips = can_skip(&operation, conflicts);
    let keep = empty.then(|| {
        let text = t!("operation.keep_empty");
        button(
            "operation-keep-empty",
            text,
            look(usable, Look::Plain),
            cx,
            |view, _, cx| view.keep_empty_commit(cx),
        )
    });
    let skip = skips.then(|| {
        let text = t!("operation.skip");
        button(
            "operation-skip",
            text,
            look(usable, Look::Plain),
            cx,
            |view, _, cx| view.skip_commit(cx),
        )
    });
    let abort = button(
        "operation-abort",
        t!("operation.abort"),
        look(usable, Look::Plain),
        cx,
        |view, _, cx| view.abort_operation(cx),
    );
    let go_on = button(
        "operation-continue",
        t!("operation.continue"),
        look(usable && conflicts == 0, Look::Main),
        cx,
        |view, _, cx| view.continue_operation(cx),
    );
    let go_on = (!empty).then_some(go_on);
    Some(
        div()
            .id("operation")
            .test_support()
            .flex_none()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .bg(warning.opacity(0.12))
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("operation-text")
                            .test_support()
                            .aria_label(text.clone())
                            .truncate()
                            .child(text),
                    )
                    .children(note),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .text_xs()
                    .children(resolve)
                    .children(open)
                    .children(skip)
                    .children(keep)
                    .child(abort)
                    .children(go_on),
            )
            .into_any_element(),
    )
}
