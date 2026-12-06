use fluxio_core::{CommitId, GitRef, Head, ReadError, RefKind};

use crate::convert::{backend, commit_id, text};

pub fn head(repo: &gix::Repository) -> Result<Head, ReadError> {
    let head = repo.head().map_err(backend)?;
    let name = head
        .referent_name()
        .map(|n| text(n.shorten()))
        .unwrap_or_default();
    if head.is_unborn() {
        return Ok(Head::Unborn { name });
    }
    let target = commit_id(head.id().ok_or_else(|| backend(MissingHead))?);
    Ok(if head.is_detached() {
        Head::Detached { target }
    } else {
        Head::Branch { name, target }
    })
}

#[derive(Debug, thiserror::Error)]
#[error("HEAD has no target")]
struct MissingHead;

/// Local branches, remote branches, tags, then stashes (newest first).
pub fn refs(repo: &gix::Repository) -> Result<Vec<GitRef>, ReadError> {
    let platform = repo.references().map_err(backend)?;
    let mut locals = Vec::new();
    let mut remotes = Vec::new();
    let mut tags = Vec::new();
    for reference in platform.all().map_err(backend)? {
        // Like git, skip a ref that cannot be decoded instead of failing the whole list.
        let Ok(mut reference) = reference else {
            continue;
        };
        let full_name = text(reference.name().as_bstr());
        let Some(kind) = kind_of(&full_name) else {
            continue;
        };
        let Some(target) = peel_to_commit(&mut reference) else {
            continue;
        };
        let git_ref = GitRef {
            name: short_name(&full_name),
            full_name,
            kind,
            target,
        };
        match git_ref.kind {
            RefKind::LocalBranch => locals.push(git_ref),
            RefKind::RemoteBranch { .. } => remotes.push(git_ref),
            RefKind::Tag => tags.push(git_ref),
            RefKind::Stash => {}
        }
    }
    for list in [&mut locals, &mut remotes, &mut tags] {
        list.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let mut all = locals;
    all.append(&mut remotes);
    all.append(&mut tags);
    all.extend(stashes(repo)?);
    Ok(all)
}

/// Stash entries from the `refs/stash` reflog, `stash@{0}` first.
pub fn stashes(repo: &gix::Repository) -> Result<Vec<GitRef>, ReadError> {
    let Some(stash) = repo.try_find_reference("refs/stash").map_err(backend)? else {
        return Ok(Vec::new());
    };
    let mut log = stash.log_iter();
    let Some(lines) = log.rev().map_err(backend)? else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for (index, line) in lines.enumerate() {
        let Ok(line) = line else {
            continue;
        };
        entries.push(GitRef {
            name: format!("stash@{{{index}}}"),
            full_name: "refs/stash".into(),
            kind: RefKind::Stash,
            target: commit_id(line.new_oid),
        });
    }
    Ok(entries)
}

fn kind_of(full_name: &str) -> Option<RefKind> {
    if full_name.starts_with("refs/heads/") {
        Some(RefKind::LocalBranch)
    } else if let Some(rest) = full_name.strip_prefix("refs/remotes/") {
        let (remote, branch) = rest.split_once('/')?;
        (branch != "HEAD").then(|| RefKind::RemoteBranch {
            remote: remote.to_owned(),
        })
    } else if full_name.starts_with("refs/tags/") {
        Some(RefKind::Tag)
    } else {
        None
    }
}

fn short_name(full_name: &str) -> String {
    ["refs/heads/", "refs/remotes/", "refs/tags/"]
        .iter()
        .find_map(|prefix| full_name.strip_prefix(prefix))
        .unwrap_or(full_name)
        .to_owned()
}

/// Commit a ref leads to, following annotated tags; `None` if it is not a commit.
fn peel_to_commit(reference: &mut gix::Reference<'_>) -> Option<CommitId> {
    let id = reference.peel_to_id().ok()?;
    let object = id.object().ok()?;
    let commit = object.peel_to_commit().ok()?;
    Some(commit_id(commit.id))
}
