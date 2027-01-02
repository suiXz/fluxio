//! What the commits chosen in the graph change together, under their list.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use fluxio_core::{ChangeStatus, CommitId, DiffSource, FileChange};
use fluxio_git::actions::Git;
use fluxio_git::cumulative::{Cumulative, LeftOut, MOST_TOGETHER, NoCumulative};
use fluxio_git::rehearsal::Untold;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, Context, FontWeight, SharedString, Task, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::detail_panel::{changes_summary, file_list, status_color, status_mark};
use super::file_tree::layout_switch;
use super::patch_apply::StopOnDrop;
use super::rebase_forecast::files_text;
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;

/// How long the selection stays as it is before its changes are read.
const PAUSE: Duration = Duration::from_millis(150);

/// Mixed files with a row of their own; the others are only counted.
const MIXED_ROWS: usize = 4;

/// What is known of the commits chosen together.
#[derive(Default)]
pub(super) struct Together {
    /// The commits it is about, the oldest first.
    commits: Vec<CommitId>,
    /// Nothing while git looks.
    told: Option<Result<Told, NoCumulative>>,
    running: Option<(Task<()>, StopOnDrop)>,
}

struct Told {
    cumulative: Cumulative,
    /// The files that can be read: not the mixed ones.
    changes: Vec<FileChange>,
}

impl Together {
    fn known(&self) -> Option<&Told> {
        self.told.as_ref()?.as_ref().ok()
    }

    pub(super) fn source(&self) -> Option<DiffSource> {
        let Cumulative { base, target, .. } = &self.known()?.cumulative;
        Some(DiffSource::Between(base.clone(), target.clone()))
    }

    pub(super) fn changes(&self) -> Option<&[FileChange]> {
        self.known().map(|told| told.changes.as_slice())
    }

    /// Reads the changes again when some files were still on the server.
    pub(super) fn count_again(&mut self) {
        let mut changes = self.changes().into_iter().flatten();
        if changes.any(|change| change.is_missing) {
            self.commits.clear();
        }
    }
}

impl RepoView {
    /// Reads what the chosen commits change together, in the background.
    pub(super) fn follow_together(&mut self, cx: &mut Context<Self>) {
        let commits = match self.comparison().is_none() && self.has_several() {
            true => self.chosen_ids(),
            false => Vec::new(),
        };
        if commits == self.together.commits {
            return;
        }
        let source = self.together.source();
        let shown = self.open_diff_source().map(|(_, shown)| shown);
        if source.is_some() && shown == source.as_ref() {
            self.close_diff(cx);
        }
        self.together.commits = commits.clone();
        self.together.told = None;
        self.together.running = None;
        if commits.is_empty() {
            return;
        }
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        let reader = self.reader.clone();
        let stopped = Arc::<AtomicBool>::default();
        let stop = StopOnDrop(stopped.clone());
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let unreadable = NoCumulative::Untold(Untold::Unreadable);
            let told = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let git = Git { program, env, root };
                    let look = cx.background_spawn(async move {
                        let cumulative = git.cumulative(&commits, &stopped)?;
                        let changes = reader.compare(&cumulative.base, &cumulative.target);
                        let mut changes = changes.map_err(|_| unreadable)?;
                        changes.retain(|change| !cumulative.mixed.contains(&change.path));
                        Ok(Told {
                            cumulative,
                            changes,
                        })
                    });
                    look.await
                }
                None => Err(unreadable),
            };
            let _ = this.update(cx, |view, cx| {
                view.together.told = Some(told);
                cx.notify();
            });
        });
        self.together.running = Some((task, stop));
    }

    /// The chosen commits, the oldest first.
    fn chosen_ids(&self) -> Vec<CommitId> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let rows = self.chosen_rows().into_iter().rev();
        rows.map(|row| snapshot.commits.id(row)).collect()
    }

    /// The chosen commit that has a file they change together: the one before, when it is deleted.
    pub(super) fn commit_together_with(&self, path: &str) -> Option<CommitId> {
        let told = self.together.known()?;
        let mut changes = told.changes.iter();
        let deleted =
            changes.any(|change| change.path == path && change.status == ChangeStatus::Deleted);
        match deleted {
            true => Some(told.cumulative.base.clone()),
            false => self.together.commits.last().cloned(),
        }
    }

    fn add_missing(&mut self, missing: &CommitId, cx: &mut Context<Self>) {
        let row = self.snapshot().and_then(|s| s.row_of(missing));
        if let Some(row) = row.filter(|row| !self.is_chosen(*row)) {
            self.toggle_row(row, cx);
        }
    }
}

