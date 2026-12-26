//! Undoes the last action started here that can be, while nothing has moved since.

use fluxio_core::{CommitId, Head, OperationKind, RefKind};
use fluxio_git::actions::GitAction;
use fluxio_git::discard::Discarded;
use fluxio_git::patch_apply::PatchText;
use fluxio_git::reset::{Followed, Kept, ResetMode};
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
    /// The commits of a patch.
    Patch,
    /// The current branch put on another commit.
    Reset(ResetMode),
    Commit,
    Amend,
    /// The last commit taken back.
    Uncommit,
}

/// The last action started here, with what undoes it: a new one takes its place.
#[derive(Clone, Debug)]
pub enum LastAction {
    Moved(Box<Undoable>),
    Tag(DeletedTag),
    /// Files whose changes were discarded.
    Discard(Vec<Discarded>),
    /// A patch that only changed files.
    Patch(PatchText),
    /// A submodule removed, until it is committed.
    Submodule(String),
    /// A branch deleted here, on a remote, or both.
    Branch {
        here: Option<DeletedBranch>,
        there: Option<DeletedThere>,
    },
    /// A stash dropped, and its name.
    Stash {
        stash: CommitId,
        message: String,
    },
}

/// What was just undone, announced once it is back.
#[derive(Clone, Debug)]
pub enum Undone {
    /// The branch, and the commit it is on again if it has one.
    Moved(UndoKind, String, Option<CommitId>),
    Tag(DeletedTag),
    Branch(String),
    Stash(String),
    Discard,
    Patch,
}

/// The message of a commit taken back or put again, and what the form does with it.
#[derive(Clone, Debug)]
pub enum MessageMove {
    ComesBack(String),
    Leaves(String),
}

/// A tag deleted here: its object, and the remote it was deleted on too.
#[derive(Clone, Debug)]
pub struct DeletedTag {
    name: String,
    object: CommitId,
    remote: Option<String>,
}

/// A branch deleted here: its commit, and what it followed.
#[derive(Clone, Debug)]
pub struct DeletedBranch {
    name: String,
    at: CommitId,
    upstream: Option<Followed>,
}

/// A branch deleted on a remote, with the commit it was on.
#[derive(Clone, Debug)]
pub struct DeletedThere {
    name: String,
    remote: String,
    at: CommitId,
    /// The local branch deleted right after it, by the same answer.
    also: Option<String>,
}

/// Commit a branch is on; none before its first one.
type Tip = Option<CommitId>;

/// What the branch was before the action, and after it once known.
#[derive(Clone, Debug)]
pub struct Undoable {
    kind: UndoKind,
    branch: String,
    before: Tip,
    after: Option<Tip>,
    /// Other branches the action moved, with their commit before it, and after it once known.
    others: Vec<(String, CommitId, Option<CommitId>)>,
    /// Message of a commit, given back when it is undone.
    message: Option<String>,
    /// What a reset gave to put the index back.
    kept: Kept,
}

