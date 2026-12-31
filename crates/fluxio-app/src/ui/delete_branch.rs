//! Asks before deleting a branch, here or on its remote, with the commits that would be lost.

use fluxio_core::{GitRef, RefKind};
use fluxio_git::actions::{GitAction, PushReport};
use gpui_kit::{Context, Window};
use rust_i18n::t;

use super::branch_actions::{Confirm, listed};
use super::repo_view::RepoView;
use crate::model::commits::Picked;

/// A second button, and the commits it loses.
struct Both<'a> {
    button: String,
    actions: Vec<GitAction>,
    lost: Picked<'a>,
}

/// What to say of the commits no other branch has, and their list.
fn losses(lost: &Picked, both: Option<&Both>) -> (Option<String>, Vec<String>) {
    let alone = match lost.len() {
        0 => None,
        1 => Some(t!("branch.delete.lost.one", count = 1).into_owned()),
        count => Some(t!("branch.delete.lost.other", count = count).into_owned()),
    };
    let Some(both) = both.filter(|both| both.lost.len() > lost.len()) else {
        return (alone, listed(lost));
    };
    let button = both.button.as_str();
    let more = match both.lost.len() {
        1 => t!("branch.remote.lost_with.one", count = 1, button = button),
        count => t!(
            "branch.remote.lost_with.other",
            count = count,
            button = button
        ),
    };
    let said: Vec<String> = alone.into_iter().chain([more.into_owned()]).collect();
    (Some(said.join("\n")), listed(&both.lost))
}

/// The name a remote branch has there.
pub(super) fn name_there(git_ref: &GitRef) -> Option<(&str, &str)> {
    let RefKind::RemoteBranch { remote } = &git_ref.kind else {
        return None;
    };
    let name = git_ref.name.strip_prefix(remote.as_str())?;
    Some((remote, name.strip_prefix('/')?))
}

fn delete_there(git_ref: &GitRef) -> Option<GitAction> {
    let (remote, name) = name_there(git_ref)?;
    Some(GitAction::DeleteRemoteBranch {
        name: name.to_owned(),
        remote: remote.to_owned(),
        expected: git_ref.target.clone(),
    })
}

fn delete_here(git_ref: &GitRef) -> GitAction {
    GitAction::Delete {
        branch: git_ref.name.clone(),
        at: git_ref.target.clone(),
    }
}

impl RepoView {
    /// Whether a remote branch is the one its remote refuses to lose.
    pub(super) fn is_default_on_remote(&self, git_ref: &GitRef) -> bool {
        let remotes = self.snapshot().map_or(&[][..], |s| &s.remotes);
        name_there(git_ref).is_some_and(|(remote, name)| {
            let mut remotes = remotes.iter().filter(|r| r.name == remote);
            remotes.any(|r| r.default_branch.as_deref() == Some(name))
        })
    }

    /// The local branch and the remote one of the same name that it follows. One that follows a
    /// branch of another name was only started from it.
    fn pair(&self, is_it: impl Fn(&GitRef) -> bool) -> Option<(&GitRef, &GitRef)> {
        let snapshot = self.snapshot()?;
        let remotes = snapshot.refs.iter();
        let mut remotes = remotes.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
        remotes.find_map(|there| {
            let (_, name) = name_there(there)?;
            let mut refs = snapshot.refs.iter();
            let here = refs.find(|r| r.kind == RefKind::LocalBranch && r.name == name)?;
            let upstream = snapshot.branch_state(name)?.tracking.upstream.as_ref()?;
            let follows = upstream.full_name == there.full_name;
            (follows && (is_it(here) || is_it(there))).then_some((here, there))
        })
    }

    /// The remote branch of the same name that goes with this one, when its remote may lose it.
    pub(super) fn remote_of_same_name(&self, here: &GitRef) -> Option<&GitRef> {
        let (_, there) = self.pair(|r| r.full_name == here.full_name)?;
        (!self.is_default_on_remote(there)).then_some(there)
    }

    /// Deletes both, the remote one first: if it cannot be, the other one stays.
    fn both(&self, git_ref: &GitRef) -> Option<Both<'_>> {
        let (here, there) = self.pair(|r| r.full_name == git_ref.full_name)?;
        let is_used = self.is_current_ref(here) || self.busy_worktree(here).is_some();
        if is_used || self.is_default_on_remote(there) {
            return None;
        }
        let (remote, _) = name_there(there)?;
        Some(Both {
            button: t!("branch.remote.both", remote = remote).into_owned(),
            actions: vec![delete_there(there)?, delete_here(here)],
            lost: self
                .snapshot()?
                .only_on(&[&here.full_name, &there.full_name]),
        })
    }

    /// Asks before deleting a local branch: here only, or on its remote too.
    pub fn ask_delete(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits_for_history(cx) {
            return;
        }
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let mut refs = snapshot.refs.iter();
        let is_it = |r: &&GitRef| r.kind == RefKind::LocalBranch && r.name == branch;
        let Some(git_ref) = refs.find(is_it) else {
            return;
        };
        let (lost, both) = (snapshot.only_on(&[&git_ref.full_name]), self.both(git_ref));
        let (warning, lines) = losses(&lost, both.as_ref());
        let button = match (&both, lost.is_empty()) {
            (Some(_), _) => t!("branch.delete.here"),
            (None, true) => t!("branch.delete.confirm"),
            (None, false) => t!("branch.delete.anyway"),
        };
        let confirm = Confirm {
            warning,
            lines,
            title: t!("branch.delete.title", name = branch).into_owned(),
            text: t!("branch.delete.text").into_owned(),
            button: button.into_owned(),
            actions: vec![delete_here(git_ref)],
            other: both.map(|both| (both.button, both.actions)),
        };
        self.ask(confirm, window, cx);
    }

    /// Asks before deleting a branch on its remote, and here too when a local one goes with it.
    pub(super) fn ask_delete_on_remote(
        &mut self,
        git_ref: &GitRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waits_for_history(cx) {
            return;
        }
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Some(((remote, name), delete)) = name_there(git_ref).zip(delete_there(git_ref)) else {
            return;
        };
        let (lost, both) = (snapshot.only_on(&[&git_ref.full_name]), self.both(git_ref));
        let (warning, lines) = losses(&lost, both.as_ref());
        let confirm = Confirm {
            warning,
            lines,
            title: t!("branch.remote.title", name = name, remote = remote).into_owned(),
            text: t!("branch.remote.text").into_owned(),
            button: t!("branch.remote.confirm", remote = remote).into_owned(),
            actions: vec![delete],
            other: both.map(|both| (both.button, both.actions)),
        };
        self.ask(confirm, window, cx);
    }

    /// What to say once a branch is deleted on its remote; nothing before its local one is too.
    pub(super) fn remote_deleted(
        &mut self,
        action: &GitAction,
        report: &PushReport,
    ) -> Option<(String, String)> {
        let GitAction::DeleteRemoteBranch {
            name,
            remote,
            expected,
        } = action
        else {
            return None;
        };
        let full = format!("{remote}/{name}");
        let text = match report.absent.is_empty() {
            true => {
                self.keep_deleted_there(name, remote, expected);
                if self.deletes_both(name) {
                    return None;
                }
                t!("branch.remote.was", name = full, sha = expected.short())
            }
            false => t!("branch.remote.absent", name = name, remote = remote),
        };
        let title = t!("branch.remote.done", remote = remote);
        Some((title.into_owned(), text.into_owned()))
    }
}
