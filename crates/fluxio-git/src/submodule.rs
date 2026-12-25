//! The submodules of a repository and what their folders hold, read with gitoxide.

use std::path::Path;

use fluxio_core::{CommitId, ReadError, Submodule, SubmoduleLog};
use gix::bstr::{BStr, ByteSlice};
use gix::index::entry::{Mode, Stage};
use gix::submodule::config::Ignore;

use crate::convert::{commit_id, object_id, text};
use crate::walk::read_commit;
use crate::working::{SearchPath, make_safe};

/// Most commits listed on each side of a change of submodule.
const LOG_LIMIT: usize = 200;

/// Most commits counted on each side when a submodule is not on its expected commit.
const COUNT_LIMIT: usize = 10_000;

fn fail(err: impl std::fmt::Display) -> ReadError {
    ReadError::Backend(err.to_string().into())
}

/// Every submodule the repository declares, by path; one that cannot be read is skipped.
pub fn submodules(
    repo: &gix::Repository,
    terminal: SearchPath,
) -> Result<Vec<Submodule>, ReadError> {
    let Some(modules) = repo.submodules().map_err(fail)? else {
        return Ok(Vec::new());
    };
    let index = repo.index_or_empty().map_err(fail)?;
    let mut list: Vec<Submodule> = modules
        .filter_map(|module| read(&module, &index, terminal).ok())
        .collect();
    list.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(list)
}

fn read(
    module: &gix::Submodule<'_>,
    index: &gix::index::State,
    terminal: SearchPath,
) -> Result<Submodule, ReadError> {
    let path = text(&module.path().map_err(fail)?);
    let state = module.state().map_err(fail)?;
    let work_dir = module.work_dir().map_err(fail)?;
    let missing = work_dir.as_deref().is_some_and(|dir| !dir.exists());
    let (expected, conflict) = recorded(index, path.as_bytes().as_bstr());
    let opened = if state.worktree_checkout {
        module.open().ok().flatten()
    } else {
        None
    };
    let current = opened
        .as_ref()
        .and_then(|sub| sub.head_id().ok())
        .map(|id| commit_id(id.detach()));
    let ignored = matches!(module.ignore(), Ok(Some(Ignore::All | Ignore::Dirty)));
    let modified = !ignored
        && opened
            .as_ref()
            .is_some_and(|sub| has_changes(sub.clone(), terminal));
    let relation = match (&opened, &expected, &current) {
        (Some(sub), Some(expected), Some(current)) => relation(sub, expected, current),
        _ => None,
    };
    Ok(Submodule {
        name: text(module.name()),
        url: module
            .url()
            .map(|url| url.to_bstring().to_string())
            .unwrap_or_default(),
        branch: branch(module),
        path,
        expected,
        current,
        initialized: opened.is_some(),
        missing,
        modified,
        conflict,
        relation,
    })
}

/// Commit the index records at `path` (our side during a conflict), and whether it is in conflict.
fn recorded(index: &gix::index::State, path: &BStr) -> (Option<CommitId>, bool) {
    let commit = |stage| {
        index
            .entry_by_path_and_stage(path, stage)
            .filter(|entry| entry.mode == Mode::COMMIT)
            .map(|entry| commit_id(entry.id))
    };
    let conflict = [Stage::Base, Stage::Ours, Stage::Theirs]
        .into_iter()
        .any(|stage| index.entry_by_path_and_stage(path, stage).is_some());
    match conflict {
        true => (commit(Stage::Ours), true),
        false => (commit(Stage::Unconflicted), false),
    }
}

fn branch(module: &gix::Submodule<'_>) -> Option<String> {
    use gix::submodule::config::Branch;
    match module.branch().ok().flatten()? {
        Branch::Name(name) => Some(text(&name)),
        Branch::CurrentInSuperproject => Some(".".into()),
    }
}

/// Whether the submodule has staged, changed or new files.
fn has_changes(mut sub: gix::Repository, terminal: SearchPath) -> bool {
    if make_safe(&mut sub, terminal).is_err() {
        return false;
    }
    let Ok(status) = sub.status(gix::progress::Discard) else {
        return false;
    };
    let Ok(mut changes) = status.into_iter(None) else {
        return false;
    };
    changes.next().is_some()
}

/// Commits of `current` not in `expected`, then the other way round.
fn relation(
    sub: &gix::Repository,
    expected: &CommitId,
    current: &CommitId,
) -> Option<(usize, usize)> {
    let count = |from: &CommitId, not: &CommitId| -> Option<usize> {
        let walk = walk(sub, from, not)?;
        Some(walk.take(COUNT_LIMIT).count())
    };
    Some((count(current, expected)?, count(expected, current)?))
}

/// Commits reachable from `from` and not from `not`, newest first; none when one is missing.
fn walk<'a>(
    sub: &'a gix::Repository,
    from: &CommitId,
    not: &CommitId,
) -> Option<impl Iterator<Item = gix::ObjectId> + 'a> {
    let (from, not) = (object_id(from)?, object_id(not)?);
    sub.find_commit(from).ok()?;
    sub.find_commit(not).ok()?;
    let walk = sub.rev_walk([from]).with_hidden([not]).all().ok()?;
    Some(walk.map_while(Result::ok).map(|info| info.id))
}

/// Commits between two commits of the submodule at `path`; none when it lacks one of them.
pub fn log(
    repo: &gix::Repository,
    path: &str,
    from: &CommitId,
    to: &CommitId,
) -> Result<Option<SubmoduleLog>, ReadError> {
    let Some(sub) = open(repo, path)? else {
        return Ok(None);
    };
    let list = |from: &CommitId, not: &CommitId| -> Result<Option<Vec<_>>, ReadError> {
        let Some(walk) = walk(&sub, from, not) else {
            return Ok(None);
        };
        let ids: Vec<_> = walk.take(LOG_LIMIT).collect();
        let commits = ids.into_iter().map(|id| read_commit(&sub, id));
        commits.collect::<Result<Vec<_>, _>>().map(Some)
    };
    let (Some(ahead), Some(behind)) = (list(to, from)?, list(from, to)?) else {
        return Ok(None);
    };
    Ok(Some(SubmoduleLog { ahead, behind }))
}

/// The repository of the submodule at `path`, when it is cloned here.
fn open(repo: &gix::Repository, path: &str) -> Result<Option<gix::Repository>, ReadError> {
    let Some(modules) = repo.submodules().map_err(fail)? else {
        return Ok(None);
    };
    for module in modules {
        if module.path().is_ok_and(|p| p.as_bytes() == path.as_bytes()) {
            return Ok(module.open().ok().flatten());
        }
    }
    Ok(None)
}

/// Whether `folder` is the work tree of a submodule: its `.git` file points into a `modules` folder.
pub fn is_submodule_folder(folder: &Path) -> bool {
    let Ok(link) = std::fs::read_to_string(folder.join(".git")) else {
        return false;
    };
    let target = link.trim().trim_start_matches("gitdir:").trim();
    Path::new(target)
        .components()
        .any(|part| part.as_os_str() == "modules")
}