impl UndoKind {
    /// How an action moves the current branch, if its undo is to put the branch back. Every action
    /// is listed: a new one does not compile until its undo is thought of.
    fn of(action: &GitAction) -> Option<UndoKind> {
        match action {
            GitAction::CherryPick { .. } => Some(UndoKind::CherryPick),
            GitAction::Revert { .. } => Some(UndoKind::Revert),
            GitAction::Merge { .. } => Some(UndoKind::Merge),
            GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => {
                Some(UndoKind::Rebase)
            }
            GitAction::ApplyPatch { commits: 1.., .. } => Some(UndoKind::Patch),
            GitAction::ResetBranch { mode, .. } => Some(UndoKind::Reset(*mode)),
            GitAction::Commit { .. } => Some(UndoKind::Commit),
            GitAction::Amend { .. } => Some(UndoKind::Amend),
            GitAction::MoveHead { .. } => Some(UndoKind::Uncommit),
            // Undone another way: `LastAction` has what it takes.
            GitAction::Delete { .. }
            | GitAction::DeleteTag { .. }
            | GitAction::DeleteRemoteTag { .. }
            | GitAction::DeleteRemoteBranch { .. }
            | GitAction::StashDrop { .. }
            | GitAction::Discard { .. }
            | GitAction::DiscardLines { .. }
            | GitAction::RemoveSubmodule { .. }
            | GitAction::ApplyPatch { commits: 0, .. } => None,
            // Undone with the action it goes on with, or already an undo.
            GitAction::Abort(_)
            | GitAction::Continue(_)
            | GitAction::SkipCommit(_)
            | GitAction::KeepEmpty
            | GitAction::UndoTo { .. }
            | GitAction::UndoReset { .. }
            | GitAction::BringBack { .. }
            | GitAction::TakePatchBack { .. }
            | GitAction::MoveBranch { .. }
            | GitAction::RestoreBranch { .. }
            | GitAction::RestoreRemoteBranch { .. }
            | GitAction::RestoreStash { .. }
            | GitAction::RenameStash { .. }
            | GitAction::RestoreTag { .. }
            | GitAction::RestoreSubmodule { .. } => None,
            // No undo is offered.
            GitAction::Switch { .. }
            | GitAction::Track { .. }
            | GitAction::Create { .. }
            | GitAction::Rename { .. }
            | GitAction::SetUpstream { .. }
            | GitAction::Detach { .. }
            | GitAction::AddRemote { .. }
            | GitAction::RenameRemote { .. }
            | GitAction::SetRemoteAddress { .. }
            | GitAction::RemoveRemote { .. }
            | GitAction::Fetch { .. }
            | GitAction::Pull { .. }
            | GitAction::Push { .. }
            | GitAction::ForcePush { .. }
            | GitAction::Stage { .. }
            | GitAction::Unstage { .. }
            | GitAction::Patch { .. }
            | GitAction::ResolveWhole { .. }
            | GitAction::TakeVersion { .. }
            | GitAction::StashPush { .. }
            | GitAction::StashApply { .. }
            | GitAction::TakeFromStash { .. }
            | GitAction::SaveCopy { .. }
            | GitAction::ExportPatch { .. }
            | GitAction::StashPop { .. }
            | GitAction::CreateTag { .. }
            | GitAction::PushTag { .. }
            | GitAction::PushTags { .. }
            | GitAction::AddWorktree { .. }
            | GitAction::RemoveWorktree { .. }
            | GitAction::PruneWorktrees
            | GitAction::AddSubmodule { .. }
            | GitAction::UpdateSubmodules { .. }
            | GitAction::SyncSubmodules
            | GitAction::PullLargeFiles
            | GitAction::DownloadLargeFile { .. }
            | GitAction::SendLargeFiles { .. }
            | GitAction::ResolveSubmodule { .. } => None,
        }
    }
}

/// The current branch and its commit; nothing when HEAD is on no branch.
fn place(head: &Head) -> Option<(String, Tip)> {
    match head {
        Head::Branch { name, target } => Some((name.clone(), Some(target.clone()))),
        Head::Unborn { name } => Some((name.clone(), None)),
        Head::Detached { .. } => None,
    }
}

