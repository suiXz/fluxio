//! Putting the current branch on another commit, from the graph or the reflog: which commits
//! leave it, and what becomes of their changes.

use std::collections::{BTreeSet, HashMap, HashSet};

use fluxio_core::{ChangeArea, ChangeStatus, Commit, CommitId, Head, RepositoryReader};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::reset::ResetMode;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AppContext, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::marks::Mark;
use super::picking::{Pick, PickEntry};
use super::repo_view::RepoView;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::model::commits::Commits;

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
    /// Files git does not follow that a hard reset would replace for good.
    replaced: Vec<String>,
    mode: ResetMode,
}

impl ResetPrompt {
    /// Whether only the uncommitted changes go.
    fn stays(&self) -> bool {
        self.from == self.to
    }

    /// Never by the Enter key alone.
    pub(super) fn erases(&self) -> bool {
        self.mode == ResetMode::Hard
    }

    /// Off the branch, a kept index would show the opposite of what the other side brings.
    fn modes(&self) -> &'static [ResetMode] {
        match self.plan.coming.is_empty() {
            _ if self.stays() => &[ResetMode::Hard],
            true => &ResetMode::ALL,
            false => &[ResetMode::Keep, ResetMode::Hard],
        }
    }

    pub(super) fn action(&self) -> GitAction {
        GitAction::ResetBranch {
            branch: self.branch.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            mode: self.mode,
            replaced: match self.erases() {
                true => self.replaced.clone(),
                false => Vec::new(),
            },
        }
    }

    fn text(&self) -> String {
        let (branch, sha, summary) = (&self.branch, self.to.short(), &self.summary);
        let text = match self.plan.leaving.len() {
            _ if self.stays() => t!("reset.stays", branch = branch),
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
        let there = self.snapshot().and_then(|s| s.head.target()) == Some(id);
        let busy = self.busy_reason().or_else(|| self.no_branch_reason());
        // The changes in progress can still be erased there.
        if there && !self.erased_files().is_empty() {
            return PickEntry {
                label: t!("reset.stays_menu").into_owned(),
                reason: busy,
                pick: Pick::EraseChanges(id.clone()),
            };
        }
        let there = there.then(|| t!("reset.already", branch = self.head_name()).into_owned());
        PickEntry {
            label: t!("reflog.back.menu", branch = self.head_name()).into_owned(),
            reason: busy.or(there),
            pick: Pick::ResetHere(id.clone()),
        }
    }

    /// Changes in progress a hard reset erases: every one but the new files.
    fn erased_files(&self) -> Vec<String> {
        let staged = self.working.files(ChangeArea::Staged).iter();
        let unstaged = self.working.files(ChangeArea::Unstaged).iter();
        let changed = unstaged.filter(|file| file.status != ChangeStatus::Added);
        let files: BTreeSet<String> = staged.chain(changed).map(|f| f.path.clone()).collect();
        files.into_iter().collect()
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
        if self.waits_for_history(cx) {
            return;
        }
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Head::Branch { name, target } = snapshot.head.clone() else {
            return;
        };
        let commits = snapshot.all_commits().clone();
        let reader = self.reader.clone();
        let (from, wanted) = (target.clone(), to.clone());
        let root = self.path().to_path_buf();
        let git = ready_git(cx);
        let task = cx.background_spawn(async move {
            let plan = reset_plan(reader.as_ref(), &commits, &from, &wanted);
            // Without the list, git runs no hard reset: it is read again just before.
            let replaced = git.await.and_then(|(program, env)| {
                let program = program.path;
                Git { program, env, root }.replaced_by(&wanted).ok()
            });
            (plan, replaced.unwrap_or_default())
        });
        let window_handle = window.window_handle();
        self._reset_load = Some(cx.spawn(async move |this, cx| {
            let (plan, replaced) = task.await;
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
                        replaced,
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
            .and_then(|s| s.all_commits().find(id).cloned());
        known
            .or_else(|| plan.coming.iter().find(|c| &c.id == id).cloned())
            .map(|commit| commit.summary)
            .unwrap_or_default()
    }
}

/// Follows both back to the known history, then compares what `from` and `to` each reach.
pub fn reset_plan(
    reader: &dyn RepositoryReader,
    known: &Commits,
    from: &CommitId,
    to: &CommitId,
) -> ResetPlan {
    let history = known.history();
    // Commits off the branches are read one by one until they join the known history.
    let mut lost: HashMap<CommitId, Commit> = HashMap::new();
    let mut stack = vec![from.clone(), to.clone()];
    while let Some(id) = stack.pop() {
        if history.row_of(&id).is_some() || lost.contains_key(&id) || lost.len() >= LOST_WALK {
            continue;
        }
        let Ok(details) = reader.commit_details(&id) else {
            continue;
        };
        stack.extend(details.commit.parents.iter().cloned());
        lost.insert(id, details.commit);
    }
    // The known commits that each side reaches, and the lost ones.
    let reach = |start: &CommitId| {
        let (mut tips, mut seen) = (Vec::new(), HashSet::new());
        let mut stack = vec![start.clone()];
        while let Some(id) = stack.pop() {
            if let Some(row) = history.row_of(&id) {
                tips.push(row);
            } else if let Some(commit) = lost.get(&id)
                && seen.insert(id)
            {
                stack.extend(commit.parents.iter().cloned());
            }
        }
        (history.reached(tips), seen)
    };
    let (from_side, to_side) = (reach(from), reach(to));
    type Side = (Vec<bool>, HashSet<CommitId>);
    let newest_first = |side: &Side, other: &Side| {
        let rows = (0..history.len()).filter(|row| side.0[*row] && !other.0[*row]);
        let rows = rows.map(|row| (known[row].clone(), Some(row)));
        let off = side.1.difference(&other.1);
        let off = off.filter_map(|id| Some((lost.get(id)?.clone(), None)));
        let mut list: Vec<(Commit, Option<usize>)> = rows.chain(off).collect();
        // Commits of the same second keep the order of the graph.
        list.sort_by_key(|(commit, row)| (std::cmp::Reverse(commit.committer.time), *row));
        list.into_iter().map(|(commit, _)| commit).collect()
    };
    ResetPlan {
        leaving: newest_first(&from_side, &to_side),
        coming: newest_first(&to_side, &from_side),
    }
}

/// The window that asks how to put the branch back.
pub(super) fn reset_card(
    view: &RepoView,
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
            ResetMode::Hard => (t!("reset.hard"), t!("reset.hard_hint")),
        };
        let mark = Mark::choice(mode == prompt.mode);
        div()
            .id(mode.flag())
            .test_support()
            .aria_label(format!("{mark} {label} {}", mode.flag()))
            .flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .on_click(cx.listener(move |view, _, _, cx| view.choose_reset(mode, cx)))
            .when(mode == ResetMode::Hard, |choice| choice.text_color(danger))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(label.into_owned())
                    .child(div().text_xs().text_color(muted).child(hint.into_owned())),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(code_font(cx))
                    .text_xs()
                    .text_color(muted)
                    .child(mode.flag()),
            )
    });
    let choices: Vec<_> = choices.collect();
    let (text, lines) = (prompt.text(), prompt.lines());
    let heading = match prompt.stays() {
        true => t!("reset.stays_title"),
        false => t!(
            "reflog.back.title",
            branch = prompt.branch,
            selector = prompt.shown
        ),
    };
    // The buttons stay in sight in a small window.
    let body = div()
        .id("reset-body")
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3()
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
                    .flex_none()
                    .test_support()
                    .aria_label(lines.join("\n"))
                    .max_h(zoomed(120.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded(zoomed(skin(cx).row_radius))
                    .bg(list_color)
                    .font_family(code_font(cx))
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
        .when(!prompt.stays(), |card| {
            card.child(div().text_color(muted).child(t!("reset.question")))
        })
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .children(choices),
        )
        .when(prompt.erases(), |body| {
            let gone = view.erased_files();
            body.children(file_list(
                "reset-erased",
                t!("reset.erased"),
                gone,
                muted,
                cx,
            ))
        });
    // What no undo brings back stays in sight too.
    let replaced = match prompt.erases() {
        true => prompt.replaced.clone(),
        false => Vec::new(),
    };
    let label = t!("reset.replaced");
    let replaced = file_list("reset-replaced", label, replaced, danger, cx);
    card.child(title(heading))
        .child(body)
        .children(replaced)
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
                match prompt.erases() {
                    true => t!("reset.hard"),
                    false => t!("reflog.back.confirm", branch = prompt.branch),
                },
                match prompt.erases() {
                    true => Look::Danger,
                    false => Look::Main,
                },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// Files under a line that says what happens to them; nothing without any.
fn file_list(
    id: &'static str,
    label: std::borrow::Cow<'static, str>,
    files: Vec<String>,
    color: gpui_kit::Hsla,
    cx: &Context<RepoView>,
) -> Option<impl IntoElement> {
    let spoken = format!("{label}\n{}", files.join("\n"));
    let list = div()
        .id((id, 0usize))
        .max_h(zoomed(100.))
        .overflow_y_scroll()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().muted)
        .font_family(code_font(cx))
        .text_xs()
        .children(files.iter().cloned());
    (!files.is_empty()).then(|| {
        div()
            .id(id)
            .test_support()
            .aria_label(spoken)
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(color).child(label.into_owned()))
            .child(list)
    })
}
