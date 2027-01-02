//! Taking a file as it is in a commit, or as it was before it.

use fluxio_core::{ChangeArea, ChangeStatus, Commit, CommitId, FileChange, FileRevision};
use fluxio_git::actions::{GitAction, GitFailure, GitProblem};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Context, WeakEntity, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Confirm, Prompt};
use super::repo_view::RepoView;

/// Where a version of a file is, or why there is none.
type Place = Result<(CommitId, String), String>;

/// The two versions of a file that a row of the side panel stands for.
#[derive(Clone, Debug)]
pub(super) struct FileVersions {
    this: Place,
    before: Place,
    /// The commits of each, as shown: the same one, unless two are compared.
    names: [String; 2],
    compared: bool,
}

/// The version being taken, to say so once it is.
#[derive(Clone, Debug)]
pub(super) struct Taking {
    path: String,
    /// The commit as shown, and whether the file is taken from before it.
    name: String,
    before: bool,
    /// The name was not on disk any more.
    comes_back: bool,
    /// The last commit has the same content.
    pub same: bool,
}

impl FileVersions {
    /// The menu entries; one that cannot be used says why.
    pub fn menu(&self, menu: PopupMenu, view: &WeakEntity<RepoView>) -> PopupMenu {
        let [this, before] = &self.names;
        let entries = [
            (t!("version.take"), &self.this, this, false),
            (
                t!("version.take_before"),
                &self.before,
                before,
                !self.compared,
            ),
        ];
        entries.into_iter().fold(menu, |menu, entry| {
            let (label, place, name, before) = entry;
            menu.item(match place {
                Err(reason) => refused(label.into_owned(), reason.clone()),
                Ok((commit, path)) => {
                    let (view, commit) = (view.clone(), commit.clone());
                    let (path, name) = (path.clone(), name.clone());
                    PopupMenuItem::new(label).on_click(move |_, _, cx: &mut App| {
                        let _ = view.update(cx, |view, cx| {
                            view.take_version(&commit, &path, &name, before, cx)
                        });
                    })
                }
            })
        })
    }
}

/// A greyed entry with its reason.
pub(super) fn refused(label: String, reason: String) -> PopupMenuItem {
    let spoken = format!("{label} — {reason}");
    let item = PopupMenuItem::element(move |_, cx| {
        div()
            .flex()
            .gap_4()
            .child(div().flex_1().child(label.clone()))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(reason.clone()),
            )
    });
    item.accessibility_label(spoken).disabled(true)
}

/// The versions of a file that `commit` changed: in it, and in its first parent.
fn versions_of(
    commit: &Commit,
    status: ChangeStatus,
    path: &str,
    old_path: Option<&str>,
) -> FileVersions {
    let added = || t!("version.added").into_owned();
    let parent = commit
        .parents
        .first()
        .filter(|_| status != ChangeStatus::Added);
    let sha = commit.id.short().to_owned();
    FileVersions {
        this: match status {
            ChangeStatus::Deleted => Err(t!("version.deleted").into_owned()),
            _ => Ok((commit.id.clone(), path.to_owned())),
        },
        before: parent
            .map(|parent| (parent.clone(), old_path.unwrap_or(path).to_owned()))
            .ok_or_else(added),
        names: [sha.clone(), sha],
        compared: false,
    }
}

impl RepoView {
    /// The versions of a file listed in the side panel; none for a submodule, nor for
    /// several commits: what they change together is in none of them.
    pub(super) fn listed_versions(&self, change: &FileChange) -> Option<FileVersions> {
        let Some(comparison) = self.comparison() else {
            if self.has_several() {
                return None;
            }
            return self.versions_in(&self.detail()?.commit, change);
        };
        if self.is_submodule(&change.path) {
            return None;
        }
        let place = |commit: &Option<CommitId>, path: &String, absent| match commit {
            Some(_) if change.status == absent => Err(t!("version.absent").into_owned()),
            Some(commit) => Ok((commit.clone(), path.clone())),
            None => Err(t!("version.on_disk").into_owned()),
        };
        let old_path = change.old_path.as_ref().unwrap_or(&change.path);
        Some(FileVersions {
            this: place(&comparison.target, &change.path, ChangeStatus::Deleted),
            before: place(&comparison.base, old_path, ChangeStatus::Added),
            names: [
                comparison.target_label.clone(),
                comparison.base_label.clone(),
            ],
            compared: true,
        })
    }

    pub(super) fn versions_in(&self, commit: &Commit, change: &FileChange) -> Option<FileVersions> {
        let old_path = change.old_path.as_deref();
        let versions = versions_of(commit, change.status, &change.path, old_path);
        (!self.is_submodule(&change.path)).then_some(versions)
    }

