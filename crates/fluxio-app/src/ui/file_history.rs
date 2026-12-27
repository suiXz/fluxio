//! History of one file: the commits that changed it, listed in the side panel.

use std::rc::Rc;

use fluxio_core::{ChangeStatus, CommitId, DiffSource, FileRevision, ReadError};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{ActiveTheme, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{AnyElement, Context, TestSupportExt, Window, div, prelude::*, px, size};
use rust_i18n::t;

use super::detail_panel::status_mark;
use super::incomplete;
use super::on_demand;
use super::repo_view::RepoView;
use super::theme::{muted_on, selection, skin};
use super::{PANEL_PADDING, scrolling, zoomed};
use crate::model::format::{display_summary, now_seconds, relative_date};

const REVISION_ROW: f32 = 44.0;

/// The commits that changed a file, following its renames.
pub struct FileHistory {
    /// Commit the history was opened from, and the file's name there.
    from: CommitId,
    path: String,
    /// `None` while loading.
    revisions: Option<Vec<FileRevision>>,
    /// Why it cannot be read.
    problem: Option<String>,
    /// Commit highlighted in the list.
    current: CommitId,
}

impl FileHistory {
    /// Name of the file in the commit its history starts from.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The commits listed; none while they are read.
    pub fn commits(&self) -> impl Iterator<Item = &CommitId> {
        self.revisions.iter().flatten().map(|r| &r.commit.id)
    }
}

impl RepoView {
    pub fn file_history(&self) -> Option<&FileHistory> {
        self.history.as_ref()
    }

    /// Commit to read a listed file from, and its name there; none if it was never committed.
    pub(super) fn file_origin(&self, path: &str) -> Option<(CommitId, String)> {
        let listed_as_working = self.history.is_none() && self.on_working();
        if listed_as_working || self.shows_working_diff(path) {
            return self.working_file_origin(path);
        }
        match self.commit_with_file(path) {
            Some(commit) => Some((commit, path.to_owned())),
            // Compared with the disk, where the file is.
            None => self.working_file_origin(path),
        }
    }

    /// A file deleted by a comparison only exists in its base; none for one that is on disk.
    fn commit_with_file(&self, path: &str) -> Option<CommitId> {
        if let Some(history) = &self.history {
            return Some(history.current.clone());
        }
        let Some(comparison) = &self.comparison else {
            return self.selected_commit_id();
        };
        let deleted = comparison
            .changes
            .iter()
            .flatten()
            .any(|change| change.path == path && change.status == ChangeStatus::Deleted);
        let commit = if deleted {
            &comparison.base
        } else {
            &comparison.target
        };
        commit.clone()
    }

    /// Lists the commits that changed a file of the side panel; an open comparison ends.
    pub fn open_history(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some((from, path)) = self.file_origin(path) else {
            return;
        };
        self.open_history_from(from, path, cx);
    }

    /// Lists the commits that changed `path`, as named in `from`, down from there.
    pub(super) fn open_history_from(
        &mut self,
        from: CommitId,
        path: String,
        cx: &mut Context<Self>,
    ) {
        if self.comparison.take().is_some() {
            self.close_diff(cx);
        }
        self.history_scroll = VirtualListScrollHandle::new();
        self.history = Some(FileHistory {
            current: from.clone(),
            from,
            path,
            revisions: None,
            problem: None,
        });
        self.load_history(cx);
    }

    pub fn close_history(&mut self, cx: &mut Context<Self>) {
        self.history = None;
        cx.notify();
    }

    /// Reads the history in the background; the list on screen stays until the new one is ready.
    pub(super) fn load_history(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.history else {
            return;
        };
        history.problem = None;
        let (from, path) = (history.from.clone(), history.path.clone());
        let task = self.reading(move |reader| reader.file_history(&from, &path), cx);
        self._history_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                match (&mut view.history, result) {
                    (Some(history), Ok(revisions)) => history.revisions = Some(revisions),
                    (Some(history), Err(err @ ReadError::NotReceived { .. })) => {
                        history.problem = on_demand::problem(&err);
                    }
                    (Some(history), Err(_)) if history.revisions.is_none() => view.history = None,
                    _ => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Shows what a listed commit changed in the file, and selects that commit in the graph.
    fn open_revision(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.history else {
            return;
        };
        let Some(revision) = history.revisions.as_ref().and_then(|r| r.get(index)) else {
            return;
        };
        let (id, path) = (revision.commit.id.clone(), revision.path.clone());
        history.current = id.clone();
        // A commit hidden from the graph still opens its diff.
        let row = self.snapshot().and_then(|snapshot| snapshot.row_of(&id));
        if let Some(row) = row {
            let changed = self.selected != Some(row);
            self.selected = Some(row);
            self.selection.clear();
            self.working.deselect();
            self.scroll_to_row(row);
            if changed {
                self.load_detail(cx);
            }
        }
        self.show_diff(path, DiffSource::Commit(id), window, cx);
    }
}

/// Header with the file's path, then one row per commit.
pub fn render(
    view: &RepoView,
    history: &FileHistory,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let (muted, hover, background) = {
        let theme = cx.theme();
        (theme.muted_foreground, theme.list_hover, theme.background)
    };
    let header = div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_xs().text_color(muted).child(t!("history.title")))
                .child(
                    div()
                        .id("history-path")
                        .test_support()
                        .aria_label(history.path.clone())
                        .p_2()
                        .rounded(zoomed(skin(cx).row_radius))
                        .bg(background)
                        .truncate()
                        .text_ellipsis_start()
                        .child(history.path.clone()),
                ),
        )
        .child(
            div()
                .id("history-close")
                .test_support()
                .aria_label(t!("history.close"))
                .px_2()
                .rounded(zoomed(skin(cx).row_radius))
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .on_click(cx.listener(|view, _, _, cx| view.close_history(cx)))
                .child("✕"),
        );
    let panel = panel.child(header);
    let Some(revisions) = &history.revisions else {
        let problem = history.problem.as_deref();
        let waiting = on_demand::waiting(view, problem, RepoView::load_history, cx);
        return panel.child(waiting).into_any_element();
    };
    let summary = match revisions.len() {
        0 => t!("history.empty"),
        1 => t!("history.count.one", count = 1),
        count => t!("history.count.other", count = count),
    }
    .into_owned();
    let sizes = Rc::new(vec![
        size(px(1.), px(REVISION_ROW * view.zoom()));
        revisions.len()
    ]);
    panel
        .child(
            div()
                .id("history-summary")
                .test_support()
                .aria_label(summary.clone())
                .text_xs()
                .text_color(muted)
                .child(summary),
        )
        .children(incomplete::warning("history-incomplete", view, cx))
        .child(scrolling(
            "history-scroll",
            v_virtual_list(
                cx.entity(),
                "history-commits",
                sizes,
                |view, range, _, cx| range.map(|i| revision_row(view, i, cx)).collect(),
            ),
            &view.history_scroll,
            px(PANEL_PADDING * view.zoom()),
        ))
        .into_any_element()
}

fn revision_row(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some((history, revision)) = view.file_history().and_then(|history| {
        let revision = history.revisions.as_ref()?.get(index)?;
        Some((history, revision))
    }) else {
        return div().into_any_element();
    };
    let current = history.current == revision.commit.id;
    let theme = cx.theme();
    let (active, hover, muted) = (selection(cx), theme.list_hover, muted_on(current, cx));
    let commit = &revision.commit;
    let versions = view.revision_versions(history.revisions.as_deref().unwrap_or_default(), index);
    let entity = cx.entity().downgrade();
    let is_stash = view
        .snapshot()
        .is_some_and(|s| s.row_of(&commit.id).is_some_and(|row| s.is_stash(row)));
    let summary = display_summary(&commit.summary, is_stash).to_owned();
    let origin = format!(
        "{} · {} · {}",
        relative_date(commit.author.time, now_seconds()),
        commit.id.short(),
        commit.author.name
    );
    div()
        .id(("history-commit", index))
        .test_support()
        .aria_label(summary.clone())
        .h(zoomed(REVISION_ROW))
        .w_full()
        .px_1()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .when(current, |row| row.bg(active))
        .when(!current, |row| row.hover(move |d| d.bg(hover)))
        .on_click(cx.listener(move |view, _, window, cx| view.open_revision(index, window, cx)))
        .flex()
        .gap_2()
        .items_center()
        .child(div().w(zoomed(12.)).child(status_mark(revision.status)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(summary))
                .child(div().truncate().text_xs().text_color(muted).child(origin)),
        )
        .context_menu(move |menu, _, _| match &versions {
            Some(versions) => versions.menu(menu, &entity),
            None => menu,
        })
        .into_any_element()
}
