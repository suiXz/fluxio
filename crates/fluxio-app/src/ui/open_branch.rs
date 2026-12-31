//! Opening a branch: a remote one whose local branch is on another commit asks what to do.

use fluxio_core::{CommitId, GitRef, RefKind};
use fluxio_git::actions::{GitAction, MergeMode};
use gpui_kit::{AnyElement, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::delete_branch::name_there;
use super::picking::Pick;
use super::repo_view::RepoView;
use crate::model::snapshot::RefLabel;

/// A remote branch, and the local one of the same name on another commit.
#[derive(Clone)]
pub(super) struct Twins {
    pub(super) there: GitRef,
    pub(super) here: GitRef,
    /// How many commits the local one lacks, when it has none of its own.
    behind: Option<usize>,
}

impl RepoView {
    /// Checks out a branch, or asks when the local one is not where the remote one is.
    pub fn open_branch(&mut self, git_ref: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        let is_busy = self.busy_worktree(git_ref).is_some();
        match self.twins(git_ref).filter(|_| !is_busy) {
            Some(_) if self.is_acting() || self.waits_for_history(cx) => {}
            Some(twins) => self.ask_twin(twins, window, cx),
            None => self.switch_to(git_ref, cx),
        }
    }

    /// Opens the branch a graph label names; a tag label does nothing.
    pub fn open_label(&mut self, label: &RefLabel, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(git_ref) = self.label_ref(label) {
            self.open_branch(&git_ref, window, cx);
        }
    }

    fn twins(&self, there: &GitRef) -> Option<Twins> {
        let (_, name) = name_there(there)?;
        let mut refs = self.snapshot()?.refs.iter();
        let here = refs.find(|r| r.kind == RefKind::LocalBranch && r.name == name)?;
        (here.target != there.target).then(|| Twins {
            there: there.clone(),
            here: here.clone(),
            behind: self.steps_to(&here.target, &there.target),
        })
    }

    /// How many commits lead from one to the other; none when the first has commits of its own.
    fn steps_to(&self, from: &CommitId, to: &CommitId) -> Option<usize> {
        let steps = self.count_only_in(to, from);
        (steps > 0 && self.count_only_in(from, to) == 0).then_some(steps)
    }

    /// Moves the current branch forward; git refuses if that would lose a commit or a change.
    pub(super) fn advance(&mut self, to: CommitId, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let action = GitAction::Merge {
            commit: to,
            mode: MergeMode::FastForwardOnly,
            message: String::new(),
        };
        self.run_action(action, cx);
    }

    /// Checks out the local branch, then brings it where the remote one is.
    pub(super) fn advance_twin(
        &mut self,
        twins: &Twins,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_acting() || self.busy_reason().is_some() {
            return;
        }
        self.close_prompt(cx);
        self.focus_center(window, cx);
        let pick = Pick::Advance(twins.there.target.clone());
        self.pick_on(&twins.here, pick, window, cx);
    }

    /// Leaves the question for the one of the reset, on the local branch.
    fn reset_twin(&mut self, twins: &Twins, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        self.close_prompt(cx);
        self.focus_center(window, cx);
        let pick = Pick::ResetHere(twins.there.target.clone());
        self.pick_on(&twins.here, pick, window, cx);
    }

    fn checkout_twin(&mut self, twins: &Twins, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        self.close_prompt(cx);
        self.focus_center(window, cx);
        self.switch_to(&twins.here, cx);
    }
}

impl Twins {
    /// Whether the local branch only has to move forward.
    pub(super) fn is_behind(&self) -> bool {
        self.behind.is_some()
    }
}

/// Where the remote branch is, and what can be done there.
pub(super) fn twins_text(twins: &Twins) -> impl IntoElement + use<> {
    let (there, name) = (&twins.there.name, &twins.here.name);
    let sha = twins.there.target.short();
    let text = match twins.behind {
        None => t!("branch.twin.text", there = there, sha = sha, name = name),
        Some(1) => t!(
            "branch.twin.behind.one",
            there = there,
            name = name,
            count = 1
        ),
        Some(count) => t!(
            "branch.twin.behind.other",
            there = there,
            name = name,
            count = count
        ),
    };
    div()
        .id("prompt-text")
        .test_support()
        .aria_label(text.clone().into_owned())
        .child(text.into_owned())
}

/// The answers about the local branch: checked out as it is, or put where the remote one is.
/// `is_named` once a name is typed: the main answer is then the new branch.
pub(super) fn twins_buttons(
    view: &RepoView,
    twins: &Twins,
    is_named: bool,
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let name = &twins.here.name;
    let (kept, moved) = (twins.clone(), twins.clone());
    let checkout = (!view.is_current_ref(&twins.here)).then(|| {
        button(
            "twin-checkout",
            t!("branch.twin.checkout", name = name),
            Look::Plain,
            cx,
            move |view: &mut RepoView, window, cx| view.checkout_twin(&kept, window, cx),
        )
    });
    // Git moves nothing in the middle of a merge or a rebase.
    let look = match view.busy_reason() {
        Some(_) => Look::Off,
        None if twins.is_behind() && !is_named => Look::Main,
        None => Look::Plain,
    };
    let to_remote = match twins.is_behind() {
        true => button(
            "twin-advance",
            t!("branch.twin.advance", name = name),
            look,
            cx,
            move |view: &mut RepoView, window, cx| view.advance_twin(&moved, window, cx),
        ),
        false => button(
            "twin-reset",
            t!("reflog.back.menu", branch = name),
            look,
            cx,
            move |view: &mut RepoView, window, cx| view.reset_twin(&moved, window, cx),
        ),
    };
    checkout.into_iter().chain([to_remote]).collect()
}