impl RepoView {
    /// Remembers where the branch is before an action that can be undone.
    pub(super) fn before_undoable(&mut self, action: &GitAction) {
        // An undo is not undone in turn.
        if self.undone.is_some() {
            return;
        }
        // Only the last action is undone: a tag deleted before anything else is kept.
        match action {
            GitAction::DeleteTag { name, object } => {
                self.last_action = Some(LastAction::Tag(DeletedTag {
                    name: name.clone(),
                    object: object.clone(),
                    remote: None,
                }));
                return;
            }
            GitAction::DeleteRemoteTag { name, remote } => {
                match &mut self.last_action {
                    Some(LastAction::Tag(tag)) if tag.name == *name => {
                        tag.remote = Some(remote.clone())
                    }
                    Some(LastAction::Moved(_)) => {}
                    _ => self.last_action = None,
                }
                return;
            }
            GitAction::RemoveSubmodule { path, .. } => {
                self.last_action = Some(LastAction::Submodule(path.clone()));
                return;
            }
            // Its other half is undone with it.
            GitAction::Delete { branch, .. } if self.deletes_both(branch) => return,
            // A branch that moved is checked against its commit: anything may come after it.
            _ if !action.is_index_only() && self.undoable().is_none() => self.last_action = None,
            _ => {}
        }
        match action {
            GitAction::SkipCommit(OperationKind::Rebase) if self.undoes(UndoKind::Rebase) => {}
            GitAction::SkipCommit(OperationKind::Patch) if self.undoes(UndoKind::Patch) => {}
            // The rest of the series is still undone with the commits before it.
            GitAction::SkipCommit(_) if self.in_series() => {}
            GitAction::Abort(_) | GitAction::SkipCommit(_) => self.last_action = None,
            GitAction::Continue(_) | GitAction::KeepEmpty => {}
            _ => {
                if let Some(kind) = UndoKind::of(action) {
                    let undoable = self.new_undoable(kind, action);
                    self.last_action =
                        undoable.map(|undoable| LastAction::Moved(Box::new(undoable)));
                }
            }
        }
    }

    fn new_undoable(&self, kind: UndoKind, action: &GitAction) -> Option<Undoable> {
        let snapshot = self.snapshot()?;
        let (branch, before) = place(&snapshot.head)?;
        let commits = matches!(kind, UndoKind::Commit | UndoKind::Amend);
        // A commit that ends a merge has a second parent the index does not keep.
        if (before.is_none() && !commits) || (commits && snapshot.operation.is_some()) {
            return None;
        }
        if let GitAction::Amend { head, .. } = action
            && before.as_ref() != Some(head)
        {
            return None;
        }
        let others = match action {
            GitAction::RebaseInteractive { branches, .. } => branches
                .iter()
                .map(|(name, before)| (name.clone(), before.clone(), None))
                .collect(),
            _ => Vec::new(),
        };
        let message = match action {
            GitAction::Commit { message } => Some(message.clone()),
            GitAction::MoveHead { .. } => match &self.message_moves {
                Some(MessageMove::ComesBack(message)) => Some(message.clone()),
                _ => None,
            },
            _ => None,
        };
        Some(Undoable {
            kind,
            branch,
            before,
            after: None,
            others,
            message,
            kept: Kept::default(),
        })
    }

    /// Takes what git gave for the undo of the action that has just ended.
    pub(super) fn keep_for_undo(&mut self, action: &GitAction, kept: Kept) {
        match action {
            GitAction::Delete { branch, at } => {
                let there = match self.last_action.take() {
                    Some(LastAction::Branch { there, .. }) => there,
                    _ => None,
                };
                self.last_action = Some(LastAction::Branch {
                    here: Some(DeletedBranch {
                        name: branch.clone(),
                        at: at.clone(),
                        upstream: kept.upstream,
                    }),
                    there,
                });
                return;
            }
            GitAction::Discard { .. } | GitAction::DiscardLines { .. } => {
                if !kept.discarded.is_empty() {
                    self.last_action = Some(LastAction::Discard(kept.discarded));
                }
                return;
            }
            GitAction::ApplyPatch { patch, commits: 0 } => {
                self.last_action = Some(LastAction::Patch(patch.clone()));
                return;
            }
            GitAction::StashDrop { stash } => {
                self.last_action = Some(LastAction::Stash {
                    stash: stash.clone(),
                    message: kept.message.unwrap_or_default(),
                });
                return;
            }
            _ => {}
        }
        if let Some(LastAction::Moved(undoable)) = &mut self.last_action
            && let UndoKind::Reset(mode) = undoable.kind
            && undoable.after.is_none()
        {
            match kept.undoes(mode) {
                true => undoable.kept = kept,
                false => self.last_action = None,
            }
        }
    }

