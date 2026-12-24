//! Taking back the last commit from the graph: its files stay staged, its message is given back.

use fluxio_core::{CommitId, Head};
use fluxio_git::actions::GitAction;
use gpui_kit::{AppContext, Context, Window};
use rust_i18n::t;

use super::branch_actions::Confirm;
use super::picking::{Pick, PickEntry};
use super::repo_view::RepoView;
use super::undo::MessageMove;

impl RepoView {
    /// Taking `id` back, offered on the commit of HEAD only.
    pub(super) fn uncommit_entry(&self, id: &CommitId) -> Option<PickEntry> {
        let head = &self.snapshot()?.head;
        if head.target() != Some(id) {
            return None;
        }
        let merge = self.commit_of(id).is_some_and(|c| c.parents.len() > 1);
        let reason = self
            .busy_reason()
            .or_else(|| self.no_branch_reason())
            .or_else(|| merge.then(|| t!("uncommit.is_merge").into_owned()));
        Some(PickEntry {
            label: t!("uncommit.menu").into_owned(),
            reason,
            pick: Pick::Uncommit(id.clone()),
        })
    }

    pub(super) fn no_branch_reason(&self) -> Option<String> {
        let detached = matches!(self.snapshot()?.head, Head::Detached { .. });
        detached.then(|| t!("palette.why.no_branch").into_owned())
    }

    /// Reads the message of the last commit, then takes it back; asks first when it is pushed.
    pub(super) fn uncommit(&mut self, id: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let reader = self.reader.clone();
        let wanted = id.clone();
        let task = cx.background_spawn(async move { reader.commit_details(&wanted) });
        let window_handle = window.window_handle();
        self._reset_load = Some(cx.spawn(async move |this, cx| {
            let details = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    let message = details.map(|details| details.message).unwrap_or_default();
                    view.take_back(id, message, window, cx);
                });
            });
        }));
    }

    fn take_back(
        &mut self,
        id: CommitId,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Head::Branch { name, target }) = self.snapshot().map(|s| s.head.clone()) else {
            return;
        };
        let Some(commit) = self.commit_of(&id).filter(|_| target == id) else {
            return;
        };
        let action = GitAction::MoveHead {
            branch: name.clone(),
            from: Some(id.clone()),
            to: commit.parents.first().cloned(),
        };
        let pushed = self.snapshot().is_some_and(|s| s.is_pushed(&id));
        self.message_moves = Some(MessageMove::ComesBack(message));
        if !pushed {
            self.run_action(action, cx);
            return;
        }
        let revert = GitAction::Revert {
            commits: vec![id.clone()],
            mainline: None,
        };
        let confirm = Confirm {
            title: t!("uncommit.pushed.title", sha = id.short()).into_owned(),
            text: t!("uncommit.pushed.text", name = name).into_owned(),
            warning: None,
            button: t!("uncommit.menu").into_owned(),
            lines: Vec::new(),
            actions: vec![action],
            other: Some((t!("pick.revert").into_owned(), vec![revert])),
        };
        self.ask(confirm, window, cx);
    }
}
