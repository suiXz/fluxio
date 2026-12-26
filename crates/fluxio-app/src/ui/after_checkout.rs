//! An action that needs another branch: it is checked out first, then the action goes on.

use fluxio_core::{GitRef, Head};
use gpui_kit::{AnyWindowHandle, AppContext, Context, Window};

use super::picking::Pick;
use super::repo_view::RepoView;

/// What to do once a branch is checked out.
pub(super) struct AfterCheckout {
    branch: String,
    pick: Pick,
    window: AnyWindowHandle,
}

impl RepoView {
    /// Starts `pick` once `branch` is checked out; nothing starts when git refuses to.
    pub(super) fn pick_on(
        &mut self,
        branch: &GitRef,
        pick: Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_current_ref(branch) {
            return self.start_pick(pick, window, cx);
        }
        if self.is_acting() {
            return;
        }
        self.after_checkout = Some(AfterCheckout {
            branch: branch.name.clone(),
            pick,
            window: window.window_handle(),
        });
        self.switch_to(branch, cx);
    }

    /// Goes on with what waited for a checkout, once the history shows it.
    pub(super) fn go_on_after_checkout(&mut self, cx: &mut Context<Self>) {
        let head = self.snapshot().map(|s| &s.head);
        let is_there = matches!((head, &self.after_checkout), (Some(Head::Branch { name, .. }), Some(after)) if *name == after.branch);
        if !is_there || self.is_acting() {
            return;
        }
        let Some(after) = self.after_checkout.take() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let _ = cx.update_window(after.window, |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.start_pick(after.pick, window, cx));
            });
        })
        .detach();
    }
}