    /// Whether `branch` goes with the one just deleted on its remote.
    pub(super) fn deletes_both(&self, branch: &str) -> bool {
        matches!(
            &self.last_action,
            Some(LastAction::Branch { there: Some(there), .. })
                if there.also.as_deref() == Some(branch)
        )
    }

    /// The remote where the branch just deleted here was deleted too.
    pub(super) fn deleted_on(&self) -> Option<&str> {
        match &self.last_action {
            Some(LastAction::Branch {
                here: Some(_),
                there: Some(there),
            }) => Some(&there.remote),
            _ => None,
        }
    }

    /// Remembers a branch deleted on a remote, and the local one about to be with it.
    pub(super) fn keep_deleted_there(&mut self, name: &str, remote: &str, at: &CommitId) {
        let also = match self.queue.front() {
            Some(GitAction::Delete { branch, .. }) => Some(branch.clone()),
            _ => None,
        };
        self.last_action = Some(LastAction::Branch {
            here: None,
            there: Some(DeletedThere {
                name: name.to_owned(),
                remote: remote.to_owned(),
                at: at.clone(),
                also,
            }),
        });
    }

    /// Keeps the undo of a remote branch that could not be sent back: it can be tried again.
    pub(super) fn keep_restorable(&mut self, action: &GitAction) {
        if let GitAction::RestoreRemoteBranch { name, remote, at } = action {
            self.keep_deleted_there(name, remote, at);
        }
    }

    fn undoable(&self) -> Option<&Undoable> {
        match &self.last_action {
            Some(LastAction::Moved(undoable)) => Some(undoable),
            _ => None,
        }
    }

    /// Whether a success of `action` can be undone, to offer it in its message.
    pub(super) fn ends_undoable(&self, action: &GitAction) -> bool {
        let Some(last) = &self.last_action else {
            return false;
        };
        match (action, last) {
            (GitAction::DeleteTag { .. } | GitAction::DeleteRemoteTag { .. }, last) => {
                matches!(last, LastAction::Tag(_))
            }
            (GitAction::Delete { .. } | GitAction::DeleteRemoteBranch { .. }, last) => {
                matches!(last, LastAction::Branch { .. })
            }
            (GitAction::StashDrop { .. }, last) => matches!(last, LastAction::Stash { .. }),
            (GitAction::Discard { .. } | GitAction::DiscardLines { .. }, last) => {
                matches!(last, LastAction::Discard(_))
            }
            (GitAction::ApplyPatch { commits: 0, .. }, last) => {
                matches!(last, LastAction::Patch(_))
            }
            (GitAction::RemoveSubmodule { .. }, last) => matches!(last, LastAction::Submodule(_)),
            (_, LastAction::Moved(undoable)) => match action {
                GitAction::Continue(
                    OperationKind::Merge
                    | OperationKind::Squash
                    | OperationKind::CherryPick
                    | OperationKind::Revert,
                )
                | GitAction::SkipCommit(OperationKind::CherryPick | OperationKind::Revert)
                | GitAction::KeepEmpty => true,
                GitAction::Continue(OperationKind::Rebase)
                | GitAction::SkipCommit(OperationKind::Rebase) => undoable.kind == UndoKind::Rebase,
                GitAction::Continue(OperationKind::Patch)
                | GitAction::SkipCommit(OperationKind::Patch) => undoable.kind == UndoKind::Patch,
                _ => UndoKind::of(action).is_some(),
            },
            _ => false,
        }
    }

