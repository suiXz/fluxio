//! Cherry-pick, revert and merge, started from the graph.

use fluxio_core::{ChangeArea, CommitId, GitRef, Head, RefKind};
use fluxio_git::actions::{GitAction, GitFailure, GitProblem};
use fluxio_git::reset::ResetMode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Action, Context, TestSupportExt, WeakEntity, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::{MoveCommitDown, MoveCommitUp};
use super::branch_actions::{Confirm, Prompt};
use super::notifications::Failure;
use super::repo_view::RepoView;
use super::shortcuts::written_for;
use super::squash_prompt::Gathered;

/// What an entry of the commit menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    CherryPick(CommitId),
    Revert(CommitId),
    /// Takes back the commit of HEAD, whose changes stay staged.
    Uncommit(CommitId),
    /// Goes on this commit, on a branch or on none.
    Checkout(CommitId),
    /// Puts the current branch on this commit.
    ResetHere(CommitId),
    /// Moves the current branch forward to this commit, which comes after it.
    Advance(CommitId),
    /// Erases the uncommitted changes, on the commit of HEAD.
    EraseChanges(CommitId),
    /// Several commits, in the order git applies them.
    CherryPickAll(Vec<CommitId>),
    RevertAll(Vec<CommitId>),
    /// A commit, shown by the name of a branch on it or by its own.
    Merge {
        commit: CommitId,
        name: Option<String>,
    },
    /// A commit of the current branch goes past its neighbour: up, towards the newest, or down.
    Move {
        commit: CommitId,
        up: bool,
    },
    /// The commits of the current branch after this one, rearranged in a plan.
    Rebase(CommitId),
    /// The current branch replayed on a branch, as it is or through a plan.
    RebaseOnto {
        onto: CommitId,
        name: String,
        interactive: bool,
    },
    /// The same plan, from `base`, with several commits already given an action.
    RebaseAll {
        base: CommitId,
        commits: Vec<CommitId>,
        action: fluxio_core::RebaseAction,
    },
    /// The same plan, from `base`, with `commit` already given an action.
    RebaseWith {
        base: CommitId,
        commit: CommitId,
        action: fluxio_core::RebaseAction,
    },
}

/// An entry of the commit menu, greyed with its reason when it cannot be used.
#[derive(Clone, Debug)]
pub struct PickEntry {
    pub label: String,
    pub reason: Option<String>,
    pub pick: Pick,
}

impl RepoView {
    /// Name of the current branch, or of HEAD when it has none.
    pub(super) fn head_name(&self) -> String {
        match self.snapshot().map(|s| &s.head) {
            Some(Head::Branch { name, .. }) => name.clone(),
            _ => "HEAD".to_owned(),
        }
    }

    /// Why nothing can be applied on HEAD now.
    pub(super) fn busy_reason(&self) -> Option<String> {
        self.stuck_reason().or_else(|| self.reading_reason())
    }

    /// Why HEAD cannot even go somewhere else now.
    pub(super) fn stuck_reason(&self) -> Option<String> {
        let snapshot = self.snapshot()?;
        if snapshot.operation.is_some() {
            return Some(t!("pick.busy").into_owned());
        }
        snapshot
            .head
            .target()
            .is_none()
            .then(|| t!("pick.no_commit").into_owned())
    }

    /// Whether HEAD has `id` in its history.
    pub(super) fn head_contains(&self, id: &CommitId) -> bool {
        // Asked for several entries of a menu: the history of HEAD is only read once.
        self.snapshot().is_some_and(|s| s.is_in_head(id))
    }

    /// Entries of the commit menu that apply this commit on HEAD.
    pub fn pick_entries(&self, id: &CommitId) -> Vec<PickEntry> {
        let head = self.head_name();
        let busy = self.busy_reason();
        let inside = self.head_contains(id);
        let already = inside.then(|| t!("pick.already_in", name = head).into_owned());
        let absent = (!inside).then(|| t!("pick.not_in", name = head).into_owned());
        let mut merges: Vec<PickEntry> = self
            .mergeable_refs(id)
            .into_iter()
            .map(|r| self.merge_entry(id, Some(r.name.clone())))
            .collect();
        if merges.is_empty() {
            merges.push(self.merge_entry(id, None));
        }
        let mut entries = vec![
            PickEntry {
                label: t!("pick.cherry_pick", name = head).into_owned(),
                reason: busy.clone().or(already),
                pick: Pick::CherryPick(id.clone()),
            },
            PickEntry {
                label: t!("pick.revert").into_owned(),
                reason: busy.or(absent),
                pick: Pick::Revert(id.clone()),
            },
        ];
        entries.extend(self.uncommit_entry(id));
        entries.push(self.checkout_entry(id));
        entries.push(self.reset_entry(id));
        entries.extend(merges);
        entries.extend(self.move_entries(id));
        entries.push(self.rebase_entry(id));
        entries.extend(self.rebase_shortcuts(id));
        entries
    }

