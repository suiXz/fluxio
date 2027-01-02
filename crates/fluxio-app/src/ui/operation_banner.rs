//! Says that a merge or a rebase waits for the user, and ends it.

use fluxio_core::{
    ChangeArea, ChangeStatus, FlowKind, FlowProgress, FlowStep, Operation, OperationKind, Stop,
};
use fluxio_git::actions::GitAction;
use fluxio_git::external_tools::ToolKind;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, Context, SharedString, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::i18n::current_language;
use crate::open_with::{AppKind, current_app, working_file};
use crate::tool_choice::{current_tool, tool_name};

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
        let applying = operation.kind == OperationKind::CherryPick && operation.stopped.is_none();
        applying && conflicts == 0 && staged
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
        (OperationKind::Squash, _) => t!("operation.squash.title"),
        (OperationKind::Rebase, Some((step, total))) => {
            t!("operation.rebase.step", step = step, total = total)
        }
        (OperationKind::Rebase, None) => t!("operation.rebase.title"),
        (OperationKind::Patch, Some((step, total))) => {
            t!("operation.patch.step", step = step, total = total)
        }
        (OperationKind::Patch, None) => t!("operation.patch.title"),
        (OperationKind::CherryPick, _) => t!("operation.cherry_pick.title", sha = sha),
        (OperationKind::Revert, _) => t!("operation.revert.title", sha = sha),
        (OperationKind::Flow, _) => {
            return operation.flow.as_ref().map_or_else(String::new, flow_title);
        }
    }
    .into_owned()
}

/// Which branch is being finished, and at which step.
fn flow_title(flow: &FlowProgress) -> String {
    let (name, (step, total)) = (&flow.name, flow.step);
    match flow.kind {
        FlowKind::Feature => t!(
            "flow.banner.feature",
            name = name,
            step = step,
            total = total
        ),
        FlowKind::Release => t!(
            "flow.banner.release",
            name = name,
            step = step,
            total = total
        ),
        FlowKind::Hotfix => t!(
            "flow.banner.hotfix",
            name = name,
            step = step,
            total = total
        ),
    }
    .into_owned()
}

/// Whether only the push of a finished branch is left: it can end without it.
fn is_at_push(operation: &Operation) -> bool {
    let flow = operation.flow.as_ref();
    flow.is_some_and(|flow| flow.at == FlowStep::Push)
}

/// The end of a branch that waits between two steps: why, and what can be done.
fn flow_stop(operation: &Operation) -> Option<(String, String)> {
    let what = flow_title(operation.flow.as_ref()?);
    operation.stopped.as_ref()?;
    let (state, note) = match is_at_push(operation) {
        true => (t!("flow.banner.not_sent"), t!("flow.banner.not_sent_note")),
        false => (t!("flow.banner.waiting"), t!("flow.banner.waiting_note")),
    };
    let text = t!("operation.summary", what = what, state = state);
    Some((text.into_owned(), note.into_owned()))
}

/// What is done already when the second merge meets a conflict.
fn flow_note(operation: &Operation) -> Option<String> {
    let flow = operation.flow.as_ref()?;
    let (Some(joined), FlowStep::Merge(into)) = (&flow.joined, &flow.at) else {
        return None;
    };
    Some(t!("flow.banner.joined", name = joined, into = into).into_owned())
}

/// Whether the commit can be left out; an edit stop would lose the changes made to it.
pub(super) fn can_skip(operation: &Operation, conflicts: usize) -> bool {
    match (&operation.stopped, operation.kind) {
        (_, OperationKind::Flow) => is_at_push(operation) && operation.stopped.is_some(),
        (Some(Stop::Edit(_)), _) if conflicts == 0 => false,
        (Some(Stop::Between | Stop::Blocked(_)), _) => false,
        // Git would drop every commit that the merge brings.
        (_, OperationKind::Rebase) if operation.commit.is_some() => false,
        (_, OperationKind::Rebase | OperationKind::CherryPick | OperationKind::Patch) => true,
        (_, OperationKind::Revert) => operation.series.is_some(),
        (_, OperationKind::Merge | OperationKind::Squash) => false,
    }
}

/// What leaving out the current step is called.
pub(super) fn skip_label(operation: Option<&Operation>, language: &str) -> String {
    match operation.is_some_and(is_at_push) {
        true => t!("flow.banner.skip", locale = language),
        false => t!("operation.skip", locale = language),
    }
    .into_owned()
}

impl RepoView {
    /// Whether git can go on: not when a commit of the series would be left out.
    pub(super) fn can_continue(&self, operation: &Operation, conflicts: usize) -> bool {
        !matches!(operation.stopped, Some(Stop::Blocked(_)))
            && !self.is_empty_patch(operation, conflicts)
    }

    /// A commit of a patch with nothing to commit: git refuses to go on.
    fn is_empty_patch(&self, operation: &Operation, conflicts: usize) -> bool {
        let staged = self.working.files(ChangeArea::Staged).is_empty();
        operation.kind == OperationKind::Patch && conflicts == 0 && staged
    }
}

