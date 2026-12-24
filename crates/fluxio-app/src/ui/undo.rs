//! Undoes the last cherry-pick, revert, merge, rebase or tag deletion started here, while nothing has moved since.

use fluxio_core::{CommitId, Head, OperationKind, RefKind};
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
    Rebase,
    /// The current branch put back on a reflog entry.
    Reset,
}

/// A tag deleted here: its object, and the remote it was deleted on too.
#[derive(Clone, Debug)]
pub struct DeletedTag {
    name: String,
    object: CommitId,
    remote: Option<String>,
}

/// What the branch was before the action, and after it once known.
#[derive(Clone, Debug)]
pub struct Undoable {
    kind: UndoKind,
    branch: String,
    before: CommitId,
    after: Option<CommitId>,
    /// Other branches the action moved, with their commit before it, and after it once known.
    others: Vec<(String, CommitId, Option<CommitId>)>,
}

impl UndoKind {
    fn of(action: &GitAction) -> Option<UndoKind> {
        match action {
            GitAction::CherryPick { .. } => Some(UndoKind::CherryPick),
            GitAction::Revert { .. } => Some(UndoKind::Revert),
            GitAction::Merge { .. } => Some(UndoKind::Merge),
            GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => {
                Some(UndoKind::Rebase)
            }
            GitAction::ResetBranch { .. } => Some(UndoKind::Reset),
            _ => None,
        }
    }
}

impl RepoView {
    /// Remembers where the branch is before an action that can be undone.
    pub(super) fn before_undoable(&mut self, action: &GitAction) {
        // Only the last action is undone: a tag deleted before anything else is kept.
        match action {
            GitAction::DeleteTag { name, object } => {
                self.undoable = None;
                self.deleted_tag = Some(DeletedTag {
                    name: name.clone(),
                    object: object.clone(),
                    remote: None,
                });
                return;
            }
            GitAction::DeleteRemoteTag { name, remote } => {
                match &mut self.deleted_tag {
                    Some(tag) if tag.name == *name => tag.remote = Some(remote.clone()),
                    _ => self.deleted_tag = None,
                }
                return;
            }
            GitAction::RemoveSubmodule { path, .. } => {
                self.undoable = None;
                self.deleted_tag = None;
                self.removed_submodule = Some(path.clone());
                return;
            }
            _ if !action.is_index_only() => {
                self.deleted_tag = None;
                self.removed_submodule = None;
            }
            _ => {}
        }
        match action {
            GitAction::SkipCommit(OperationKind::Rebase) if self.undoes(UndoKind::Rebase) => {}
            // The rest of the series is still undone with the commits before it.
            GitAction::SkipCommit(_) if self.in_series() => {}
            GitAction::Abort(_) | GitAction::SkipCommit(_) => self.undoable = None,
            GitAction::Continue(_) | GitAction::KeepEmpty => {}
            _ => {
                let Some(kind) = UndoKind::of(action) else {
                    return;
                };
                let others = match action {
                    GitAction::RebaseInteractive { branches, .. } => branches
                        .iter()
                        .map(|(name, before)| (name.clone(), before.clone(), None))
                        .collect(),
                    _ => Vec::new(),
                };
                let head = self.snapshot().map(|s| s.head.clone());
                self.undoable = match head {
                    Some(Head::Branch { name, target }) => Some(Undoable {
                        kind,
                        branch: name,
                        before: target,
                        after: None,
                        others,
                    }),
                    _ => None,
                };
            }
        }
    }

    /// Whether a success of `action` can be undone, to offer it in its message.
    pub(super) fn ends_undoable(&self, action: &GitAction) -> bool {
        if matches!(
            action,
            GitAction::DeleteTag { .. } | GitAction::DeleteRemoteTag { .. }
        ) {
            return self.deleted_tag.is_some();
        }
        if matches!(action, GitAction::RemoveSubmodule { .. }) {
            return self.removed_submodule.is_some();
        }
        let finishes = match action {
            GitAction::Continue(
                OperationKind::Merge | OperationKind::CherryPick | OperationKind::Revert,
            )
            | GitAction::SkipCommit(OperationKind::CherryPick | OperationKind::Revert)
            | GitAction::KeepEmpty => true,
            GitAction::Continue(OperationKind::Rebase)
            | GitAction::SkipCommit(OperationKind::Rebase) => self.undoes(UndoKind::Rebase),
            _ => false,
        };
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
        let tip = |name: &str| {
            let local = snapshot
                .refs
                .iter()
                .filter(|r| r.kind == RefKind::LocalBranch);
            local
                .filter(|r| r.name == name)
                .map(|r| r.target.clone())
                .next()
        };
        let moved: Vec<Option<CommitId>> = undoable.others.iter().map(|o| tip(&o.0)).collect();
        if let Some(undoable) = &mut self.undoable {
            undoable.after = Some(after);
            for (other, now) in undoable.others.iter_mut().zip(moved) {
                other.2 = now;
            }
        }
    }

