//! Ignoring a new file, its kind or its folder, from its menu.

use fluxio_core::{ChangeArea, ChangeStatus};
use fluxio_git::rules::{RuleChange, RuleScope};
use fluxio_git::{ignore, lfs_track};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, AppContext, Context, WeakEntity, Window};
use rust_i18n::t;

use super::notifications::RuleKind;
use super::repo_view::RepoView;

fn scope_label(scope: RuleScope, target: &str) -> String {
    match scope {
        RuleScope::File => t!("ignore.file"),
        RuleScope::Extension => t!("ignore.extension", name = target),
        RuleScope::Folder => t!("ignore.folder", name = target),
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
        RuleScope::ALL.into_iter().fold(menu, |menu, scope| {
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
    fn ignore(&mut self, path: &str, scope: RuleScope, cx: &mut Context<Self>) {
        let Some(line) = ignore::line(scope, path) else {
            return;
        };
        let root = self.path().to_path_buf();
        let written = line.clone();
        let task = cx.background_spawn(async move { ignore::add(&root, &written) });
        self.working._rules = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(ignored) => {
                    let text = t!("ignore.done_text", line = line).into_owned();
                    view.announce(t!("ignore.done").into_owned(), text, cx);
                    view.offer_rule_back_on_last(ignored, RuleKind::Ignored);
                    view.read_files_now(cx);
                }
                Err(err) => {
                    view.show_failure(t!("ignore.failed").into_owned(), err.to_string(), cx)
                }
            });
        }));
    }

    /// Undoes a change of the rules, unless their file was changed since.
    pub(super) fn take_rule_back(
        &mut self,
        change: RuleChange,
        kind: RuleKind,
        cx: &mut Context<Self>,
    ) {
        let root = self.path().to_path_buf();
        let task = cx.background_spawn(async move {
            match kind {
                RuleKind::Ignored => change.undo(),
                RuleKind::LargeFiles => lfs_track::undo(&root, &change),
            }
        });
        let (undone, changed) = match kind {
            RuleKind::Ignored => (t!("ignore.undone"), t!("ignore.changed")),
            RuleKind::LargeFiles => (t!("lfs.track.undone"), t!("lfs.track.changed")),
        };
        self.working._rules = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let failed = |text| (t!("undo.failed").into_owned(), text);
                let (title, text) = match result {
                    Ok(true) => {
                        view.announce(undone.into_owned(), String::new(), cx);
                        return view.rules_changed(cx);
                    }
                    Ok(false) => failed(changed.into_owned()),
                    Err(err) => failed(err.to_string()),
                };
                view.show_failure(title, text, cx);
            });
        }));
    }
}
