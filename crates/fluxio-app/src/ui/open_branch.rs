//! Opening a branch: a remote one whose local branch is on another commit asks what to do.

use fluxio_core::{GitRef, RefKind};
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
}

impl RepoView {
    /// Checks out a branch, or asks when the local one is not where the remote one is.
    pub fn open_branch(&mut self, git_ref: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        let is_busy = self.busy_worktree(git_ref).is_some();
        match self.twins(git_ref).filter(|_| !is_busy) {
            Some(_) if self.is_acting() => {}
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
        })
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

/// Where the remote branch is, and what can be done there.
pub(super) fn twins_text(twins: &Twins) -> impl IntoElement + use<> {
    let text = t!(
        "branch.twin.text",
        there = twins.there.name,
        sha = twins.there.target.short(),
        name = twins.here.name
    );
    div()
        .id("prompt-text")
        .test_support()
        .aria_label(text.clone().into_owned())
        .child(text.into_owned())
}

/// The answers about the local branch: checked out as it is, or put where the remote one is.
pub(super) fn twins_buttons(
    view: &RepoView,
    twins: &Twins,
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
    // Git resets nothing in the middle of a merge or a rebase.
    let look = match view.busy_reason() {
        Some(_) => Look::Off,
        None => Look::Plain,
    };
    let reset = button(
        "twin-reset",
        t!("reflog.back.menu", branch = name),
        look,
        cx,
        move |view: &mut RepoView, window, cx| view.reset_twin(&moved, window, cx),
    );
    checkout.into_iter().chain([reset]).collect()
}
