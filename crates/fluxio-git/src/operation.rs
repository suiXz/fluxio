//! The merge or rebase git stopped in the middle of.

use std::path::Path;

use fluxio_core::{Operation, OperationKind};
use gix::state::InProgress;

pub(crate) fn operation(repo: &gix::Repository) -> Option<Operation> {
    let kind = match repo.state()? {
        InProgress::Merge => OperationKind::Merge,
        InProgress::Rebase | InProgress::RebaseInteractive | InProgress::ApplyMailboxRebase => {
            OperationKind::Rebase
        }
        _ => return None,
    };
    let step = match kind {
        OperationKind::Merge => None,
        OperationKind::Rebase => rebase_step(repo.git_dir()),
    };
    Some(Operation { kind, step })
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
