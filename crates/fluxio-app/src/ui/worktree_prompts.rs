//! Locks a worktree, or deletes it, with its branch when asked.

use std::path::PathBuf;

use fluxio_core::{CommitId, Worktree};
use fluxio_git::actions::GitAction;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::{Context, Entity, Subscription, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};

use super::form;
use super::notifications::home_path;
use super::repo_view::RepoView;
use super::working::files_label;
use super::worktree_actions::changed_files;
use crate::i18n::edit_menu;

/// Asks why a worktree is locked.
pub struct LockPrompt {
    path: PathBuf,
    name: String,
    reason: Entity<InputState>,
    _typed: Subscription,
}

impl LockPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<RepoView>) {
        self.reason.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn action(&self, cx: &gpui_kit::App) -> GitAction {
        GitAction::LockWorktree {
            path: self.path.clone(),
            reason: self.reason.read(cx).value().trim().to_owned(),
        }
    }
}

/// Asks before a linked worktree and its folder are deleted.
pub struct RemoveWorktreePrompt {
    worktree: Worktree,
    /// Its files changed or untracked, lost with it.
    changed: usize,
    branch: Option<LinkedBranch>,
}

/// The branch a worktree has checked out.
struct LinkedBranch {
    name: String,
    at: CommitId,
    /// Its commits that no other branch has.
    only_there: usize,
    /// Whether it goes too.
    goes: bool,
}

impl RemoveWorktreePrompt {
    /// What the window does: git keeps a branch that a worktree has, so the worktree goes first.
    pub(super) fn actions(&self) -> Vec<GitAction> {
        let remove = GitAction::RemoveWorktree {
            path: self.worktree.path.clone(),
            force: self.changed > 0,
            locked: self.worktree.lock.is_some(),
        };
        let branch = self.branch.iter().filter(|branch| branch.goes);
        let delete = branch.map(|branch| GitAction::Delete {
            branch: branch.name.clone(),
            at: branch.at.clone(),
        });
        [remove].into_iter().chain(delete).collect()
    }

    fn text(&self) -> String {
        let path = home_path(&self.worktree.path);
        match (&self.branch, self.worktree.branch()) {
            (Some(branch), _) if branch.goes => t!("worktree.remove.text_only", path = path),
            (_, Some(branch)) => t!("worktree.remove.text_branch", path = path, branch = branch),
            (_, None) => t!("worktree.remove.text", path = path),
        }
        .into_owned()
    }

    /// What is lost or lifted with the folder.
    fn warning(&self) -> Option<String> {
        let lock = self.worktree.lock.as_ref();
        let lock = lock.map(|reason| match reason.is_empty() {
            true => t!("worktree.remove.locked_no_reason").into_owned(),
            false => t!("worktree.remove.locked", reason = reason).into_owned(),
        });
        let lost = (self.changed > 0).then(|| {
            let files = files_label(self.changed);
            t!("worktree.remove.changed", files = files).into_owned()
        });
        let warnings: Vec<String> = lock.into_iter().chain(lost).collect();
        (!warnings.is_empty()).then(|| warnings.join("\n"))
    }
}

impl RepoView {
    /// Asks why a worktree is locked; nothing is a fine answer.
    pub fn ask_lock_worktree(
        &mut self,
        worktree: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reason = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("worktree.lock.reason_example")));
        let typed = cx.subscribe_in(
            &reason,
            window,
            |view, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    view.confirm_prompt(window, cx);
                }
            },
        );
        self.focus_center(window, cx);
        let prompt = LockPrompt {
            path: worktree.path.clone(),
            name: worktree.folder_name(),
            reason,
            _typed: typed,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::LockWorktree(prompt));
        cx.notify();
    }

    pub fn unlock_worktree(&mut self, worktree: &Worktree, cx: &mut Context<Self>) {
        let path = worktree.path.clone();
        self.run_action(GitAction::UnlockWorktree { path }, cx);
    }

    /// Asks before deleting a linked worktree and its folder, saying what would be lost.
    pub fn ask_remove_worktree(
        &mut self,
        worktree: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waits_for_history(cx) {
            return;
        }
        let prompt = RemoveWorktreePrompt {
            changed: changed_files(&worktree.path),
            branch: self.linked_branch(worktree),
            worktree: worktree.clone(),
        };
        self.focus_center(window, cx);
        self.prompt = Some(Prompt::RemoveWorktree(prompt));
        cx.notify();
    }

    fn linked_branch(&self, worktree: &Worktree) -> Option<LinkedBranch> {
        let snapshot = self.snapshot()?;
        let full_name = format!("refs/heads/{}", worktree.branch()?);
        let branch = snapshot.refs.iter().find(|r| r.full_name == full_name)?;
        Some(LinkedBranch {
            name: branch.name.clone(),
            at: branch.target.clone(),
            only_there: snapshot.only_on(&[&full_name]).len(),
            goes: false,
        })
    }
}