/// The merge that a rebase is making again.
fn merge_title(view: &RepoView, operation: &Operation) -> Option<String> {
    let id = operation.commit.as_ref();
    let id = id.filter(|_| operation.kind == OperationKind::Rebase)?;
    let title = view.commit_title(id)?;
    Some(t!("operation.rebase.merge", title = title).into_owned())
}

/// Where the operation is, then what is left to do.
fn summary(view: &RepoView, operation: &Operation, conflicts: usize, empty: bool) -> String {
    let what = merge_title(view, operation).unwrap_or_else(|| operation_title(operation));
    let state = match conflicts {
        _ if empty => t!("operation.empty"),
        _ if view.is_empty_patch(operation, conflicts) => t!("operation.patch.nothing"),
        0 => t!("operation.resolved"),
        1 => t!("operation.conflicts.one", count = conflicts),
        _ => t!("operation.conflicts.other", count = conflicts),
    };
    t!("operation.summary", what = what, state = state).into_owned()
}

/// A series that waits with no commit being applied: why, and what Abort does.
fn series_stop(view: &RepoView, operation: &Operation) -> Option<(String, String)> {
    let what = match operation.kind {
        OperationKind::Revert => t!("operation.series.revert"),
        _ => t!("operation.series.cherry_pick"),
    };
    let (text, note) = match operation.stopped.as_ref()? {
        Stop::Edit(_) => return None,
        Stop::Between => {
            let left = operation.series.map_or(0, |series| series.left);
            let text = t!("operation.series.between", what = what, left = left);
            (text, t!("operation.series.between_note"))
        }
        Stop::Blocked(id) => {
            let title = view.commit_title(id).unwrap_or_default();
            let sha = id.short();
            let text = t!(
                "operation.series.blocked",
                what = what,
                sha = sha,
                title = title
            );
            (text, t!("operation.series.blocked_note"))
        }
    };
    Some((text.into_owned(), note.into_owned()))
}

/// How far a series is, and that Abort takes all of it back.
fn series_note(operation: &Operation) -> Option<String> {
    let series = operation.series?;
    let (done, left) = (series.done, series.left);
    let note = match operation.kind {
        OperationKind::Revert => t!("operation.series.revert_note", done = done, left = left),
        _ => t!(
            "operation.series.cherry_pick_note",
            done = done,
            left = left
        ),
    };
    Some(note.into_owned())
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
    let waiting = matches!(operation.stopped, Some(Stop::Between | Stop::Blocked(_)));
    // Seen for an instant between two commits while git runs.
    if waiting && view.is_acting() {
        return None;
    }
    let conflicts = view.conflicts().len();
    // The changes wait for their commit, which git is making.
    let gathers = matches!(operation.kind, OperationKind::Squash | OperationKind::Patch);
    if gathers && conflicts == 0 && view.is_acting() {
        return None;
    }
    let empty = view.is_empty_pick(&operation, conflicts);
    let stop = edit_stop(view, &operation).filter(|_| conflicts == 0);
    let stop = stop
        .or_else(|| flow_stop(&operation))
        .or_else(|| series_stop(view, &operation));
    let text = SharedString::from(match &stop {
        Some((text, _)) => text.clone(),
        None => summary(view, &operation, conflicts, empty),
    });
    let note = stop.map(|(_, note)| note);
    let note = note
        .or_else(|| flow_note(&operation))
        .or_else(|| series_note(&operation));
    let note = note.map(|note| {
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
    let tool = current_tool(ToolKind::Merge, cx).filter(|_| conflicts > 0);
    let open = match (tool, editor) {
        (Some(tool), _) => {
            let text = t!("operation.open", name = tool_name(&tool));
            let mut files = view.conflicts().into_iter();
            let look = look(files.any(|path| !view.is_open_outside(&path)), Look::Plain);
            Some(button(
                "operation-merge-tool",
                text,
                look,
                cx,
                |view, _, cx| view.open_first_outside(cx),
            ))
        }
        (None, Some(editor)) => {
            let text = t!("operation.open", name = editor.name);
            Some(button(
                "operation-open",
                text,
                Look::Plain,
                cx,
                |view, _, cx| view.open_conflicts(cx),
            ))
        }
        (None, None) => None,
    };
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
        let text = skip_label(Some(&operation), current_language().code());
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
    let go_on = (!empty && view.can_continue(&operation, conflicts)).then_some(go_on);
    Some(
        div()
            .id("operation")
            .test_support()
            .flex_none()
            .mx(zoomed(skin(cx).gutter))
            .mb(zoomed(skin(cx).gutter))
            .pl(zoomed(12.))
            .pr(zoomed(8.))
            .py(zoomed(7.))
            .rounded(zoomed(skin(cx).panel_radius))
            .flex()
            .items_center()
            .gap_3()
            .bg(warning.opacity(0.12))
            .text_size(zoomed(skin(cx).text))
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