    /// The versions of a file at a commit of its history, newest first.
    pub(super) fn revision_versions(
        &self,
        revisions: &[FileRevision],
        index: usize,
    ) -> Option<FileVersions> {
        let revision = revisions.get(index)?;
        // Before a renaming, the file has the name of the commit below.
        let renamed = revision.status == ChangeStatus::Renamed;
        let older = revisions.get(index + 1).filter(|_| renamed);
        let old_path = older.map(|older| older.path.as_str());
        let versions = versions_of(&revision.commit, revision.status, &revision.path, old_path);
        (!self.is_submodule(&revision.path)).then_some(versions)
    }

    /// Puts a file on disk as it is in `commit`; `name` is the commit shown, which comes after it
    /// when `before` is set. Changes in the way are asked about: git looks for them.
    pub(super) fn take_version(
        &mut self,
        commit: &CommitId,
        path: &str,
        name: &str,
        before: bool,
        cx: &mut Context<Self>,
    ) {
        if self.is_acting() {
            return;
        }
        self.working.taking = Some(Taking {
            path: path.to_owned(),
            name: name.to_owned(),
            before,
            comes_back: self.path().join(path).symlink_metadata().is_err(),
            same: false,
        });
        let action = GitAction::TakeVersion {
            commit: commit.clone(),
            paths: vec![path.to_owned()],
            replace: false,
        };
        self.run_action(action, cx);
    }

    /// Asks what becomes of the changes that kept a version from being taken; false when that is
    /// not what happened.
    pub(super) fn ask_to_replace(
        &mut self,
        action: &GitAction,
        failure: Option<&GitFailure>,
    ) -> bool {
        let GitAction::TakeVersion { commit, paths, .. } = action else {
            return false;
        };
        let problem = failure.and_then(|failure| failure.problem.as_ref());
        let (Some(GitProblem::ChangedHere(_)), Some(taking)) = (problem, &self.working.taking)
        else {
            return false;
        };
        let title = match taking.before {
            true => t!(
                "version.ask.title_before",
                path = taking.path,
                name = taking.name
            ),
            false => t!(
                "version.ask.title_in",
                path = taking.path,
                name = taking.name
            ),
        };
        let areas = [ChangeArea::Unstaged, ChangeArea::Staged];
        let changes: Vec<&FileChange> = areas
            .iter()
            .flat_map(|area| self.working.files(*area))
            .filter(|change| change.path == taking.path)
            .collect();
        let sum = |count: fn(&FileChange) -> u32| changes.iter().map(|c| count(c)).sum::<u32>();
        // Fluxio does not list an ignored file.
        let known = changes
            .first()
            .filter(|change| !change.is_binary && !change.is_missing);
        let what = match known {
            Some(_) => t!(
                "version.ask.changes",
                added = sum(|change| change.additions),
                removed = sum(|change| change.deletions)
            ),
            None => t!("version.ask.unknown"),
        };
        let take = |replace| GitAction::TakeVersion {
            commit: commit.clone(),
            paths: paths.clone(),
            replace,
        };
        let conflict = |change: &&FileChange| change.status == ChangeStatus::Conflicted;
        let can_stash = self.has_commit() && !changes.iter().any(conflict);
        let replace = t!("version.ask.replace").into_owned();
        let title = title.into_owned();
        let confirm = match can_stash {
            true => Confirm {
                title,
                text: format!("{what} {}", t!("version.ask.stash")),
                warning: None,
                button: t!("version.ask.confirm").into_owned(),
                lines: Vec::new(),
                actions: vec![
                    GitAction::StashPush {
                        message: String::new(),
                        paths: match changes.first() {
                            Some(change) => self.stash_of(&[*change]).paths,
                            None => paths.clone(),
                        },
                    },
                    take(false),
                ],
                other: Some((replace, vec![take(true)])),
            },
            false => Confirm {
                title,
                text: what.into_owned(),
                warning: Some(t!("version.ask.lost").into_owned()),
                button: replace,
                lines: Vec::new(),
                actions: vec![take(true)],
                other: None,
            },
        };
        self.working.stashing = 1;
        self.prompt = Some(Prompt::Confirm(confirm));
        true
    }

    /// Title and text once the version is there.
    pub(super) fn taken_message(&self) -> Option<(String, String)> {
        let Taking {
            path,
            name,
            before,
            comes_back,
            same,
        } = self.working.taking.as_ref()?;
        if *same {
            let text = t!("version.same", path = path);
            return Some((t!("version.done").into_owned(), text.into_owned()));
        }
        let text = match before {
            true => t!("version.as_before", path = path, name = name),
            false => t!("version.as_in", path = path, name = name),
        };
        let text = match comes_back {
            true => format!("{text} {}", t!("version.old_name")),
            false => text.into_owned(),
        };
        Some((t!("version.done").into_owned(), text))
    }
}
