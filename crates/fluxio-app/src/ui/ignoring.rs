//! Ignoring a new file, its kind or its folder, from its menu.

use fluxio_core::{ChangeArea, ChangeStatus};
use fluxio_git::ignore::{AddedRule, IgnoreScope};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, AppContext, Context, WeakEntity, Window};
use rust_i18n::t;

use super::repo_view::RepoView;

fn scope_label(scope: IgnoreScope, target: &str) -> String {
    match scope {
        IgnoreScope::File => t!("ignore.file"),
        IgnoreScope::Extension => t!("ignore.extension", name = target),
        IgnoreScope::Folder => t!("ignore.folder", name = target),
    }
    .into_owned()
}

/// Adds “Ignore” and what it can aim at, from the file at `path`.
pub(super) fn submenu(
    menu: PopupMenu,
    entity: &WeakEntity<RepoView>,
    path: &str,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (entity, path) = (entity.clone(), path.to_owned());
    menu.submenu(t!("ignore.menu"), window, cx, move |menu, _, _| {
        IgnoreScope::ALL.into_iter().fold(menu, |menu, scope| {
            let Some(target) = scope.target(&path) else {
                return menu;
            };
            let (entity, path) = (entity.clone(), path.clone());
            menu.item(PopupMenuItem::new(scope_label(scope, target)).on_click(
                move |_, _, cx: &mut App| {
                    let _ = entity.update(cx, |view, cx| view.ignore(&path, scope, cx));
                },
            ))
        })
    })
}

impl RepoView {
    /// Whether git can still ignore this file: it has no effect on one it follows.
    pub(super) fn can_ignore(&self, area: ChangeArea, path: &str) -> bool {
        let mut files = self.working.files(area).iter();
        let new = files.any(|file| file.path == path && file.status == ChangeStatus::Added);
        new && area == ChangeArea::Unstaged && !self.is_submodule(path)
    }

    /// Adds a line to `.gitignore`, and offers to take it back.
    fn ignore(&mut self, path: &str, scope: IgnoreScope, cx: &mut Context<Self>) {
        let Some(line) = scope.line(path) else {
            return;
        };
        let root = self.path().to_path_buf();
        let written = line.clone();
        let task = cx.background_spawn(async move { AddedRule::add(&root, &written) });
        self.working._ignoring = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(ignored) => {
                    let text = t!("ignore.done_text", line = line).into_owned();
                    view.announce(t!("ignore.done").into_owned(), text, cx);
                    view.offer_unignore_on_last(ignored);
                    view.read_files_now(cx);
                }
                Err(err) => {
                    view.show_failure(t!("ignore.failed").into_owned(), err.to_string(), cx)
                }
            });
        }));
    }

    /// Takes the line back, unless `.gitignore` was changed since.
    pub(super) fn unignore(&mut self, ignored: AddedRule, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move { ignored.undo() });
        self.working._ignoring = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let failed = |text| (t!("undo.failed").into_owned(), text);
                let (title, text) = match result {
                    Ok(true) => {
                        view.announce(t!("ignore.undone").into_owned(), String::new(), cx);
                        return view.read_files_now(cx);
                    }
                    Ok(false) => failed(t!("ignore.changed").into_owned()),
                    Err(err) => failed(err.to_string()),
                };
                view.show_failure(title, text, cx);
            });
        }));
    }
}
