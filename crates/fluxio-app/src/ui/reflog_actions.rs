//! What can be done from a reflog entry: a branch or a tag on it, a checkout, a cherry-pick, a
//! comparison, and putting the current branch back there.

use fluxio_core::{CommitId, Head};
use fluxio_git::actions::GitAction;
use fluxio_git::reset::ResetMode;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, ClipboardItem, Context, WeakEntity, Window};
use rust_i18n::t;

use super::branch_actions::Confirm;
use super::picking::{Pick, pick_menu};
use super::repo_view::RepoView;

impl RepoView {
    /// Asks before a checkout of the entry's commit, which leaves every branch.
    pub fn ask_checkout_entry(
        &mut self,
        at: CommitId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let short = at.short().to_owned();
        let confirm = Confirm {
            warning: None,
            other: None,
            lines: Vec::new(),
            title: t!("reflog.checkout_title", sha = short).into_owned(),
            text: t!("tag.checkout.text").into_owned(),
            button: t!("tag.checkout.confirm").into_owned(),
            actions: vec![GitAction::Detach { tag: short, at }],
        };
        self.ask(confirm, window, cx);
    }

    /// Compares the current branch with a commit of the reflog, in place of the reflog.
    pub fn compare_entry_with_head(&mut self, at: CommitId, label: String, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Some(head) = snapshot.head.target().cloned() else {
            return;
        };
        let head_label = match &snapshot.head {
            Head::Branch { name, .. } => name.clone(),
            _ => head.short().to_owned(),
        };
        self.reflog = None;
        self.compare_commits(head, head_label, at, label, cx);
    }
}

/// What a menu entry does to the view.
type EntryAction = Box<dyn Fn(&mut RepoView, &mut Window, &mut Context<RepoView>)>;

/// Right-click menu of an entry.
pub(super) fn entry_menu(
    menu: PopupMenu,
    view: &WeakEntity<RepoView>,
    selector: String,
    id: CommitId,
    cx: &App,
) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let state = entity.read(cx);
    let branch = match state.snapshot().map(|s| &s.head) {
        Some(Head::Branch { name, .. }) => Some(name.clone()),
        _ => None,
    };
    // The branch is put back from its own entry, named after the reflog.
    let mut picks = state.pick_entries(&id);
    // So is the checkout, which the reflog asks in its own way. A move is for the graph.
    picks.retain(|entry| !matches!(entry.pick, Pick::Checkout(_) | Pick::Move { .. }));
    let back = picks
        .iter()
        .position(|entry| matches!(entry.pick, Pick::ResetHere(_) | Pick::EraseChanges(_)));
    let reason = back.and_then(|index| picks.remove(index).reason);
    let gone = state.reflog().is_some_and(|panel| panel.is_gone(&id));
    let on = |action: EntryAction| {
        let view = view.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |view, cx| action(view, window, cx));
        }
    };
    let copy = |label: String, text: String| {
        PopupMenuItem::new(label).on_click(move |_, _, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
    };
    let copies = |menu: PopupMenu| {
        menu.item(copy(
            t!("commit_menu.copy_sha").into_owned(),
            id.to_string(),
        ))
        .item(copy(
            t!("reflog.copy_selector", selector = selector).into_owned(),
            selector.clone(),
        ))
    };
    if gone {
        return copies(menu);
    }
    let (at_branch, at_tag, at_checkout, at_compare) =
        (id.clone(), id.clone(), id.clone(), id.clone());
    let label = selector.clone();
    let mut menu = menu
        .item(
            PopupMenuItem::new(t!("branch.create.menu")).on_click(on(Box::new(
                move |view, window, cx| view.ask_new_branch(at_branch.clone(), window, cx),
            ))),
        )
        .item(
            PopupMenuItem::new(t!("tag.create.menu")).on_click(on(Box::new(
                move |view, window, cx| view.ask_new_tag(at_tag.clone(), window, cx),
            ))),
        )
        .separator()
        .item(
            PopupMenuItem::new(t!("refs_menu.switch")).on_click(on(Box::new(
                move |view, window, cx| view.ask_checkout_entry(at_checkout.clone(), window, cx),
            ))),
        );
    if let Some(branch) = branch {
        let (selector, to) = (selector.clone(), id.clone());
        let item = PopupMenuItem::new(t!("reflog.back.menu", branch = branch));
        menu = menu.item(item.disabled(reason.is_some()).on_click(on(Box::new(
            move |view, window, cx| {
                view.ask_reset(to.clone(), selector.clone(), ResetMode::Keep, window, cx)
            },
        ))));
    }
    if !picks.is_empty() {
        menu = pick_menu(menu, picks, view);
    }
    let menu = menu.separator().item(
        PopupMenuItem::new(t!("refs_menu.compare_with_head")).on_click(on(Box::new(
            move |view, _, cx| view.compare_entry_with_head(at_compare.clone(), label.clone(), cx),
        ))),
    );
    copies(menu.separator())
}
