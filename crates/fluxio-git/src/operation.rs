//! The merge, rebase, cherry-pick or revert git stopped in the middle of.

use std::path::Path;

use fluxio_core::{CommitId, Operation, OperationKind, Stop};
use gix::diff::index::Action;
use gix::state::InProgress;
use gix::status::tree_index::TrackRenames;

use crate::actions::squashed_branch;
use crate::finish_flow::progress;
use crate::series::Sequence;

pub(crate) fn operation(repo: &gix::Repository) -> Option<Operation> {
    let started = started_by_git(repo);
    let kind = started.as_ref().map(|operation| operation.kind);
    let is_ours = matches!(
        kind,
        None | Some(OperationKind::Merge | OperationKind::Squash)
    );
    let Some(flow) = progress(repo.git_dir()).filter(|_| is_ours) else {
        return started;
    };
    Some(Operation {
        kind: OperationKind::Flow,
        step: Some(flow.step),
        commit: None,
        series: None,
        stopped: kind.is_none().then_some(Stop::Between),
        flow: Some(flow),
    })
}

fn started_by_git(repo: &gix::Repository) -> Option<Operation> {
    let sequence = Sequence::read(repo);
    let kind = match repo.state() {
        Some(InProgress::Merge) => OperationKind::Merge,
        Some(
            InProgress::Rebase | InProgress::RebaseInteractive | InProgress::ApplyMailboxRebase,
        ) => OperationKind::Rebase,
        Some(InProgress::ApplyMailbox) => OperationKind::Patch,
        Some(InProgress::CherryPick | InProgress::CherryPickSequence) => OperationKind::CherryPick,
        Some(InProgress::Revert | InProgress::RevertSequence) => OperationKind::Revert,
        // Between two commits of a series, only its list of commits is left.
        _ => match &sequence {
            Some(sequence) => sequence.kind,
            None if is_squashing(repo) => OperationKind::Squash,
            None => return None,
        },
    };
    let git_dir = repo.git_dir();
    let step = match kind {
        OperationKind::Rebase | OperationKind::Patch => rebase_step(git_dir),
        _ => None,
    };
    let commit = match kind {
        OperationKind::CherryPick => head_file(git_dir, "CHERRY_PICK_HEAD"),
        OperationKind::Revert => head_file(git_dir, "REVERT_HEAD"),
        OperationKind::Squash => squashed_branch(git_dir),
        OperationKind::Rebase => merge_made_again(git_dir),
        _ => None,
    };
    let sequence = sequence.filter(|sequence| sequence.kind == kind);
    let stopped = match kind {
        OperationKind::Rebase => edit_stop(repo),
        _ if commit.is_none() => sequence.as_ref().and_then(|sequence| sequence.stop(repo)),
        _ => None,
    };
    Some(Operation {
        kind,
        step,
        commit,
        series: sequence.map(|sequence| sequence.series(repo)),
        stopped,
        flow: None,
    })
}

/// Whether the changes of a branch wait for their commit. What git wrote then may outlive them.
fn is_squashing(repo: &gix::Repository) -> bool {
    if squashed_branch(repo.git_dir()).is_none() {
        return false;
    }
    let (Ok(index), Ok(tree)) = (repo.index_or_empty(), repo.head_tree_id_or_empty()) else {
        return false;
    };
    if index.entries().iter().any(|entry| entry.stage_raw() != 0) {
        return true;
    }
    let mut changed = false;
    let compared =
        repo.tree_index_status(&tree, &index, None, TrackRenames::Disabled, |_, _, _| {
            changed = true;
            Ok(Action::Break(()))
        });
    compared.is_ok() && changed
}

/// Git notes the commit to amend only when it stops on an `edit`.
fn edit_stop(repo: &gix::Repository) -> Option<Stop> {
    let amend = head_file(repo.git_dir(), "rebase-merge/amend")?;
    let head = repo.head_id().ok()?.detach().to_string();
    (amend.as_str() == head).then_some(Stop::Edit(amend))
}

/// The merge that a rebase is stopped on: git leaves the line it was at as the last one done.
fn merge_made_again(git_dir: &Path) -> Option<CommitId> {
    if !git_dir.join("MERGE_HEAD").exists() {
        return None;
    }
    let done = std::fs::read_to_string(git_dir.join("rebase-merge/done")).ok()?;
    let mut words = done.lines().last()?.split(' ');
    let is_merge = matches!(words.next(), Some("merge" | "m")) && words.next() == Some("-C");
    words.next().filter(|_| is_merge).map(CommitId::new)
}

/// Commits done and in all, when git also counts what is not a commit: a rebase that keeps merges.
fn commits_with_merges(git_dir: &Path) -> Option<(usize, usize)> {
    let read = |file: &str| std::fs::read_to_string(git_dir.join("rebase-merge").join(file)).ok();
    let (done, left) = (read("done")?, read("git-rebase-todo")?);
    if !done.lines().any(|line| line.starts_with("label ")) {
        return None;
    }
    let count = |text: &str| {
        let words = text.lines().filter_map(|line| line.split(' ').next());
        let commits = ["pick", "merge", "edit", "reword", "squash", "fixup"];
        words.filter(|word| commits.contains(word)).count()
    };
    Some((count(&done), count(&done) + count(&left)))
}

fn head_file(git_dir: &Path, name: &str) -> Option<CommitId> {
    let text = std::fs::read_to_string(git_dir.join(name)).ok()?;
    let id = text.trim();
    (!id.is_empty()).then(|| CommitId::new(id))
}

/// Where git keeps it depends on how the rebase was started.
fn rebase_step(git_dir: &Path) -> Option<(usize, usize)> {
    let number = |dir: &str, file: &str| {
        let text = std::fs::read_to_string(git_dir.join(dir).join(file)).ok()?;
        text.trim().parse::<usize>().ok()
    };
    let merge = || {
        Some((
            number("rebase-merge", "msgnum")?,
            number("rebase-merge", "end")?,
        ))
    };
    let apply = || {
        Some((
            number("rebase-apply", "next")?,
            number("rebase-apply", "last")?,
        ))
    };
    commits_with_merges(git_dir).or_else(merge).or_else(apply)
}
