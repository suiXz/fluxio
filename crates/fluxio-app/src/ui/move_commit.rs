//! Moves a commit past its neighbour, from the graph, when that makes no conflict.

use std::sync::atomic::AtomicBool;

use fluxio_core::{ChangeArea, CommitId, Head, RebasePlan, RefKind};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::rehearsal::Untold;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{AnyElement, AppContext, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::{MoveCommitDown, MoveCommitUp};
use super::branch_actions::{Prompt, title};
use super::form::marked;
use super::gitflow::{answers, note};
use super::picking::{Pick, PickEntry};
use super::rebase_forecast::files_text;
use super::repo_view::RepoView;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_read_error;
use crate::model::snapshot::RepoSnapshot;

/// Two neighbours to swap: the commits after `base`, where `commit` goes up or down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Swap {
    base: CommitId,
    commit: CommitId,
    up: bool,
}

impl Swap {
    /// The rows that the commit leaves and takes in the plan.
    fn rows(&self, plan: &RebasePlan) -> Option<(usize, usize)> {
        let steps = &plan.steps;
        let from = steps.iter().position(|step| step.commit == self.commit)?;
        let to = match self.up {
            true => from.checked_sub(1)?,
            false => from + 1,
        };
        (to < steps.len()).then_some((from, to))
    }
}

/// Asks before a move that others will notice.
pub struct MovePrompt {
    plan: RebasePlan,
    title: String,
    /// Commits that the remote branch already has, and its name.
    pushed: Option<(usize, String)>,
    /// Staged files lose their place: git puts them back not staged.
    has_staged: bool,
    /// The other branches on these commits.
    branches: Vec<(String, CommitId)>,
    takes_branches: bool,
}

impl MovePrompt {
    pub(super) fn action(&self) -> GitAction {
        let branches = match self.takes_branches {
            true => self.branches.clone(),
            false => Vec::new(),
        };
        rebase(self.plan.clone(), branches)
    }
}

fn rebase(plan: RebasePlan, branches: Vec<(String, CommitId)>) -> GitAction {
    GitAction::RebaseInteractive {
        onto: plan.base.clone(),
        plan,
        branches,
        autostash: true,
    }
}

impl RepoView {
    /// The entries that move a commit up and down the graph.
    pub(super) fn move_entries(&self, id: &CommitId) -> [PickEntry; 2] {
        [true, false].map(|up| PickEntry {
            label: match up {
                true => t!("move.up").into_owned(),
                false => t!("move.down").into_owned(),
            },
            reason: self.swap(id, up).err(),
            pick: Pick::Move {
                commit: id.clone(),
                up,
            },
        })
    }

    /// What moving a commit swaps, or why it cannot move.
    fn swap(&self, id: &CommitId, up: bool) -> Result<Swap, String> {
        let absent = || t!("pick.not_in", name = self.head_name()).into_owned();
        let snapshot = self.snapshot().ok_or_else(absent)?;
        if !snapshot.is_in_head(id) {
            return Err(absent());
        }
        let history = snapshot.commits.history();
        let row = history.row_of(id).ok_or_else(absent)?;
        let is_head = snapshot.head.target() == Some(id);
        if is_head && up {
            return Err(t!("move.is_newest").into_owned());
        }
        let first = || t!("rebase.first_commit").into_owned();
        let parent = history.first_parent(row).ok_or_else(first)?;
        let base = match up {
            true => parent,
            false => match history.parents(parent).len() {
                0 | 1 => history.first_parent(parent).ok_or_else(first)?,
                _ => return Err(t!("move.merge_below").into_owned()),
            },
        };
        let base = history.id(base);
        match self.rebase_reason(&base) {
            Some(reason) => Err(reason),
            None => Ok(Swap {
                base,
                commit: id.clone(),
                up,
            }),
        }
    }

    pub(super) fn on_move_up(
        &mut self,
        _: &MoveCommitUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_selected(true, window, cx);
    }

    pub(super) fn on_move_down(
        &mut self,
        _: &MoveCommitDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_selected(false, window, cx);
    }

    fn move_selected(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_several() {
            return;
        }
        if let Some(id) = self.selected_commit_id() {
            self.move_commit(&id, up, window, cx);
        }
    }

