//! Diffs and conflicts opened in another application; Fluxio goes on meanwhile.

use std::sync::atomic::AtomicBool;

use fluxio_core::{ChangeArea, ChangeStatus, DiffSource, FileChange};
use fluxio_git::actions::{Git, GitFailure};
use fluxio_git::external_tools::{Closed, Tool, ToolKind};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{App, AppContext, Context, Task, WeakEntity};
use rust_i18n::t;

use super::notifications::Failure;
use super::repo_view::RepoView;
use super::settings_window::open_app_settings;
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;
use crate::tool_choice::{current_tool, tool_name};

impl RepoView {
    /// Runs git in the background until the application it starts is closed.
    fn run_outside<T: Send + 'static>(
        &self,
        run: impl FnOnce(&Git) -> Result<T, GitFailure> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Option<Result<T, GitFailure>>> {
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        cx.spawn(async move |_, cx| {
            let (program, env) = git.await?;
            let program = program.path;
            let git = Git { program, env, root };
            Some(cx.background_spawn(async move { run(&git) }).await)
        })
    }

    /// Shows a diff in the tool chosen in Settings. `paths` has both names of a renamed file.
    fn open_diff_outside(
        &mut self,
        source: DiffSource,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = current_tool(ToolKind::Diff, cx) else {
            return;
        };
        let used = tool.clone();
        let never = AtomicBool::new(false);
        let closed = self.run_outside(move |git| git.open_diff(&used, &source, &paths, &never), cx);
        cx.spawn(async move |this, cx| {
            let ended = closed.await;
            let _ = this.update(cx, |view, cx| match ended {
                Some(Ok(())) => {}
                Some(Err(failure)) => view.tell_not_opened(&tool, Some(failure), cx),
                None => view.tell_not_opened(&tool, None, cx),
            });
        })
        .detach();
    }

    /// Shows the open diff in the tool chosen in Settings.
    fn open_shown_diff_outside(&mut self, cx: &mut Context<Self>) {
        let Some((path, source)) = self.open_diff_source() else {
            return;
        };
        let (path, source) = (path.to_owned(), source.clone());
        let old = self
            .diff_document()
            .and_then(|doc| doc.diff.old_path.clone());
        let paths = [Some(path), old].into_iter().flatten().collect();
        self.open_diff_outside(source, paths, cx);
    }

    pub(super) fn is_open_outside(&self, path: &str) -> bool {
        self.merging_outside.contains(path)
    }

    /// Opens a file in conflict in the tool chosen in Settings, then says how it was left.
    pub(super) fn open_merge_outside(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(tool) = current_tool(ToolKind::Merge, cx) else {
            return;
        };
        if !self.merging_outside.insert(path.to_owned()) {
            return;
        }
        cx.notify();
        let (used, file) = (tool.clone(), path.to_owned());
        let never = AtomicBool::new(false);
        let closed = self.run_outside(move |git| git.open_merge(&used, &file, &never), cx);
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let ended = closed.await;
            let _ = this.update(cx, |view, cx| {
                view.merging_outside.remove(&path);
                match ended {
                    Some(Ok(closed)) => view.tell_closed(&tool, path, closed, cx),
                    Some(Err(failure)) => view.tell_not_opened(&tool, Some(failure), cx),
                    None => view.tell_not_opened(&tool, None, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the first file in conflict that is not open there yet.
    pub(super) fn open_first_outside(&mut self, cx: &mut Context<Self>) {
        let mut conflicts = self.conflicts().into_iter();
        if let Some(path) = conflicts.find(|path| !self.is_open_outside(path)) {
            self.open_merge_outside(&path, cx);
        }
    }

    fn tell_closed(&mut self, tool: &Tool, path: String, closed: Closed, cx: &mut Context<Self>) {
        let name = tool_name(tool);
        let still = match closed {
            Closed::Elsewhere => return,
            Closed::Resolved => {
                let title = t!("outside.resolved.title", path = path).into_owned();
                let text = t!("outside.resolved.text", name = name).into_owned();
                self.announce(title, text, cx);
                return self.reload(cx);
            }
            Closed::Unchanged => t!("outside.still.unchanged"),
            Closed::StillMarked => t!("outside.still.marked", name = name),
        };
        let title = t!("outside.still.title", path = path).into_owned();
        self.announce_reopening(title, still.into_owned(), path, cx);
        self.reload(cx);
    }

    fn tell_not_opened(
        &mut self,
        tool: &Tool,
        failure: Option<GitFailure>,
        cx: &mut Context<Self>,
    ) {
        let title = t!("outside.failed", name = tool_name(tool)).into_owned();
        let failure = failure.map(|failure| match &failure.problem {
            Some(problem) => GitFailure {
                message: explain_git_problem(problem),
                ..failure
            },
            None => failure,
        });
        let failure = Failure {
            failure,
            ..Default::default()
        };
        self.notify_failure(title, failure, cx);
    }
}

/// The entry of the "Display" menu of a diff; it leads to Settings while no tool is chosen.
pub(super) fn diff_entry(view: &WeakEntity<RepoView>, cx: &App) -> PopupMenuItem {
    let Some(tool) = current_tool(ToolKind::Diff, cx) else {
        return PopupMenuItem::new(t!("outside.choose"))
            .on_click(|_, _, cx: &mut App| open_app_settings(cx));
    };
    let view = view.clone();
    PopupMenuItem::new(t!("file_menu.open_in", name = tool_name(&tool))).on_click(
        move |_, _, cx: &mut App| {
            let _ = view.update(cx, |view, cx| view.open_shown_diff_outside(cx));
        },
    )
}

/// The entry of the menu of a file, once a tool is chosen for what the file is.
pub(super) fn file_entry(
    view: &RepoView,
    entity: &WeakEntity<RepoView>,
    area: Option<ChangeArea>,
    change: &FileChange,
    cx: &App,
) -> Option<PopupMenuItem> {
    if view.is_submodule(&change.path) {
        return None;
    }
    let (entity, path) = (entity.clone(), change.path.clone());
    let named = |tool| PopupMenuItem::new(t!("file_menu.open_in", name = tool_name(&tool)));
    if change.status == ChangeStatus::Conflicted {
        let entry = named(current_tool(ToolKind::Merge, cx)?);
        let entry = entry.disabled(view.is_open_outside(&path));
        return Some(entry.on_click(move |_, _, cx: &mut App| {
            let _ = entity.update(cx, |view, cx| view.open_merge_outside(&path, cx));
        }));
    }
    let source = match area {
        Some(area) => DiffSource::Working(area),
        None => view.listed_source()?,
    };
    let paths: Vec<_> = [Some(path), change.old_path.clone()]
        .into_iter()
        .flatten()
        .collect();
    let entry = named(current_tool(ToolKind::Diff, cx)?);
    Some(entry.on_click(move |_, _, cx: &mut App| {
        let _ = entity.update(cx, |view, cx| {
            view.open_diff_outside(source.clone(), paths.clone(), cx)
        });
    }))
}
