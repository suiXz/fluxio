//! Putting the current branch on another commit, from the graph or the reflog: which commits
//! leave it, and what becomes of their changes.

use std::collections::{HashMap, HashSet};

use fluxio_core::{Commit, CommitId, Head, RepositoryReader};
use fluxio_git::actions::GitAction;
use fluxio_git::reset::ResetMode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AppContext, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::picking::{Pick, PickEntry};
use super::repo_view::RepoView;
use super::zoomed;

/// Most commits a lost line of history is followed back, looking for a branch.
const LOST_WALK: usize = 200;

/// Commits that leave the branch, and the ones that come back, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetPlan {
    pub leaving: Vec<Commit>,
    pub coming: Vec<Commit>,
}

/// Asks what a reset of the current branch does with the changes of the commits that leave.
pub struct ResetPrompt {
    branch: String,
    from: CommitId,
    to: CommitId,
    /// How the target was shown where it was chosen.
    shown: String,
    plan: ResetPlan,
    /// Title of the target.
    summary: String,
    /// Commits leaving the branch that a remote has, and the others.
    pushed: usize,
    unpushed: usize,
    mode: ResetMode,
}

impl ResetPrompt {
    /// Off the branch, a kept index would show the opposite of what the other side brings.
    fn modes(&self) -> &'static [ResetMode] {
        match self.plan.coming.is_empty() {
            true => &ResetMode::ALL,
            false => &[ResetMode::Keep],
        }
    }

    pub(super) fn action(&self) -> GitAction {
        GitAction::ResetBranch {
            branch: self.branch.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            mode: self.mode,
        }
    }

    fn text(&self) -> String {
        let (branch, sha, summary) = (&self.branch, self.to.short(), &self.summary);
        let text = match self.plan.leaving.len() {
            0 => t!(
                "reflog.back.text_none",
                branch = branch,
                sha = sha,
                summary = summary
            ),
            1 => t!(
                "reflog.back.text_one",
                branch = branch,
                sha = sha,
                summary = summary
            ),
            count => t!(
                "reflog.back.text_other",
                branch = branch,
                sha = sha,
                summary = summary,
                count = count
            ),
        };
        text.into_owned()
    }

    fn warning(&self) -> Option<String> {
        let unpushed = match self.unpushed {
            0 => None,
            1 => Some(t!("reflog.back.unpushed_one")),
            count => Some(t!("reflog.back.unpushed_other", count = count)),
        };
        let pushed = (self.pushed > 0).then(|| t!("reset.pushed", branch = self.branch));
        let warnings: Vec<_> = [pushed, unpushed].into_iter().flatten().collect();
        (!warnings.is_empty()).then(|| warnings.join(" "))
    }

    /// Commits that leave the branch, then the ones that come back.
    fn lines(&self) -> Vec<String> {
        let line = |mark: &str, commit: &Commit| {
            format!("{mark} {} {}", commit.id.short(), commit.summary)
        };
        let leaving = self.plan.leaving.iter().map(|commit| line("−", commit));
        let coming = self.plan.coming.iter().map(|commit| line("+", commit));
        leaving.chain(coming).collect()
    }
}

impl RepoView {
    /// Putting the current branch on `id`.
    pub(super) fn reset_entry(&self, id: &CommitId) -> PickEntry {
        let snapshot = self.snapshot();
        let there = snapshot.is_some_and(|s| s.head.target() == Some(id));
        let there = there.then(|| t!("reset.already", branch = self.head_name()).into_owned());
        PickEntry {
            label: t!("reflog.back.menu", branch = self.head_name()).into_owned(),
            reason: self
                .busy_reason()
                .or_else(|| self.no_branch_reason())
                .or(there),
            pick: Pick::ResetHere(id.clone()),
        }
    }