    /// Branches on the commit that can be merged: not HEAD's own, nor a remote's HEAD.
    fn mergeable_refs(&self, id: &CommitId) -> Vec<&GitRef> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let current = match &snapshot.head {
            Head::Branch { name, .. } => Some(name.as_str()),
            _ => None,
        };
        let branch = |r: &&GitRef| match r.kind {
            RefKind::LocalBranch => Some(r.name.as_str()) != current,
            RefKind::RemoteBranch { .. } => !r.name.ends_with("/HEAD"),
            _ => false,
        };
        snapshot
            .refs
            .iter()
            .filter(|r| &r.target == id)
            .filter(branch)
            .collect()
    }

    /// Merging `id` into HEAD, under the name of a branch or as a commit.
    pub fn merge_entry(&self, id: &CommitId, name: Option<String>) -> PickEntry {
        let head = self.head_name();
        let label = match &name {
            Some(name) => t!("merge.menu", name = name, head = head),
            None => t!("merge.menu_commit", head = head),
        };
        let already = self
            .head_contains(id)
            .then(|| t!("pick.already_in", name = head).into_owned());
        PickEntry {
            label: label.into_owned(),
            reason: self.busy_reason().or(already),
            pick: Pick::Merge {
                commit: id.clone(),
                name,
            },
        }
    }

    pub fn start_pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(pick, Pick::Checkout(_) | Pick::Advance(_)) && self.waits_for_history(cx) {
            return;
        }
        // Nothing runs yet: the plan opens, and git says itself what stops it.
        match pick {
            Pick::Rebase(base) => return self.open_plan(base, window, cx),
            Pick::Uncommit(id) => return self.uncommit(id, window, cx),
            Pick::Checkout(id) => return self.ask_checkout(id, window, cx),
            Pick::ResetHere(id) | Pick::EraseChanges(id) => {
                let shown = id.short().to_owned();
                return self.ask_reset(id, shown, ResetMode::Soft, window, cx);
            }
            Pick::Advance(id) => return self.advance(id, cx),
            Pick::Move { commit, up } => return self.move_commit(&commit, up, window, cx),
            Pick::RebaseWith {
                base,
                commit,
                action,
            } => return self.open_plan_with(base, &commit, action, window, cx),
            Pick::RebaseAll {
                base,
                commits,
                action,
            } => return self.open_plan_gathered(base, &commits, action, window, cx),
            Pick::RebaseOnto {
                onto,
                name,
                interactive,
            } => return self.rebase_onto(onto, name, interactive, window, cx),
            _ => {}
        }
        if self.is_acting() || self.refuse_staged(&pick, cx) {
            return;
        }
        match pick {
            Pick::CherryPick(id) => self.cherry_pick(id, window, cx),
            Pick::Revert(id) => self.revert(id, window, cx),
            Pick::CherryPickAll(commits) => self.run_action(
                GitAction::CherryPick {
                    commits,
                    mainline: None,
                },
                cx,
            ),
            Pick::RevertAll(commits) => self.run_action(
                GitAction::Revert {
                    commits,
                    mainline: None,
                },
                cx,
            ),
            Pick::Merge { commit, name } => self.merge(commit, name, window, cx),
            Pick::Uncommit(_)
            | Pick::Checkout(_)
            | Pick::ResetHere(_)
            | Pick::Advance(_)
            | Pick::EraseChanges(_)
            | Pick::Move { .. }
            | Pick::Rebase(_)
            | Pick::RebaseWith { .. }
            | Pick::RebaseAll { .. }
            | Pick::RebaseOnto { .. } => {}
        }
    }

    /// Staged files would be mixed with the result, and an abort could not give them back.
    fn refuse_staged(&mut self, pick: &Pick, cx: &mut Context<Self>) -> bool {
        if self.working.files(ChangeArea::Staged).is_empty() {
            return false;
        }
        let title = match pick {
            Pick::CherryPick(_) | Pick::CherryPickAll(_) => t!("pick.cherry_pick_failed"),
            Pick::Revert(_) | Pick::RevertAll(_) => t!("pick.revert_failed"),
            Pick::Merge { .. } => t!("merge.failed"),
            Pick::Uncommit(_)
            | Pick::Checkout(_)
            | Pick::ResetHere(_)
            | Pick::Advance(_)
            | Pick::EraseChanges(_)
            | Pick::Move { .. }
            | Pick::Rebase(_)
            | Pick::RebaseWith { .. }
            | Pick::RebaseAll { .. }
            | Pick::RebaseOnto { .. } => {
                t!("rebase.failed")
            }
        };
        let failure = Failure {
            failure: Some(GitFailure::from(GitProblem::StagedChanges)),
            ..Default::default()
        };
        self.notify_failure(title.into_owned(), failure, cx);
        true
    }

    fn cherry_pick(&mut self, id: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.commit_of(&id) else {
            return;
        };
        let parents = commit.parents.clone();
        if parents.len() < 2 {
            let action = GitAction::CherryPick {
                commits: vec![id],
                mainline: None,
            };
            self.run_action(action, cx);
            return;
        }
        // A merge brings the changes of one side to the other: which ones to copy is asked.
        let name = |parent: &CommitId| self.commit_name(parent);
        let pick = |mainline: u8| GitAction::CherryPick {
            commits: vec![id.clone()],
            mainline: Some(mainline),
        };
        let confirm = Confirm {
            warning: None,
            title: t!("pick.merge_commit.title", sha = id.short()).into_owned(),
            text: t!("pick.merge_commit.text").into_owned(),
            button: t!("pick.merge_commit.from", name = name(&parents[1])).into_owned(),
            lines: Vec::new(),
            actions: vec![pick(1)],
            other: Some((
                t!("pick.merge_commit.from", name = name(&parents[0])).into_owned(),
                vec![pick(2)],
            )),
        };
        self.prompt = Some(Prompt::Confirm(confirm));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    fn revert(&mut self, id: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commit) = self.commit_of(&id) else {
            return;
        };
        let parents = commit.parents.clone();
        if parents.len() < 2 {
            let action = GitAction::Revert {
                commits: vec![id],
                mainline: None,
            };
            self.run_action(action, cx);
            return;
        }
        // Undone against the branch it was merged into: what the other side brought goes away.
        let name = self.commit_name(&parents[1]);
        let confirm = Confirm {
            warning: None,
            title: t!("pick.revert_merge.title", name = name).into_owned(),
            text: t!(
                "pick.revert_merge.text",
                name = name,
                head = self.head_name()
            )
            .into_owned(),
            button: t!("pick.revert_merge.confirm").into_owned(),
            lines: Vec::new(),
            actions: vec![GitAction::Revert {
                commits: vec![id],
                mainline: Some(1),
            }],
            other: None,
        };
        self.prompt = Some(Prompt::Confirm(confirm));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    fn merge(
        &mut self,
        commit: CommitId,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Some(head) = snapshot.head.target() else {
            return;
        };
        let brought = snapshot.only_in(&commit, head);
        let (count, mut gathered) = (brought.len(), Gathered::new(&brought.all()));
        let remote = |name: &str| {
            let refs = snapshot.refs.iter();
            refs.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }))
                .any(|r| r.name == name)
        };
        // Worded as git does, for the history to read the same.
        let mut message = match &name {
            Some(name) if remote(name) => format!("Merge remote-tracking branch '{name}'"),
            Some(name) => format!("Merge branch '{name}'"),
            None => format!("Merge commit '{}'", commit.short()),
        };
        let current = self.head_name();
        if !matches!(current.as_str(), "main" | "master" | "HEAD") {
            message.push_str(&format!(" into {current}"));
        }
        let shown = name.unwrap_or_else(|| commit.short().to_owned());
        gathered.message = message;
        self.ask_merge(commit, shown, count, gathered, window, cx);
    }

    pub(super) fn commit_of(&self, id: &CommitId) -> Option<&fluxio_core::Commit> {
        let snapshot = self.snapshot()?;
        snapshot.commits.find(id)
    }

    /// A branch on the commit, else its short SHA.
    fn commit_name(&self, id: &CommitId) -> String {
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        let named = refs.iter().find(|r| {
            &r.target == id && !r.name.ends_with("/HEAD") && !r.full_name.starts_with("refs/stash")
        });
        named.map_or_else(|| id.short().to_owned(), |r| r.name.clone())
    }
}

