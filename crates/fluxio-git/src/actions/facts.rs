//! What each git action is and holds, for whoever checks it, runs it or shows it.

use fluxio_core::{CommitId, DiffSource, OperationKind};

use super::{GitAction, MergeMode, PullMode, WorktreeTarget};
use crate::delete_branches::Place;
use crate::finish_flow::{FinishFlow, FinishedFlow};
use crate::patch::PatchOf;

/// What Fluxio has to know about an action, besides how to run it.
#[derive(Default)]
pub(super) struct Facts<'a> {
    /// Names of branches, tags and remotes, checked before anything runs.
    pub names: Vec<&'a str>,
    /// Ids of commits, tags and stashes, checked before anything runs.
    pub ids: Vec<&'a CommitId>,
    /// What must still be as it was shown, checked before anything runs.
    pub seen: Option<Seen<'a>>,
    network: bool,
    /// It changes the remote.
    sends: bool,
    index_only: bool,
    series: bool,
    conflicts: Conflicts,
    checks_out: Option<&'a str>,
}

/// What the user was shown, and an action takes for granted.
pub(super) enum Seen<'a> {
    /// This branch is the current one.
    Current(&'a str),
    /// This branch is the current one, on this commit: none before the first one.
    CurrentAt(&'a str, Option<&'a CommitId>),
    /// This commit is the last one.
    Head(&'a CommitId),
    /// This branch, current or not, is on this commit.
    Branch(&'a str, &'a CommitId),
    /// This tag is on this object.
    Tag(&'a str, &'a CommitId),
    /// No tag has this name.
    NoTag(&'a str),
}

/// What an action leaves when it meets conflicts.
#[derive(Default, PartialEq)]
enum Conflicts {
    /// It never meets any.
    #[default]
    None,
    /// Files to resolve, and nothing else.
    Files,
    /// Files to resolve, and an operation to finish or to stop.
    Operation,
}

impl<'a> Facts<'a> {
    fn named(names: impl IntoIterator<Item = &'a String>) -> Self {
        Self {
            names: names.into_iter().map(String::as_str).collect(),
            ..Self::default()
        }
    }

    fn ids(mut self, ids: impl IntoIterator<Item = &'a CommitId>) -> Self {
        self.ids.extend(ids);
        self
    }

    fn seen(self, seen: Seen<'a>) -> Self {
        Self {
            seen: Some(seen),
            ..self
        }
    }

    fn network(self) -> Self {
        Self {
            network: true,
            ..self
        }
    }

    fn sends(self) -> Self {
        Self {
            sends: true,
            ..self.network()
        }
    }

    fn index_only(self) -> Self {
        Self {
            index_only: true,
            ..self
        }
    }

    fn conflicts(self, conflicts: Conflicts) -> Self {
        Self { conflicts, ..self }
    }

    fn checks_out(self, branch: &'a str) -> Self {
        Self {
            checks_out: Some(branch),
            ..self
        }
    }
}

impl GitAction {
    /// The one list of what every action is and holds. It names all their fields, without `..`:
    /// a new action or a new field does not compile until it has its place here.
    pub(super) fn facts(&self) -> Facts<'_> {
        match self {
            GitAction::Switch { branch } => Facts::named([branch]).checks_out(branch),
            GitAction::Track { branch, remote_ref } => {
                Facts::named([branch, remote_ref]).checks_out(branch)
            }
            GitAction::Create { branch, at, switch } => {
                let facts = Facts::named([branch]).ids([at]);
                match switch {
                    true => facts.checks_out(branch),
                    false => facts,
                }
            }
            GitAction::Rename { from, to } | GitAction::RenameRemote { from, to } => {
                Facts::named([from, to])
            }
            GitAction::Delete { branch, at } => Facts::named([branch])
                .ids([at])
                .seen(Seen::Branch(branch, at)),
            GitAction::DeleteBranches { branches } | GitAction::RestoreBranches { branches } => {
                let remotes = branches.iter().filter_map(|branch| match &branch.place {
                    Place::There { remote } => Some(remote),
                    // Only written in the settings, as values.
                    Place::Here { upstream: _ } => None,
                });
                let names = branches.iter().map(|branch| &branch.name);
                let sends = remotes.clone().next().is_some();
                let facts = Facts::named(names.chain(remotes));
                let facts = facts.ids(branches.iter().map(|branch| &branch.at));
                match sends {
                    true => facts.sends(),
                    false => facts,
                }
            }
            GitAction::SetUpstream { branch, upstream } => {
                Facts::named([branch].into_iter().chain(upstream))
            }
            GitAction::DeleteRemoteBranch {
                name,
                remote,
                expected: at,
            }
            | GitAction::RestoreRemoteBranch { name, remote, at } => {
                Facts::named([name, remote]).ids([at]).sends()
            }
            GitAction::RestoreBranch {
                branch,
                at,
                // Only written in the settings, as values.
                upstream: _,
            } => Facts::named([branch]).ids([at]),
            // An address comes after `--`: git never reads it as an option.
            GitAction::AddRemote { name, address: _ }
            | GitAction::SetRemoteAddress {
                name,
                address: _,
                push: _,
            }
            | GitAction::RemoveRemote { name } => Facts::named([name]),
            GitAction::Fetch { remote } => Facts::named(remote).network(),
            GitAction::Deepen { remote, whole: _ } => Facts::named([remote]).network(),
            // Folders are given on the input of git.
            GitAction::ChooseFolders { folders: _ } => Facts::default(),
            GitAction::Pull {
                branch,
                remote,
                upstream,
                mode,
                stash: _,
                accepted: _,
            } => {
                let facts = Facts::named([branch, remote, upstream])
                    .seen(Seen::Current(branch))
                    .network();
                match mode {
                    PullMode::FastForward => facts,
                    PullMode::Merge | PullMode::Rebase | PullMode::RebaseMerges => {
                        facts.conflicts(Conflicts::Operation)
                    }
                }
            }
            GitAction::Abort(_) => Facts::default(),
            // Its last step may be a push.
            GitAction::Continue(OperationKind::Flow) => {
                Facts::default().sends().conflicts(Conflicts::Operation)
            }
            GitAction::Continue(_) | GitAction::SkipCommit(_) | GitAction::KeepEmpty => {
                Facts::default().conflicts(Conflicts::Operation)
            }
            GitAction::CherryPick {
                commits,
                mainline: _,
            }
            | GitAction::Revert {
                commits,
                mainline: _,
            } => Facts {
                series: commits.len() > 1,
                ..Facts::default()
                    .ids(commits)
                    .conflicts(Conflicts::Operation)
            },
            GitAction::Merge {
                commit,
                mode: _,
                message: _,
            } => Facts::default()
                .ids([commit])
                .conflicts(Conflicts::Operation),
            GitAction::MoveBranch { branch, from, to } => Facts::named([branch])
                .ids([from, to])
                .seen(Seen::Branch(branch, from)),
            GitAction::UndoTo { branch, from, to }
            | GitAction::ResetBranch {
                branch,
                from,
                to,
                mode: _,
                replaced: _,
            }
            | GitAction::UndoReset {
                branch,
                from,
                to,
                mode: _,
                kept: _,
            } => Facts::named([branch])
                .ids([from, to])
                .seen(Seen::CurrentAt(branch, Some(from))),
            GitAction::MoveHead { branch, from, to } => Facts::named([branch])
                .ids(from)
                .ids(to)
                .seen(Seen::CurrentAt(branch, from.as_ref())),
            GitAction::Rebase { onto, autostash: _ } => {
                Facts::default().ids([onto]).conflicts(Conflicts::Operation)
            }
            GitAction::RebaseInteractive {
                onto,
                plan,
                branches,
                autostash: _,
            } => Facts::named(branches.iter().map(|(name, _)| name))
                .ids(branches.iter().map(|(_, id)| id))
                .ids(plan.steps.iter().map(|step| &step.commit))
                .ids([onto, &plan.base])
                .conflicts(Conflicts::Operation),
            GitAction::Push { branch, target } => {
                Facts::named([branch, &target.remote, &target.branch]).sends()
            }
            GitAction::ForcePush {
                branch,
                target,
                expected,
            } => Facts::named([branch, &target.remote, &target.branch])
                .ids(expected)
                .sends(),
            // The prefixes are no names: checked when it runs.
            GitAction::PrepareFlow { flow } => Facts::named([&flow.main, &flow.develop]),
            GitAction::FinishFlow(finish) => {
                let FinishFlow {
                    kind: _,
                    // Only shown: the branch is named in full.
                    name: _,
                    branch,
                    at,
                    into,
                    tag,
                    squash: _,
                    keep: _,
                    push,
                } = finish.as_ref();
                // What was seen is checked when it starts, not when it goes on.
                let names = into.iter().map(|(name, _)| name);
                let names = names.chain(tag.iter().map(|(name, _)| name)).chain(push);
                let facts = Facts::named(names.chain([branch]))
                    .ids(into.iter().map(|(_, id)| id))
                    .ids([at])
                    .conflicts(Conflicts::Operation);
                match push {
                    Some(_) => facts.sends(),
                    None => facts,
                }
            }
            GitAction::UndoFlow(finished) => {
                let FinishedFlow {
                    // Only shown.
                    kind: _,
                    name: _,
                    sent: _,
                    from,
                    moved,
                    tag,
                    deleted,
                } = finished.as_ref();
                let names = moved.iter().map(|moved| &moved.branch).chain([from]);
                let names = names.chain(tag.iter().map(|(name, _)| name));
                let ids = moved.iter().flat_map(|moved| [&moved.before, &moved.after]);
                Facts::named(names.chain(deleted.iter().map(|gone| &gone.branch)))
                    .ids(ids.chain(tag.iter().map(|(_, id)| id)))
                    .ids(deleted.iter().map(|gone| &gone.at))
            }
            // Files are given on the input of git, or after `--`.
            GitAction::Stage { paths: _ }
            | GitAction::Unstage { paths: _ }
            | GitAction::Patch {
                patch: _,
                reverse: _,
            } => Facts::default().index_only(),
            GitAction::Discard {
                changed: _,
                new: _,
                unkept: _,
            }
            | GitAction::DiscardLines {
                path: _,
                content: _,
                part: _,
            }
            | GitAction::RevertLines {
                path: _,
                content: _,
                part: _,
            }
            | GitAction::BringBack { files: _ }
            | GitAction::ResolveWhole {
                stage: _,
                keep: _,
                delete: _,
            }
            | GitAction::Unresolve { paths: _ } => Facts::default(),
            GitAction::Commit { message: _ }
            | GitAction::StashPush {
                message: _,
                paths: _,
            } => Facts::default(),
            GitAction::TakeVersion {
                commit,
                paths: _,
                replace: _,
            } => Facts::default().ids([commit]),
            GitAction::ExportPatch { what, to: _ } => Facts::default().ids(match what {
                PatchOf::Commits(commits) => commits.iter().collect(),
                PatchOf::Files { source, .. } => match source {
                    DiffSource::Commit(id) | DiffSource::Now { from: id, .. } => vec![id],
                    DiffSource::Between(base, target) => vec![base, target],
                    DiffSource::Working(_) => Vec::new(),
                },
                PatchOf::Uncommitted { .. } => Vec::new(),
            }),
            GitAction::ApplyPatch { patch: _, commits } => {
                Facts::default().conflicts(match commits {
                    0 => Conflicts::Files,
                    _ => Conflicts::Operation,
                })
            }
            GitAction::TakePatchBack { patch: _ } => Facts::default(),
            GitAction::SaveCopy {
                commit,
                path: _,
                to: _,
            } => Facts::default().ids([commit]),
            GitAction::Amend { message: _, head } => {
                Facts::default().ids([head]).seen(Seen::Head(head))
            }
            GitAction::StashApply { stash }
            | GitAction::TakeFromStash { stash, paths: _ }
            | GitAction::StashPop { stash } => {
                Facts::default().ids([stash]).conflicts(Conflicts::Files)
            }
            GitAction::StashDrop { stash }
            | GitAction::RenameStash { stash, name: _ }
            | GitAction::RestoreStash { stash, message: _ } => Facts::default().ids([stash]),
            GitAction::CreateTag {
                name,
                at,
                message: _,
            }
            | GitAction::RestoreTag { name, object: at } => {
                Facts::named([name]).ids([at]).seen(Seen::NoTag(name))
            }
            GitAction::DeleteTag { name, object } => Facts::named([name])
                .ids([object])
                .seen(Seen::Tag(name, object)),
            GitAction::Detach { tag, at } => Facts::named([tag]).ids([at]).checks_out(tag),
            GitAction::PushTag { name, remote } | GitAction::DeleteRemoteTag { name, remote } => {
                Facts::named([name, remote]).sends()
            }
            GitAction::PushTags { remote } => Facts::named([remote]).sends(),
            // The folder of a worktree is given in full: it starts with no dash.
            GitAction::AddWorktree { path: _, target } => match target {
                WorktreeTarget::Branch(name) => Facts::named([name]),
                WorktreeTarget::NewBranch { name, at } => Facts::named([name]).ids([at]),
                WorktreeTarget::Track { name, remote_ref } => Facts::named([name, remote_ref]),
                WorktreeTarget::Detached(at) => Facts::default().ids([at]),
            },
            GitAction::RemoveWorktree {
                path: _,
                force: _,
                locked: _,
            }
            // The reason follows its option: it can start with a dash.
            | GitAction::LockWorktree { path: _, reason: _ }
            | GitAction::UnlockWorktree { path: _ }
            | GitAction::PruneWorktrees => Facts::default(),
            // The folder of a submodule must be inside the repository: checked when it runs.
            // The ids are not the ones of commits: checked when it runs.
            GitAction::SendLargeFiles {
                remote,
                ids: _,
                in_hook: _,
            } => Facts::named([remote]).sends(),
            GitAction::PullLargeFiles => Facts::default().network(),
            GitAction::DownloadLargeFile {
                path: _,
                pointers: _,
            } => Facts::default().network(),
            GitAction::UpdateSubmodules { paths: _ } => Facts::default().network(),
            GitAction::AddSubmodule {
                url: _,
                path: _,
                branch,
            } => Facts::named(branch).network(),
            GitAction::ResolveSubmodule { path: _, commit } => Facts::default().ids([commit]),
            GitAction::SyncSubmodules
            | GitAction::RemoveSubmodule { path: _, force: _ }
            | GitAction::RestoreSubmodule { path: _ } => Facts::default(),
        }
    }

    /// Whether the action talks to a remote: it can be long, and can be stopped.
    pub fn uses_network(&self) -> bool {
        self.facts().network
    }

    /// Whether the action changes a remote.
    pub(super) fn sends(&self) -> bool {
        self.facts().sends
    }

    /// Whether git may sign what the action makes.
    pub(super) fn signs(&self) -> bool {
        self.can_go_unsigned() || self.facts().conflicts == Conflicts::Operation
    }

    /// The option that passes over the hooks which may refuse the action, when git has one.
    pub(super) fn hook_flag(&self) -> Option<&'static str> {
        let has_one = self.sends()
            || matches!(
                self,
                GitAction::Commit { .. }
                    | GitAction::Amend { .. }
                    | GitAction::Merge { .. }
                    | GitAction::Rebase { .. }
                    | GitAction::RebaseInteractive { .. }
            );
        has_one.then_some("--no-verify")
    }

    /// What to run, without hooks, to do all the same what this one refused; nothing when git
    /// cannot pass over it.
    pub fn despite(&self, hook: &str) -> Option<GitAction> {
        let is_about_commit = matches!(hook, "pre-commit" | "commit-msg");
        match self {
            GitAction::Commit { .. } | GitAction::Amend { .. } if is_about_commit => {
                Some(self.clone())
            }
            GitAction::Merge {
                mode: MergeMode::Squash,
                ..
            }
            | GitAction::Continue(OperationKind::Squash)
                if is_about_commit =>
            {
                Some(GitAction::Continue(OperationKind::Squash))
            }
            GitAction::Merge {
                mode: MergeMode::Squash,
                ..
            } => None,
            // It waits at the step refused.
            GitAction::FinishFlow(_) | GitAction::Continue(OperationKind::Flow)
                if is_about_commit || matches!(hook, "pre-merge-commit" | "pre-push") =>
            {
                Some(GitAction::Continue(OperationKind::Flow))
            }
            GitAction::FinishFlow(_) | GitAction::Continue(OperationKind::Flow) => None,
            // Git waits before the commit of the merge.
            GitAction::Merge { .. }
            | GitAction::Pull { .. }
            | GitAction::Continue(OperationKind::Merge)
                if is_about_commit || hook == "pre-merge-commit" =>
            {
                Some(GitAction::Continue(OperationKind::Merge))
            }
            GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. }
                if hook == "pre-rebase" =>
            {
                Some(self.clone())
            }
            _ if self.sends() && hook == "pre-push" => Some(self.clone()),
            _ => None,
        }
    }

    /// Whether the action, stopped by its signature, can run again as it is without one.
    pub fn can_go_unsigned(&self) -> bool {
        matches!(
            self,
            GitAction::Commit { .. }
                | GitAction::Amend { .. }
                | GitAction::CreateTag { .. }
                | GitAction::FinishFlow(_)
                | GitAction::Continue(_)
        )
    }

    /// Whether the action only changes the index.
    pub fn is_index_only(&self) -> bool {
        self.facts().index_only
    }

    /// Whether the action applies several commits, one after the other.
    pub fn is_series(&self) -> bool {
        self.facts().series
    }

    /// Whether the action may leave conflicts in the files.
    pub fn may_conflict(&self) -> bool {
        self.facts().conflicts != Conflicts::None
    }

    /// Whether its conflicts leave an operation to finish or to stop, unlike those of a stash.
    pub fn leaves_operation(&self) -> bool {
        self.facts().conflicts == Conflicts::Operation
    }

    /// Branch on which the repository is after the action, when it changes it.
    pub fn checks_out(&self) -> Option<&str> {
        self.facts().checks_out
    }
}