    fn in_series(&self) -> bool {
        let operation = self.snapshot().and_then(|s| s.operation.as_ref());
        operation.is_some_and(|operation| operation.series.is_some())
    }

    fn undoes(&self, kind: UndoKind) -> bool {
        self.undoable.as_ref().is_some_and(|u| u.kind == kind)
    }

    /// Puts back the other branches the action moved, after the current one.
    fn others_back(&self) -> Vec<GitAction> {
        let Some(undoable) = &self.undoable else {
            return Vec::new();
        };
        let moved = undoable.others.iter().filter_map(|(name, before, after)| {
            let after = after.as_ref().filter(|after| *after != before)?;
            Some(GitAction::MoveBranch {
                branch: name.clone(),
                from: after.clone(),
                to: before.clone(),
            })
        });
        moved.collect()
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
        // A reset only moved the branch: moving it back is always safe.
        if undoable.kind == UndoKind::Reset || !snapshot.is_pushed(after) {
            return Some(GitAction::UndoTo {
                branch: undoable.branch.clone(),
                from: after.clone(),
                to: undoable.before.clone(),
            });
        }
        // Shared already: a new commit undoes it, if the action made a single one.
        if undoable.kind == UndoKind::Rebase {
            return None;
        }
        let commit = snapshot.commits.iter().find(|c| &c.id == after)?;
        if commit.parents.first() != Some(&undoable.before) {
            return None;
        }
        let mainline = (commit.parents.len() > 1).then_some(1);
        Some(GitAction::Revert {
            commits: vec![after.clone()],
            mainline,
        })
    }

    /// Whether Undo has something to do.
    pub(super) fn can_undo(&self) -> bool {
        self.deleted_tag.is_some()
            || self.removed_submodule.is_some()
            || self.undo_action().is_some()
    }

    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        if let Some(tag) = self.deleted_tag.take() {
            let action = GitAction::RestoreTag {
                name: tag.name.clone(),
                object: tag.object.clone(),
            };
            self.restored_tag = Some(tag);
            self.run_action(action, cx);
            return;
        }
        if let Some(path) = self.removed_submodule.take() {
            self.run_action(GitAction::RestoreSubmodule { path }, cx);
            return;
        }
        let Some(action) = self.undo_action() else {
            let text = t!("undo.nothing_text").into_owned();
            self.announce(t!("undo.nothing").into_owned(), text, cx);
            return;
        };
        let others = self.others_back();
        let undone = self.undoable.take();
        if let (GitAction::UndoTo { branch, to, .. }, Some(undone)) = (&action, undone) {
            self.undone = Some((undone.kind, branch.clone(), to.short().to_owned()));
            self.queue.extend(others);
        }
        self.run_action(action, cx);
    }

    /// Title and text once the branch is back.
    pub(super) fn undone_message(&mut self) -> Option<(String, String)> {
        if let Some(tag) = self.restored_tag.take() {
            let text = match &tag.remote {
                Some(remote) => t!("tag.restored_here", name = tag.name, remote = remote),
                None => tag.name.clone().into(),
            };
            return Some((t!("tag.done.restore").into_owned(), text.into_owned()));
        }
        let (kind, branch, sha) = self.undone.take()?;
        let title = match kind {
            UndoKind::CherryPick => t!("undo.cherry_pick"),
            UndoKind::Revert => t!("undo.revert"),
            UndoKind::Merge => t!("undo.merge"),
            UndoKind::Rebase => t!("undo.rebase"),
            UndoKind::Reset => t!("undo.reset"),
        };
        let text = t!("undo.back", name = branch, sha = sha);
        Some((title.into_owned(), text.into_owned()))
    }

    pub(super) fn on_undo_last(&mut self, _: &UndoLast, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_last(cx);
    }
}