/// Adds the entries after the others of the commit menu.
pub(super) fn pick_menu(
    menu: PopupMenu,
    entries: Vec<PickEntry>,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    let mut menu = menu.separator();
    for entry in entries {
        let Some(reason) = entry.reason else {
            let view = view.clone();
            let pick = entry.pick;
            let item = match pick {
                Pick::Move { up: true, .. } => keyed_item(entry.label, &MoveCommitUp),
                Pick::Move { up: false, .. } => keyed_item(entry.label, &MoveCommitDown),
                _ => PopupMenuItem::new(entry.label),
            };
            menu = menu.item(item.on_click(move |_, window, cx| {
                let pick = pick.clone();
                let _ = view.update(cx, |view, cx| view.start_pick(pick, window, cx));
            }));
            continue;
        };
        let spoken = format!("{} — {reason}", entry.label);
        let label = entry.label;
        let item = PopupMenuItem::element(move |_, cx| {
            div()
                .flex()
                .gap_4()
                .child(div().flex_1().child(label.clone()))
                .child(
                    div()
                        .id("pick-reason")
                        .test_support()
                        .aria_label(reason.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(reason.clone()),
                )
        });
        menu = menu.item(item.accessibility_label(spoken).disabled(true));
    }
    menu
}

/// An entry with its keys, read when it is drawn.
fn keyed_item(label: String, does: &'static dyn Action) -> PopupMenuItem {
    let shown = label.clone();
    let item = PopupMenuItem::element(move |_, cx| {
        div()
            .w_full()
            .flex()
            .justify_between()
            .gap_6()
            .child(shown.clone())
            .children(written_for(does, cx).map(|keys| div().opacity(0.6).child(keys)))
    });
    item.accessibility_label(label)
}
