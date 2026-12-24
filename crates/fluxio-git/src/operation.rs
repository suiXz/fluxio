//! The merge, rebase, cherry-pick or revert git stopped in the middle of.

use std::path::Path;

use fluxio_core::{CommitId, Operation, OperationKind, Stop};
use gix::state::InProgress;

use crate::series::Sequence;

pub(crate) fn operation(repo: &gix::Repository) -> Option<Operation> {
    let sequence = Sequence::read(repo);
    let kind = match repo.state() {
        Some(InProgress::Merge) => OperationKind::Merge,
        Some(
            InProgress::Rebase | InProgress::RebaseInteractive | InProgress::ApplyMailboxRebase,
        ) => OperationKind::Rebase,
        Some(InProgress::CherryPick | InProgress::CherryPickSequence) => OperationKind::CherryPick,
        Some(InProgress::Revert | InProgress::RevertSequence) => OperationKind::Revert,
        // Between two commits of a series, only its list of commits is left.
        _ => sequence.as_ref()?.kind,
    };
    let git_dir = repo.git_dir();
    let step = match kind {
        OperationKind::Rebase => rebase_step(git_dir),
        _ => None,
    };
    let commit = match kind {
        OperationKind::CherryPick => head_file(git_dir, "CHERRY_PICK_HEAD"),
        OperationKind::Revert => head_file(git_dir, "REVERT_HEAD"),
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
    })
}

/// Git notes the commit to amend only when it stops on an `edit`.
fn edit_stop(repo: &gix::Repository) -> Option<Stop> {
    let amend = head_file(repo.git_dir(), "rebase-merge/amend")?;
    let head = repo.head_id().ok()?.detach().to_string();
    (amend.as_str() == head).then_some(Stop::Edit(amend))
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
    merge().or_else(apply)
}