/// The window that asks why a worktree is locked.
pub(super) fn lock_card(
    prompt: &LockPrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    card.child(title(t!("worktree.lock.title", name = prompt.name)))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(t!("worktree.lock.text"))
                .text_color(muted)
                .child(t!("worktree.lock.text")),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(t!("worktree.lock.reason"))
                .child(
                    Input::new(&prompt.reason)
                        .id("lock-reason")
                        .context_menu(edit_menu),
                ),
        )
        .child(buttons([
            button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            button(
                "prompt-confirm",
                t!("worktree.lock.confirm"),
                Look::Main,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// The window that asks before a worktree is deleted.
pub(super) fn remove_card(
    view: &RepoView,
    prompt: &RemoveWorktreePrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let (danger, warning) = (cx.theme().danger, cx.theme().warning);
    let text = prompt.text();
    let lost = prompt.warning();
    let confirm = match lost.is_some() {
        true => t!("worktree.remove.anyway"),
        false => t!("worktree.remove.confirm"),
    };
    let lost = lost.map(|text| {
        div()
            .id("prompt-warning")
            .test_support()
            .aria_label(text.clone())
            .text_color(danger)
            .child(text)
    });
    let with_branch = prompt.branch.as_ref().map(|branch| {
        let label = t!("worktree.remove.with_branch", name = branch.name).into_owned();
        div()
            .id("worktree-branch")
            .test_support()
            .aria_label(form::marked(&label, branch.goes))
            .child(
                Checkbox::new(("worktree-branch", 0usize))
                    .label(label)
                    .checked(branch.goes)
                    .disabled(view.is_acting())
                    .on_click(cx.listener(|view, goes: &bool, _, cx| {
                        if let Some(Prompt::RemoveWorktree(prompt)) = &mut view.prompt
                            && let Some(branch) = &mut prompt.branch
                        {
                            branch.goes = *goes;
                            cx.notify();
                        }
                    })),
            )
    });
    let going = prompt.branch.as_ref().filter(|branch| branch.goes);
    let going = going.map(|branch| {
        let commits = match branch.only_there {
            0 => None,
            1 => Some(t!("branches.lost.one", count = 1)),
            count => Some(t!("branches.lost.other", count = count)),
        };
        let back = t!("worktree.remove.branch_back");
        let color = commits.is_some().then_some(warning);
        let text = match commits {
            Some(commits) => format!("{commits}. {back}"),
            None => back.into_owned(),
        };
        div()
            .id("worktree-branch-note")
            .test_support()
            .aria_label(text.clone())
            .when_some(color, |note, color| note.text_color(color))
            .child(text)
    });
    card.child(title(t!(
        "worktree.remove.title",
        name = prompt.worktree.folder_name()
    )))
    .child(
        div()
            .id("prompt-text")
            .test_support()
            .aria_label(text.clone())
            .child(text),
    )
    .children(lost)
    .children(with_branch)
    .children(going)
    .child(buttons([
        button(
            "prompt-cancel",
            t!("branch.cancel"),
            Look::Plain,
            cx,
            |view, _, cx| view.close_prompt(cx),
        ),
        button(
            "prompt-confirm",
            confirm,
            Look::Danger,
            cx,
            |view, window, cx| view.confirm_prompt(window, cx),
        ),
    ]))
}
