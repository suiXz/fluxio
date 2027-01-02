//! Taking files out of a stash, which keeps them.

use std::collections::BTreeSet;

use fluxio_core::{ChangeArea, ChangeStatus, CommitId, FileChange, RefKind};
use fluxio_git::actions::{GitAction, GitFailure, GitProblem};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, Context, TestSupportExt, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Confirm, Prompt};
use super::repo_view::RepoView;
use super::working::{files_label, small_button};

/// The files chosen in the stash shown, and the ones taken from it.
#[derive(Clone, Debug, Default)]
pub(super) struct StashPicks {
    stash: Option<CommitId>,
    chosen: BTreeSet<String>,
    taken: BTreeSet<String>,
}

impl RepoView {
    /// The stash whose files are listed.
    pub(super) fn listed_stash(&self) -> Option<&CommitId> {
        if self.comparison().is_some() || self.has_several() {
            return None;
        }
        let shown = &self.detail()?.commit.id;
        let refs = &self.snapshot()?.refs;
        let is_stash = refs
            .iter()
            .any(|r| r.kind == RefKind::Stash && &r.target == shown);
        is_stash.then_some(shown)
    }

    fn stash_picks(&self) -> Option<&StashPicks> {
        let stash = self.listed_stash()?;
        let picks = &self.stash_picks;
        (picks.stash.as_ref() == Some(stash)).then_some(picks)
    }

    pub(super) fn is_picked_in_stash(&self, path: &str) -> bool {
        let picks = self.stash_picks();
        picks.is_some_and(|picks| picks.chosen.contains(path))
    }

    /// Chooses a file of the stash shown, or not any more; false when no stash is.
    pub(super) fn pick_in_stash(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let Some(stash) = self.listed_stash().cloned() else {
            return false;
        };
        let picks = self.picks_of(&stash);
        if !picks.chosen.remove(path) {
            picks.chosen.insert(path.to_owned());
        }
        cx.notify();
        true
    }

    fn picks_of(&mut self, stash: &CommitId) -> &mut StashPicks {
        if self.stash_picks.stash.as_ref() != Some(stash) {
            self.stash_picks = StashPicks {
                stash: Some(stash.clone()),
                ..Default::default()
            };
        }
        &mut self.stash_picks
    }

    /// Takes one file of the stash shown, or all the chosen ones.
    pub(super) fn take_from_stash(&mut self, only: Option<&str>, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let (Some(stash), Some(details)) = (self.listed_stash(), self.detail()) else {
            return;
        };
        let wanted = |change: &&FileChange| match only {
            Some(path) => change.path == path,
            None => self.is_picked_in_stash(&change.path),
        };
        // The old name of a renamed file goes away with it.
        let names = |change: &FileChange| [Some(change.path.clone()), change.old_path.clone()];
        let changes = details.changes.iter().filter(wanted);
        let action = GitAction::TakeFromStash {
            stash: stash.clone(),
            paths: changes.flat_map(names).flatten().collect(),
        };
        self.run_action(action, cx);
    }

    /// Notes the files that an action took from a stash.
    pub(super) fn note_taken(&mut self, action: &GitAction) {
        if let GitAction::TakeFromStash { stash, paths } = action {
            let picks = self.picks_of(stash);
            picks.chosen.clear();
            picks.taken.extend(paths.iter().cloned());
        }
    }

    /// Asks to put aside the changes that kept files from being taken from a stash; false when that
    /// is not what happened.
    pub(super) fn ask_to_stash_first(
        &mut self,
        action: &GitAction,
        failure: Option<&GitFailure>,
    ) -> bool {
        let problem = failure.and_then(|failure| failure.problem.as_ref());
        let (GitAction::TakeFromStash { .. }, Some(GitProblem::ChangedHere(files))) =
            (action, problem)
        else {
            return false;
        };
        let areas = [ChangeArea::Unstaged, ChangeArea::Staged];
        let changes = areas.iter().flat_map(|area| self.working.files(*area));
        let changes: Vec<&FileChange> = changes
            .filter(|change| files.contains(&change.path))
            .collect();
        // Git cannot put aside a file in conflict; Fluxio does not list an ignored one.
        let known = files
            .iter()
            .all(|path| changes.iter().any(|c| &c.path == path));
        if !known || changes.iter().any(|c| c.status == ChangeStatus::Conflicted) {
            return false;
        }
        let sum = |count: fn(&FileChange) -> u32| changes.iter().map(|c| count(c)).sum::<u32>();
        let title = match files.as_slice() {
            [path] => t!("stash.take.changed", path = path),
            files => t!("stash.take.changed_some", files = files_label(files.len())),
        };
        let text = t!(
            "stash.take.ask",
            added = sum(|change| change.additions),
            removed = sum(|change| change.deletions)
        );
        let confirm = Confirm {
            title: title.into_owned(),
            text: text.into_owned(),
            warning: None,
            button: t!("version.ask.confirm").into_owned(),
            lines: Vec::new(),
            actions: vec![
                GitAction::StashPush {
                    message: String::new(),
                    paths: self.stash_of(&changes).paths,
                },
                action.clone(),
            ],
            other: None,
        };
        self.working.stashing = files.len();
        self.prompt = Some(Prompt::Confirm(confirm));
        true
    }
}

/// Title and text once files are taken from a stash.
pub(super) fn taken_message(paths: &[String]) -> (String, String) {
    match paths {
        [path] => (
            t!("version.done").into_owned(),
            t!("stash.take.done", path = path).into_owned(),
        ),
        _ => (
            t!("stash.take.done_some").into_owned(),
            t!("stash.take.done_some_text").into_owned(),
        ),
    }
}

/// What ends the row of a file of a stash: a button to take it, or that it was.
pub(super) fn take_button(
    view: &RepoView,
    index: usize,
    path: &str,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    view.listed_stash()?;
    let taken = view.stash_picks().is_some_and(|p| p.taken.contains(path));
    let unstaged = view.working.files(ChangeArea::Unstaged);
    if taken && unstaged.iter().any(|change| change.path == path) {
        let text = t!("stash.take.taken");
        return Some(
            div()
                .id(("taken-from-stash", index))
                .test_support()
                .aria_label(text.clone())
                .flex_none()
                .text_xs()
                .text_color(cx.theme().success)
                .child(text)
                .into_any_element(),
        );
    }
    let file = path.to_owned();
    Some(small_button(
        ("take-from-stash", index).into(),
        t!("stash.take.label", path = path).into_owned(),
        t!("stash.take.button").into_owned(),
        cx,
        move |view, _, cx| view.take_from_stash(Some(&file), cx),
    ))
}

/// Takes all the chosen files, under the summary of a stash.
pub(super) fn take_chosen(view: &RepoView, cx: &Context<RepoView>) -> Option<AnyElement> {
    let count = view.stash_picks()?.chosen.len();
    let text = t!("stash.take.some", files = files_label(count));
    (count > 0).then(|| {
        small_button(
            "take-chosen-from-stash".into(),
            text.to_string(),
            text.into_owned(),
            cx,
            |view, _, cx| view.take_from_stash(None, cx),
        )
    })
}