    /// Reads which commits a reset to `to` would take off the current branch and bring back,
    /// then asks; `mode` is chosen first when it can be.
    pub fn ask_reset(
        &mut self,
        to: CommitId,
        shown: String,
        mode: ResetMode,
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
        self._reset_load = Some(cx.spawn(async move |this, cx| {
            let plan = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    let is_pushed =
                        |commit: &&Commit| view.snapshot().is_some_and(|s| s.is_pushed(&commit.id));
                    let pushed = plan.leaving.iter().filter(is_pushed).count();
                    let mut prompt = ResetPrompt {
                        branch: name,
                        from: target,
                        shown,
                        summary: view.summary_of(&to, &plan),
                        to,
                        pushed,
                        unpushed: plan.leaving.len() - pushed,
                        plan,
                        mode,
                    };
                    if !prompt.modes().contains(&mode) {
                        prompt.mode = prompt.modes()[0];
                    }
                    view.prompt = Some(Prompt::Reset(prompt));
                    view.prompt_focus.focus(window, cx);
                    cx.notify();
                });
            });
        }));
    }

    pub fn choose_reset(&mut self, mode: ResetMode, cx: &mut Context<Self>) {
        if let Some(Prompt::Reset(prompt)) = &mut self.prompt {
            prompt.mode = mode;
            cx.notify();
        }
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
    let rows: HashMap<&CommitId, usize> = known
        .iter()
        .enumerate()
        .map(|(row, c)| (&c.id, row))
        .collect();
    let newest_first = |side: &HashSet<CommitId>, other: &HashSet<CommitId>| {
        let mut list: Vec<Commit> = side
            .difference(other)
            .filter_map(|id| commits.get(id).cloned())
            .collect();
        // Commits of the same second keep the order of the graph.
        list.sort_by_key(|commit| {
            let row = rows.get(&commit.id).copied();
            (std::cmp::Reverse(commit.committer.time), row)
        });
        list
    };
    ResetPlan {
        leaving: newest_first(&from_side, &to_side),
        coming: newest_first(&to_side, &from_side),
    }
}

/// The window that asks how to put the branch back.
pub(super) fn reset_card(
    prompt: &ResetPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (danger, muted, hover) = (theme.danger, theme.muted_foreground, theme.list_hover);
    let list_color = theme.muted;
    let choices = prompt.modes().iter().map(|&mode| {
        let (label, hint) = match mode {
            ResetMode::Soft => (t!("reset.soft"), t!("reset.soft_hint")),
            ResetMode::Mixed => (t!("reset.mixed"), t!("reset.mixed_hint")),
            ResetMode::Keep => (t!("reset.keep"), t!("reset.keep_hint")),
        };
        let mark = if mode == prompt.mode { "◉" } else { "○" };
        div()
            .id(mode.flag())
            .test_support()
            .aria_label(format!("{mark} {label} {}", mode.flag()))
            .flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .on_click(cx.listener(move |view, _, _, cx| view.choose_reset(mode, cx)))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(label.into_owned())
                    .child(div().text_xs().text_color(muted).child(hint.into_owned())),
            )
            .child(
                div()
                    .font_family("Monaco")
                    .text_xs()
                    .text_color(muted)
                    .child(mode.flag()),
            )
    });
    let choices: Vec<_> = choices.collect();
    let (text, lines) = (prompt.text(), prompt.lines());
    let heading = t!(
        "reflog.back.title",
        branch = prompt.branch,
        selector = prompt.shown
    );
    card.child(title(heading))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone())
                .child(text),
        )
        .when(!lines.is_empty(), |card| {
            card.child(
                div()
                    .id("prompt-list")
                    .test_support()
                    .aria_label(lines.join("\n"))
                    .max_h(zoomed(120.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .bg(list_color)
                    .font_family("Monaco")
                    .text_xs()
                    .children(lines),
            )
        })
        .when_some(prompt.warning(), |card, warning| {
            card.child(
                div()
                    .id("prompt-warning")
                    .test_support()
                    .aria_label(warning.clone())
                    .text_color(danger)
                    .child(warning),
            )
        })
        .child(div().text_color(muted).child(t!("reset.question")))
        .child(div().flex().flex_col().gap_1().children(choices))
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
                t!("reflog.back.confirm", branch = prompt.branch),
                Look::Main,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}