    /// Moves a commit past its neighbour, once git has tried it apart.
    pub fn move_commit(
        &mut self,
        id: &CommitId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A key held down waits for the move before.
        if self.is_acting() || self._move.is_some() || self.waits_for_history(cx) {
            return;
        }
        let swap = match self.swap(id, up) {
            Ok(swap) => swap,
            Err(reason) => return self.say_not_moved(reason, cx),
        };
        let head = self.snapshot().and_then(|s| s.head.target().cloned());
        let (reader, root) = (self.reader.clone(), self.path().to_path_buf());
        let (git, tried) = (ready_git(cx), swap.clone());
        self._move = Some(cx.spawn_in(window, async move |this, cx| {
            let ready = git.await;
            let look = cx.background_spawn(async move {
                let mut plan = reader.rebase_plan(&tried.base)?;
                let Some((from, to)) = tried.rows(&plan) else {
                    return Ok((plan, Err(Untold::Cancelled)));
                };
                plan.move_to(from, to);
                let told = ready.ok_or(Untold::Unreadable).and_then(|(program, env)| {
                    let program = program.path;
                    let git = Git { program, env, root };
                    let commits: Vec<CommitId> =
                        plan.steps.iter().rev().map(|s| s.commit.clone()).collect();
                    git.rehearse(&mut None, &tried.base, &commits, &AtomicBool::new(false))
                });
                Ok((plan, told))
            });
            let looked = look.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view._move = None;
                cx.notify();
                // The branch went elsewhere meanwhile.
                if view.snapshot().map(|s| s.head.target().cloned()) != Some(head) {
                    return;
                }
                match looked {
                    Err(err) => view.say_not_moved(explain_read_error(&err), cx),
                    Ok((_, Err(Untold::Cancelled))) => {}
                    Ok((_, Err(_))) => view.plan_swap(&swap, window, cx),
                    Ok((plan, Ok(forecast))) => match forecast.stop {
                        None => view.run_move(plan, &swap, window, cx),
                        Some(stop) => view.say_conflict(&plan, swap, &stop.files, cx),
                    },
                }
            });
        }));
    }

    fn say_not_moved(&mut self, reason: String, cx: &mut Context<Self>) {
        let title = t!("move.not_moved").into_owned();
        // The menu says it after the name of the entry.
        let mut letters = reason.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        let reason: String = first.chain(letters).collect();
        self.announce_refused(title, reason, None, cx);
    }

    fn say_conflict(
        &mut self,
        plan: &RebasePlan,
        swap: Swap,
        files: &[String],
        cx: &mut Context<Self>,
    ) {
        let Some(upper) = plan.swapped() else {
            return;
        };
        let text = t!(
            "move.conflict",
            upper = plan.steps[upper].summary,
            lower = plan.steps[upper + 1].summary,
            files = files_text(files)
        );
        self.say_not_moved(text.into_owned(), cx);
        self.offer_plan_on_last(swap);
    }

    /// Opens the plan of a rebase where the commits are already swapped.
    pub(super) fn plan_swap(&mut self, swap: &Swap, window: &mut Window, cx: &mut Context<Self>) {
        self.open_plan(swap.base.clone(), window, cx);
        let rows = self.rebase_plan().and_then(|plan| swap.rows(plan));
        if let Some((from, to)) = rows {
            self.move_step(from, to, cx);
        }
    }

    /// Hands the move to git, or asks first when it changes more than the order.
    fn run_move(
        &mut self,
        plan: RebasePlan,
        swap: &Swap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let branches = self.branches_replayed(&plan);
        let pushed = self.pushed_of(&plan);
        let has_staged = !self.working.files(ChangeArea::Staged).is_empty();
        if branches.is_empty() && pushed.is_none() && !has_staged {
            return self.run_action(rebase(plan, Vec::new()), cx);
        }
        let name = self.commit_title(&swap.commit).unwrap_or_default();
        self.prompt = Some(Prompt::Move(MovePrompt {
            plan,
            title: t!("move.ask", name = name).into_owned(),
            pushed,
            has_staged,
            branches,
            takes_branches: false,
        }));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    /// Commits of a plan that a remote branch already has, and the name of the one followed.
    fn pushed_of(&self, plan: &RebasePlan) -> Option<(usize, String)> {
        let snapshot = self.snapshot()?;
        // What is under a pushed commit is pushed too.
        let steps = plan.steps.iter().rev();
        let pushed = steps.take_while(|step| snapshot.is_pushed(&step.commit));
        let count = pushed.count();
        let upstream = self.head_state().and_then(|s| s.tracking.upstream.as_ref());
        let upstream =
            upstream.map_or_else(|| t!("move.a_remote").into_owned(), |u| u.name.clone());
        (count > 0).then_some((count, upstream))
    }

    /// Other local branches on the commits of a plan, with their commit.
    pub(super) fn branches_replayed(&self, plan: &RebasePlan) -> Vec<(String, CommitId)> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let current = match &snapshot.head {
            Head::Branch { name, .. } => Some(name.as_str()),
            _ => None,
        };
        let mut found: Vec<(String, CommitId)> = snapshot
            .refs
            .iter()
            .filter(|r| r.kind == RefKind::LocalBranch && Some(r.name.as_str()) != current)
            .filter(|r| plan.steps.iter().any(|s| s.commit == r.target))
            .map(|r| (r.name.clone(), r.target.clone()))
            .collect();
        found.sort();
        found
    }

    /// Remembers where the selected commit will be, when `action` only moves it.
    pub(super) fn follow_moved(&mut self, action: &GitAction) {
        self.moved_to = None;
        let GitAction::RebaseInteractive { plan, .. } = action else {
            return;
        };
        let (Some(upper), Some(selected)) = (plan.swapped(), self.selected_commit_id()) else {
            return;
        };
        let rows = plan.steps.iter().enumerate().skip(upper).take(2);
        self.moved_to = rows
            .filter(|(_, step)| step.commit == selected)
            .map(|(row, _)| row)
            .next();
    }

    /// Row of the commit that has just moved, in a new reading of the graph.
    pub(super) fn moved_row(&mut self, snapshot: &RepoSnapshot) -> Option<usize> {
        // The rebase is still running.
        let Head::Branch { target, .. } = &snapshot.head else {
            return None;
        };
        if snapshot.operation.is_some() {
            return None;
        }
        let history = snapshot.commits.history();
        let head = history.row_of(target)?;
        (0..self.moved_to.take()?).try_fold(head, |row, _| history.first_parent(row))
    }

    fn take_branches(&mut self, takes: bool, cx: &mut Context<Self>) {
        if let Some(Prompt::Move(prompt)) = &mut self.prompt {
            prompt.takes_branches = takes;
            cx.notify();
        }
    }
}

