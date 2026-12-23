//! What can be done from a reflog entry: a branch or a tag on it, a checkout, a cherry-pick, a
//! comparison, and putting the current branch back there.

use std::collections::{HashMap, HashSet};

use fluxio_core::{Commit, CommitId, Head, RepositoryReader};
use fluxio_git::actions::GitAction;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, AppContext, ClipboardItem, Context, WeakEntity, Window};
use rust_i18n::t;

use super::branch_actions::Confirm;
use super::picking::pick_menu;
use super::repo_view::RepoView;

/// Most commits a lost line of history is followed back, looking for a branch.
const LOST_WALK: usize = 200;

/// Commits that leave the branch, and the ones that come back, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetPlan {
    pub leaving: Vec<Commit>,
    pub coming: Vec<Commit>,
}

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

    /// Reads which commits a reset to `to` would take off the current branch and bring back,
    /// then asks.
    pub fn ask_reset_to_entry(
        &mut self,
        selector: String,
        to: CommitId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Head::Branch { name, target } = snapshot.head.clone() else {
            return;
        };
        let commits = snapshot.all_commits().to_vec();
        let reader = self.reader.clone();
        let (from, wanted) = (target.clone(), to.clone());
        let task = cx
            .background_spawn(async move { reset_plan(reader.as_ref(), &commits, &from, &wanted) });
        let window_handle = window.window_handle();
        self._reflog_commit_load = Some(cx.spawn(async move |this, cx| {
            let plan = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.confirm_reset(name, target, selector, to, plan, window, cx)
                });
            });
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn confirm_reset(
        &mut self,
        branch: String,
        from: CommitId,
        selector: String,
        to: CommitId,
        plan: ResetPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unpushed = self.snapshot().map_or(0, |snapshot| {
            plan.leaving
                .iter()
                .filter(|commit| !snapshot.is_pushed(&commit.id))
                .count()
        });
        let title = t!("reflog.back.title", branch = branch, selector = selector);
        let summary = self.summary_of(&to, &plan);
        let text = match plan.leaving.len() {
            0 => t!(
                "reflog.back.text_none",
                branch = branch,
                sha = to.short(),
                summary = summary
            ),
            1 => t!(
                "reflog.back.text_one",
                branch = branch,
                sha = to.short(),
                summary = summary
            ),
            count => t!(
                "reflog.back.text_other",
                branch = branch,
                sha = to.short(),
                summary = summary,
                count = count
            ),
        };
        let line = |mark: &str, commit: &Commit| {
            format!("{mark} {} {}", commit.id.short(), commit.summary)
        };
        let lines = plan
            .leaving
            .iter()
            .map(|commit| line("−", commit))
            .chain(plan.coming.iter().map(|commit| line("+", commit)))
            .collect();
        let warning = match unpushed {
            0 => None,
            1 => Some(t!("reflog.back.unpushed_one").into_owned()),
            count => Some(t!("reflog.back.unpushed_other", count = count).into_owned()),
        };
        let confirm = Confirm {
            title: title.into_owned(),
            text: text.into_owned(),
            warning,
            button: t!("reflog.back.confirm", branch = branch).into_owned(),
            lines,
            actions: vec![GitAction::ResetBranch { branch, from, to }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }

    /// Title of the commit the branch goes back to.
    fn summary_of(&self, id: &CommitId, plan: &ResetPlan) -> String {
        let known = self
            .snapshot()
            .and_then(|s| s.all_commits().iter().find(|c| &c.id == id).cloned());
        known
            .or_else(|| plan.coming.iter().find(|c| &c.id == id).cloned())
            .map(|commit| commit.summary)
            .unwrap_or_default()
    }
}

/// Follows `to` back to the known history, then compares what `from` and `to` each reach.
pub fn reset_plan(
    reader: &dyn RepositoryReader,
    known: &[Commit],
    from: &CommitId,
    to: &CommitId,
) -> ResetPlan {
    let mut commits: HashMap<CommitId, Commit> =
        known.iter().map(|c| (c.id.clone(), c.clone())).collect();
    // Commits off the branches are read one by one until they join the known history.
    let mut stack = vec![to.clone()];
    let mut read = 0;
    while let Some(id) = stack.pop() {
        if commits.contains_key(&id) || read >= LOST_WALK {
            continue;
        }
        let Ok(details) = reader.commit_details(&id) else {
            continue;
        };
        read += 1;
        stack.extend(details.commit.parents.iter().cloned());
        commits.insert(id, details.commit);
    }
    let reach = |start: &CommitId| {
        let mut seen = HashSet::new();
        let mut stack = vec![start.clone()];
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(commit) = commits.get(&id) {
                stack.extend(commit.parents.iter().cloned());
            }
        }
        seen
    };
    let (from_side, to_side) = (reach(from), reach(to));
    let newest_first = |side: &HashSet<CommitId>, other: &HashSet<CommitId>| {
        let mut list: Vec<Commit> = side
            .difference(other)
            .filter_map(|id| commits.get(id).cloned())
            .collect();
        list.sort_by_key(|commit| std::cmp::Reverse(commit.committer.time));
        list
    };
    ResetPlan {
        leaving: newest_first(&from_side, &to_side),
        coming: newest_first(&to_side, &from_side),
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
    let picks = state.pick_entries(&id);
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
        menu = menu.item(
            PopupMenuItem::new(t!("reflog.back.menu", branch = branch)).on_click(on(Box::new(
                move |view, window, cx| {
                    view.ask_reset_to_entry(selector.clone(), to.clone(), window, cx)
                },
            ))),
        );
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