    /// Takes the new place of the branch once the action has ended; forgets it otherwise.
    pub(super) fn settle_undoable(&mut self) {
        let (Some(undoable), Some(snapshot)) = (self.undoable(), self.snapshot()) else {
            return;
        };
        if undoable.after.is_some() || self.is_acting() || snapshot.operation.is_some() {
            return;
        }
        let after = place(&snapshot.head)
            .filter(|(branch, after)| {
                // A hard reset may only erase changes.
                let moved = *after != undoable.before || undoable.kept.changes.is_some();
                *branch == undoable.branch && moved
            })
            .map(|(_, after)| after)
            .filter(|after| undoable.kind != UndoKind::Commit || self.follows(after, undoable));
        let Some(after) = after else {
            self.last_action = None;
            return;
        };
        let tip = |name: &str| {
            let mut refs = snapshot.refs.iter();
            refs.find(|r| r.kind == RefKind::LocalBranch && r.name == name)
                .map(|r| r.target.clone())
        };
        let moved: Vec<Tip> = undoable.others.iter().map(|o| tip(&o.0)).collect();
        if let Some(LastAction::Moved(undoable)) = &mut self.last_action {
            undoable.after = Some(after);
            for (other, now) in undoable.others.iter_mut().zip(moved) {
                other.2 = now;
            }
        }
    }

    /// Whether the new commit comes right after the one known before: another program may have
    /// made one in between, which Undo must not take back.
    fn follows(&self, after: &Tip, undoable: &Undoable) -> bool {
        let commits = self.snapshot().map_or(&[][..], |s| s.all_commits());
        let commit = commits.iter().find(|c| Some(&c.id) == after.as_ref());
        commit.is_some_and(|c| c.parents.first() == undoable.before.as_ref())
    }

    fn in_series(&self) -> bool {
        let operation = self.snapshot().and_then(|s| s.operation.as_ref());
        operation.is_some_and(|operation| operation.series.is_some())
    }

    fn undoes(&self, kind: UndoKind) -> bool {
        self.undoable().is_some_and(|u| u.kind == kind)
    }