/// Title and text once two neighbours have changed places.
pub(super) fn moved_message(plan: &RebasePlan) -> Option<(String, String)> {
    let upper = plan.swapped()?;
    let (upper, lower) = (&plan.steps[upper], &plan.steps[upper + 1]);
    let text = t!(
        "move.done_text",
        upper = upper.summary,
        lower = lower.summary
    );
    Some((t!("move.done").into_owned(), text.into_owned()))
}

pub(super) fn move_card(
    prompt: &MovePrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let mut lines = Vec::new();
    if let Some((count, upstream)) = &prompt.pushed {
        let text = match count {
            1 => t!("move.pushed.one", count = count, upstream = upstream),
            _ => t!("move.pushed.other", count = count, upstream = upstream),
        };
        lines.push(text.into_owned());
    }
    if prompt.has_staged {
        lines.push(t!("move.staged").into_owned());
    }
    let branches = (!prompt.branches.is_empty()).then(|| {
        let names: Vec<&str> = prompt.branches.iter().map(|(name, _)| &**name).collect();
        let text = t!("rebase.move_branches", names = names.join(", ")).into_owned();
        let ticked = prompt.takes_branches;
        div()
            .id("move-branches")
            .test_support()
            .aria_label(marked(&text, ticked))
            .child(
                Checkbox::new(("move-branches", 0usize))
                    .label(text)
                    .checked(ticked)
                    .on_click(
                        cx.listener(|view, ticked: &bool, _, cx| view.take_branches(*ticked, cx)),
                    ),
            )
    });
    let text = (!lines.is_empty()).then(|| note(lines.join(" "), cx));
    let hint = prompt.branches.is_empty() || prompt.takes_branches;
    let hint = (!hint).then(|| {
        div()
            .text_size(zoomed(12.))
            .text_color(cx.theme().muted_foreground)
            .child(t!("move.branches_stay"))
    });
    card.child(title(prompt.title.clone()))
        .children(text)
        .children(branches)
        .children(hint)
        .child(answers(t!("move.confirm").into_owned(), true, cx))
        .into_any_element()
}