/// The files that the chosen commits change, and what is left out of them.
pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (scope, total) = match &view.together.told {
        None => ("…".into(), None),
        Some(Err(why)) => (reason(*why), None),
        Some(Ok(told)) => {
            let total = match told.changes.is_empty() && told.cumulative.mixed.is_empty() {
                true => t!("together.nothing").into_owned(),
                false => changes_summary(&told.changes),
            };
            (scope(told.cumulative.left_out), Some(total))
        }
    };
    let scope: SharedString = scope.into();
    let title = div()
        .flex_none()
        .pt_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t!("together.title")),
        )
        .when(total.is_some(), |title| {
            title.child(layout_switch(view, cx))
        });
    let section = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(title)
        .child(said("together-scope", scope).text_color(muted))
        .children(total.map(|total| said("together-total", total.into()).text_color(muted)));
    let Some(told) = view.together.known() else {
        return section.into_any_element();
    };
    section
        .children(mixed(view, &told.cumulative, cx))
        .child(file_list(view, cx))
        .into_any_element()
}

fn said(id: &'static str, text: SharedString) -> impl ParentElement + Styled + IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .text_xs()
        .child(text)
}

fn scope(left_out: LeftOut) -> String {
    match left_out {
        LeftOut::Between(0) => t!("together.net").into_owned(),
        LeftOut::Between(1) => t!("together.left_out.one").into_owned(),
        LeftOut::Between(count) => t!("together.left_out.other", count = count).into_owned(),
        LeftOut::Elsewhere => t!("together.elsewhere").into_owned(),
    }
}

fn reason(why: NoCumulative) -> String {
    match why {
        NoCumulative::TooMany => t!("together.too_many", count = MOST_TOGETHER).into_owned(),
        NoCumulative::Untold(Untold::OldGit) => t!("together.old_git").into_owned(),
        NoCumulative::Untold(_) => t!("together.untold").into_owned(),
    }
}

/// The files that need a commit which is not chosen, and a button to add it.
fn mixed(
    view: &RepoView,
    cumulative: &Cumulative,
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    if cumulative.mixed.is_empty() {
        return None;
    }
    let warning = cx.theme().warning;
    let files = files_text(&cumulative.mixed);
    let missing = cumulative.missing.as_ref().and_then(|id| {
        let snapshot = view.snapshot()?;
        let commit = snapshot.commits.get(snapshot.row_of(id)?)?;
        Some((id.clone(), commit.summary.clone()))
    });
    let why = match &missing {
        Some((_, summary)) => t!("together.needs", files = files, summary = summary),
        None => t!("together.needs_one", files = files),
    };
    let add = missing.map(|(id, _)| {
        let add = button(
            "together-add",
            t!("together.add"),
            Look::Plain,
            cx,
            move |view: &mut RepoView, _, cx| view.add_missing(&id, cx),
        );
        div().flex().child(add)
    });
    let rows = cumulative.mixed.iter().take(MIXED_ROWS).enumerate();
    let rows = rows.map(|(i, path)| mixed_row(i, path, cx));
    let rows: Vec<AnyElement> = rows.collect();
    let note = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(warning.opacity(0.14))
        .child(said("together-needs", why.into_owned().into()))
        .children(add);
    Some(
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(note)
            .children(rows)
            .into_any_element(),
    )
}

/// A file whose changes cannot be told apart: it has no diff to open.
fn mixed_row(i: usize, path: &str, cx: &Context<RepoView>) -> AnyElement {
    let status = ChangeStatus::Conflicted;
    div()
        .id(("together-mixed", i))
        .test_support()
        .aria_label(format!("{path}, {}", t!("together.mixed")))
        .h(zoomed(skin(cx).file_row))
        .px(zoomed(8.))
        .flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .w(zoomed(12.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .text_color(status_color(status, cx))
                .child(status_mark(status)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_ellipsis_start()
                .child(path.to_owned()),
        )
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(t!("together.mixed")),
        )
        .into_any_element()
}