    /// Puts back the other branches the action moved, after the current one.
    fn others_back(&self) -> Vec<GitAction> {
        let Some(undoable) = self.undoable() else {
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
        let undoable = self.undoable()?;
        let after = undoable.after.as_ref()?;
        let snapshot = self.snapshot()?;
        let current = place(&snapshot.head)
            .is_some_and(|(branch, tip)| branch == undoable.branch && tip == *after);
        if !current || snapshot.operation.is_some() {
            return None;
        }
        let pushed = after
            .as_ref()
            .is_some_and(|after| snapshot.is_pushed(after));
        let puts_again = undoable.kind == UndoKind::Uncommit;
        if puts_again || matches!(undoable.kind, UndoKind::Commit | UndoKind::Amend) {
            return (puts_again || !pushed).then(|| GitAction::MoveHead {
                branch: undoable.branch.clone(),
                from: after.clone(),
                to: undoable.before.clone(),
            });
        }
        let (after, before) = (after.as_ref()?, undoable.before.as_ref()?);
        if let UndoKind::Reset(mode) = undoable.kind {
            return Some(GitAction::UndoReset {
                branch: undoable.branch.clone(),
                from: after.clone(),
                to: before.clone(),
                mode,
                kept: undoable.kept.clone(),
            });
        }
        if !pushed {
            return Some(GitAction::UndoTo {
                branch: undoable.branch.clone(),
                from: after.clone(),
                to: before.clone(),
            });
        }
        // Shared already: a new commit undoes it, if the action made a single one.
        if matches!(undoable.kind, UndoKind::Rebase | UndoKind::Patch) {
            return None;
        }
        let commit = snapshot.commits.iter().find(|c| &c.id == after)?;
        if commit.parents.first() != Some(before) {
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
        match &self.last_action {
            Some(LastAction::Moved(_)) => self.undo_action().is_some(),
            last => last.is_some(),
        }
    }

    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        if !self.can_undo() {
            let text = t!("undo.nothing_text").into_owned();
            self.announce(t!("undo.nothing").into_owned(), text, cx);
            return;
        }
        let (action, others) = (self.undo_action(), self.others_back());
        self.undoing = self.last_action.clone();
        let action = match self.last_action.take() {
            Some(LastAction::Tag(tag)) => {
                let action = GitAction::RestoreTag {
                    name: tag.name.clone(),
                    object: tag.object.clone(),
                };
                self.undone = Some(Undone::Tag(tag));
                action
            }
            Some(LastAction::Discard(files)) => {
                self.undone = Some(Undone::Discard);
                GitAction::BringBack { files }
            }
            Some(LastAction::Patch(patch)) => {
                self.undone = Some(Undone::Patch);
                GitAction::TakePatchBack { patch }
            }
            Some(LastAction::Submodule(path)) => GitAction::RestoreSubmodule { path },
            Some(LastAction::Branch { here, there }) => {
                let there = there.map(|there| GitAction::RestoreRemoteBranch {
                    name: there.name,
                    remote: there.remote,
                    at: there.at,
                });
                match here {
                    Some(DeletedBranch { name, at, upstream }) => {
                        self.undone = Some(Undone::Branch(name.clone()));
                        self.queue.extend(there);
                        GitAction::RestoreBranch {
                            branch: name,
                            at,
                            upstream,
                        }
                    }
                    None => match there {
                        Some(there) => there,
                        None => return,
                    },
                }
            }
            Some(LastAction::Stash { stash, message }) => {
                self.undone = Some(Undone::Stash(message.clone()));
                GitAction::RestoreStash { stash, message }
            }
            Some(LastAction::Moved(undoable)) => {
                let Some(action) = action else {
                    return;
                };
                if !matches!(action, GitAction::Revert { .. }) {
                    let back = (undoable.kind, undoable.branch, undoable.before);
                    self.message_moves = undoable.message.map(|message| match back.0 {
                        UndoKind::Uncommit => MessageMove::Leaves(message),
                        _ => MessageMove::ComesBack(message),
                    });
                    self.undone = Some(Undone::Moved(back.0, back.1, back.2));
                    self.queue.extend(others);
                }
                action
            }
            None => return,
        };
        self.run_action(action, cx);
    }

    /// Title and text once it is back.
    pub(super) fn undone_message(&mut self) -> Option<(String, String)> {
        let (title, text) = match self.undone.take()? {
            Undone::Tag(tag) => {
                let text = match &tag.remote {
                    Some(remote) => t!("tag.restored_here", name = tag.name, remote = remote),
                    None => tag.name.clone().into(),
                };
                (t!("tag.done.restore"), text)
            }
            Undone::Branch(name) => (t!("undo.branch"), name.into()),
            Undone::Discard => (t!("undo.discard"), t!("undo.discard_text")),
            Undone::Patch => (t!("patch.back.done"), t!("patch.back.files")),
            Undone::Stash(message) => (t!("undo.stash"), message.into()),
            Undone::Moved(kind, branch, tip) => {
                let title = match kind {
                    UndoKind::CherryPick => t!("undo.cherry_pick"),
                    UndoKind::Revert => t!("undo.revert"),
                    UndoKind::Merge => t!("undo.merge"),
                    UndoKind::Rebase => t!("undo.rebase"),
                    UndoKind::Patch => t!("patch.back.done"),
                    UndoKind::Reset(ResetMode::Hard) => t!("undo.reset_hard"),
                    UndoKind::Reset(_) => t!("undo.reset"),
                    UndoKind::Commit => t!("undo.commit"),
                    UndoKind::Amend => t!("undo.amend"),
                    UndoKind::Uncommit => t!("undo.uncommit"),
                };
                let text = match tip {
                    Some(tip) => t!("undo.back", name = branch, sha = tip.short()),
                    None => t!("undo.no_commit", name = branch),
                };
                (title, text)
            }
        };
        Some((title.into_owned(), text.into_owned()))
    }

    pub(super) fn on_undo_last(&mut self, _: &UndoLast, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_last(cx);
    }
}
