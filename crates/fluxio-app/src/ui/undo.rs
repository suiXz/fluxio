//! Undoes the last cherry-pick, revert or merge started here, while nothing has moved since.

use fluxio_core::{CommitId, Head, OperationKind};
use fluxio_git::actions::GitAction;
use gpui_kit::{Context, Window};
use rust_i18n::t;

use super::actions::UndoLast;
use super::repo_view::RepoView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoKind {
    CherryPick,
    Revert,
    Merge,
}

/// What the branch was before the action, and after it once known.
#[derive(Clone, Debug)]
pub struct Undoable {
    kind: UndoKind,
    branch: String,
    before: CommitId,
    after: Option<CommitId>,
}

impl UndoKind {
    fn of(action: &GitAction) -> Option<UndoKind> {
        match action {
            GitAction::CherryPick { .. } => Some(UndoKind::CherryPick),
            GitAction::Revert { .. } => Some(UndoKind::Revert),
            GitAction::Merge { .. } => Some(UndoKind::Merge),
            _ => None,
        }
    }
}

impl RepoView {
    /// Remembers where the branch is before an action that can be undone.
    pub(super) fn before_undoable(&mut self, action: &GitAction) {
        match action {
            GitAction::Abort(_) | GitAction::SkipCommit(_) => self.undoable = None,
            GitAction::Continue(_) | GitAction::KeepEmpty => {}
            _ => {
                let Some(kind) = UndoKind::of(action) else {
                    return;
                };
                let head = self.snapshot().map(|s| s.head.clone());
                self.undoable = match head {
                    Some(Head::Branch { name, target }) => Some(Undoable {
                        kind,
                        branch: name,
                        before: target,
                        after: None,
                    }),
                    _ => None,
                };
            }
        }
    }

    /// Whether a success of `action` can be undone, to offer it in its message.
    pub(super) fn ends_undoable(&self, action: &GitAction) -> bool {
        let finishes = matches!(
            action,
            GitAction::Continue(
                OperationKind::Merge | OperationKind::CherryPick | OperationKind::Revert
            ) | GitAction::KeepEmpty
        );
        self.undoable.is_some() && (finishes || UndoKind::of(action).is_some())
    }

    /// Takes the new place of the branch once the action has ended; forgets it otherwise.
    pub(super) fn settle_undoable(&mut self) {
        let Some(undoable) = &self.undoable else {
            return;
        };
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        if undoable.after.is_some() || self.is_acting() || snapshot.operation.is_some() {
            return;
        }
        let after = match &snapshot.head {
            Head::Branch { name, target } if *name == undoable.branch => target.clone(),
            _ => {
                self.undoable = None;
                return;
            }
        };
        if after == undoable.before {
            self.undoable = None;
            return;
        }
        if let Some(undoable) = &mut self.undoable {
            undoable.after = Some(after);
        }
    }

    /// The action that undoes the last one, if the branch is still where it left it.
    fn undo_action(&self) -> Option<GitAction> {
        let undoable = self.undoable.as_ref()?;
        let after = undoable.after.as_ref()?;
        let snapshot = self.snapshot()?;
        let current = match &snapshot.head {
            Head::Branch { name, target } => name == &undoable.branch && target == after,
            _ => false,
        };
        if !current || snapshot.operation.is_some() {
            return None;
        }
        if !snapshot.is_pushed(after) {
            return Some(GitAction::UndoTo {
                branch: undoable.branch.clone(),
                from: after.clone(),
                to: undoable.before.clone(),
            });
        }
        // Shared already: a new commit undoes it, if the action made a single one.
        let commit = snapshot.commits.iter().find(|c| &c.id == after)?;
        if commit.parents.first() != Some(&undoable.before) {
            return None;
        }
        let mainline = (commit.parents.len() > 1).then_some(1);
        Some(GitAction::Revert {
            commit: after.clone(),
            mainline,
        })
    }

    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let Some(action) = self.undo_action() else {
            let text = t!("undo.nothing_text").into_owned();
            self.announce(t!("undo.nothing").into_owned(), text, cx);
            return;
        };
        let undone = self.undoable.take();
        if let (GitAction::UndoTo { branch, to, .. }, Some(undone)) = (&action, undone) {
            self.undone = Some((undone.kind, branch.clone(), to.short().to_owned()));
        }
        self.run_action(action, cx);
    }

    /// Title and text once the branch is back.
    pub(super) fn undone_message(&mut self) -> Option<(String, String)> {
        let (kind, branch, sha) = self.undone.take()?;
        let title = match kind {
            UndoKind::CherryPick => t!("undo.cherry_pick"),
            UndoKind::Revert => t!("undo.revert"),
            UndoKind::Merge => t!("undo.merge"),
        };
        let text = t!("undo.back", name = branch, sha = sha);
        Some((title.into_owned(), text.into_owned()))
    }

    pub(super) fn on_undo_last(&mut self, _: &UndoLast, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_last(cx);
    }
}
