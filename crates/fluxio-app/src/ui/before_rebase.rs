//! Putting the current branch back where it was before one of its rebases, with the commits made
//! since.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use fluxio_core::{Commit, CommitId, Head, RebasePlan, RebaseStep, RefKind};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::rehearsal::{Forecast, Untold};
use fluxio_git::reset::ResetMode;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Task, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::form::marked;
use super::marks::Mark;
use super::past_rebases::{PastRebase, Place, RebaseSort, past_rebases};
use super::patch_apply::StopOnDrop;
use super::rebase_forecast::files_text;
use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_read_error;
use crate::model::format::full_date;

/// Asks which rebase to undo, and which commits made since come along.
pub struct BeforeRebasePrompt {
    branch: String,
    head: CommitId,
    rebases: Vec<PastRebase>,
    chosen: usize,
    /// Commits made since that stay out.
    left_out: HashSet<CommitId>,
    /// Nothing while git looks.
    told: Option<Result<Forecast, Untold>>,
    running: Option<(Task<()>, StopOnDrop)>,
}

impl BeforeRebasePrompt {
    fn rebase(&self) -> &PastRebase {
        &self.rebases[self.chosen]
    }

    /// Commits that come along, the newest first.
    fn taken(&self) -> Vec<&Commit> {
        let since = self.rebase().since.iter();
        since
            .filter(|commit| !self.left_out.contains(&commit.id))
            .collect()
    }

    /// Where the branch goes, and whether a force push is needed then.
    pub(super) fn goes_to(&self) -> (CommitId, bool) {
        (self.rebase().before.clone(), self.rebase().needs_force)
    }

    pub(super) fn action(&self) -> GitAction {
        let taken = self.taken();
        let to = self.rebase().before.clone();
        let Some(base) = taken.last().and_then(|oldest| oldest.parents.first()) else {
            return GitAction::ResetBranch {
                branch: self.branch.clone(),
                from: self.head.clone(),
                to,
                mode: ResetMode::Keep,
                replaced: Vec::new(),
            };
        };
        let steps = taken.iter().map(|commit| {
            let summary = commit.summary.as_str();
            RebaseStep::new(commit.id.clone(), summary, summary)
        });
        GitAction::RebaseInteractive {
            onto: to,
            plan: RebasePlan::new(base.clone(), steps.collect()),
            branches: Vec::new(),
            autostash: true,
        }
    }

    /// What is said of the commits made since.
    fn forecast(&self) -> Option<(bool, String)> {
        let taken = self.taken();
        if taken.is_empty() {
            return None;
        }
        Some(match &self.told {
            None => (true, t!("rebase.looking").into_owned()),
            Some(Err(Untold::OldGit)) => (true, t!("rebase.old_git").into_owned()),
            Some(Err(_)) => (true, t!("before_rebase.untold").into_owned()),
            Some(Ok(forecast)) => match &forecast.stop {
                Some(stop) => {
                    let commit = taken.iter().rev().nth(stop.at)?;
                    let (name, files) = (&commit.summary, files_text(&stop.files));
                    let text = t!("rebase.will_stop", name = name, files = files);
                    (false, text.into_owned())
                }
                None if forecast.checked < forecast.total => {
                    let text = t!("rebase.checked_up_to", count = forecast.checked);
                    (true, text.into_owned())
                }
                None => (true, t!("before_rebase.clean").into_owned()),
            },
        })
    }

    /// What else changes.
    fn notes(&self) -> Vec<String> {
        let rebase = self.rebase();
        let mut notes = Vec::new();
        match self.left_out.len() {
            0 => {}
            1 => notes.push(t!("before_rebase.left.one")),
            count => notes.push(t!("before_rebase.left.other", count = count)),
        }
        match rebase.merges {
            0 => {}
            1 => notes.push(t!("before_rebase.merges.one")),
            count => notes.push(t!("before_rebase.merges.other", count = count)),
        }
        match rebase.brought {
            0 => {}
            1 => notes.push(t!("before_rebase.brought.one")),
            count => notes.push(t!("before_rebase.brought.other", count = count)),
        }
        if rebase.needs_force {
            notes.push(t!("before_rebase.force", branch = self.branch));
        }
        notes.into_iter().map(|note| note.into_owned()).collect()
    }
}

/// What a rebase did, under its date.
fn what(rebase: &PastRebase) -> String {
    let count = rebase.count;
    let text = match (&rebase.sort, count) {
        (RebaseSort::Moved, _) => t!("before_rebase.moved"),
        (RebaseSort::InPlace, 1) => t!("before_rebase.in_place.one"),
        (RebaseSort::InPlace, _) => t!("before_rebase.in_place.other", count = count),
        (RebaseSort::Pulled, 1) => t!("before_rebase.pulled.one"),
        (RebaseSort::Pulled, _) => t!("before_rebase.pulled.other", count = count),
        (RebaseSort::Onto(name), 1) => t!("before_rebase.onto.one", name = name),
        (RebaseSort::Onto(name), _) => t!("before_rebase.onto.other", count = count, name = name),
    };
    text.into_owned()
}

impl RepoView {
    /// Lists the rebases of the current branch; the one that ended on `ended` is chosen first.
    pub fn ask_before_rebase(
        &mut self,
        ended: Option<CommitId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_acting() || self.waits_for_history(cx) {
            return;
        }
        if let Some(reason) = self.busy_reason().or_else(|| self.no_branch_reason()) {
            return self.say_no_way_back(reason, cx);
        }
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Head::Branch { name, target } = snapshot.head.clone() else {
            return;
        };
        let followed = self.head_state().and_then(|s| s.tracking.upstream.as_ref());
        let followed = followed.map(|upstream| upstream.name.clone());
        let branches = snapshot.refs.iter().filter(|r| r.kind != RefKind::Tag);
        let others: Vec<(String, CommitId)> = branches
            .filter(|r| r.name != name)
            .map(|r| (r.name.clone(), r.target.clone()))
            .collect();
        let upstream = others
            .iter()
            .find(|(other, _)| Some(other) == followed.as_ref());
        let upstream = upstream.map(|(_, at)| at.clone());
        let (commits, reader) = (snapshot.all_commits().clone(), self.reader.clone());
        let (branch, head) = (name.clone(), target.clone());
        let look = cx.background_spawn(async move {
            let place = Place {
                branch: &branch,
                head: &head,
                upstream: upstream.as_ref(),
                others: &others,
            };
            past_rebases(reader.as_ref(), &commits, &place)
        });
        self._before_rebase = Some(cx.spawn_in(window, async move |this, cx| {
            let looked = look.await;
            let _ = this.update_in(cx, |view, window, cx| {
                // The branch went elsewhere meanwhile.
                if view.snapshot().and_then(|s| s.head.target()) != Some(&target) {
                    return;
                }
                let rebases = match looked {
                    Ok(rebases) => rebases,
                    Err(err) => return view.say_no_way_back(explain_read_error(&err), cx),
                };
                let is_asked = |rebase: &PastRebase| {
                    let mut ended = ended.iter();
                    ended.all(|id| rebase.ended_on(id))
                };
                let Some(chosen) = rebases.iter().position(is_asked) else {
                    let reason = match ended {
                        Some(_) => t!("before_rebase.nothing"),
                        None => t!("before_rebase.none", branch = name),
                    };
                    return view.say_no_way_back(reason.into_owned(), cx);
                };
                view.prompt = Some(Prompt::BeforeRebase(BeforeRebasePrompt {
                    branch: name,
                    head: target,
                    rebases,
                    chosen,
                    left_out: HashSet::new(),
                    told: None,
                    running: None,
                }));
                view.prompt_focus.focus(window, cx);
                view.rehearse_way_back(cx);
            });
        }));
    }

    fn say_no_way_back(&mut self, reason: String, cx: &mut Context<Self>) {
        let title = t!("before_rebase.no_way").into_owned();
        self.announce_refused(title, reason, None, cx);
    }

    fn asked_way_back(&mut self) -> Option<&mut BeforeRebasePrompt> {
        match &mut self.prompt {
            Some(Prompt::BeforeRebase(prompt)) => Some(prompt),
            _ => None,
        }
    }

    /// Tries the commits made since on the old place of the branch.
    fn rehearse_way_back(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        let Some(prompt) = self.asked_way_back() else {
            return;
        };
        let taken = prompt.taken();
        let commits: Vec<CommitId> = taken.iter().rev().map(|commit| commit.id.clone()).collect();
        let onto = prompt.rebase().before.clone();
        (prompt.told, prompt.running) = (None, None);
        if commits.is_empty() {
            return;
        }
        let stopped = Arc::<AtomicBool>::default();
        let stop = StopOnDrop(stopped.clone());
        let task = cx.spawn(async move |this, cx| {
            let told = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let git = Git { program, env, root };
                    cx.background_spawn(async move {
                        git.rehearse(&mut None, &onto, &commits, &stopped)
                    })
                    .await
                }
                None => Err(Untold::Unreadable),
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(prompt) = view.asked_way_back() {
                    prompt.told = Some(told);
                    cx.notify();
                }
            });
        });
        if let Some(prompt) = self.asked_way_back() {
            prompt.running = Some((task, stop));
        }
    }

    fn choose_rebase(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(prompt) = self.asked_way_back() {
            prompt.chosen = index;
            prompt.left_out.clear();
            self.rehearse_way_back(cx);
        }
    }

    fn take_since(&mut self, commit: CommitId, takes: bool, cx: &mut Context<Self>) {
        if let Some(prompt) = self.asked_way_back() {
            match takes {
                true => prompt.left_out.remove(&commit),
                false => prompt.left_out.insert(commit),
            };
            self.rehearse_way_back(cx);
        }
    }

    /// Shows what changed between the chosen place and now.
    fn compare_way_back(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.asked_way_back() else {
            return;
        };
        let (before, head) = (prompt.rebase().before.clone(), prompt.head.clone());
        let branch = prompt.branch.clone();
        let label = t!("before_rebase.label", sha = before.short()).into_owned();
        self.close_prompt(cx);
        self.reflog = None;
        self.compare_commits(before, label, head, branch, cx);
    }
}

fn line(sign: Option<(Sign, gpui_kit::Hsla)>, text: String) -> impl IntoElement {
    div()
        .flex()
        .gap_2()
        .text_xs()
        .children(sign.map(|(sign, color)| div().flex_none().text_color(color).child(sign)))
        .child(div().min_w_0().child(text))
}

/// A list that scrolls when it is long.
fn list(id: &'static str, height: f32) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .flex_none()
        .max_h(zoomed(height))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1()
}

pub(super) fn before_rebase_card(
    prompt: &BeforeRebasePrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let rebases = list("before-rebases", 180.).children(rebase_rows(prompt, cx));
    let since = &prompt.rebase().since;
    let commits = since.iter().enumerate().map(|(index, commit)| {
        let (id, taken) = (commit.id.clone(), !prompt.left_out.contains(&commit.id));
        div()
            .id(("since", index))
            .test_support()
            .aria_label(marked(&commit.summary, taken))
            .child(
                Checkbox::new(("since-box", index))
                    .label(commit.summary.clone())
                    .checked(taken)
                    .on_click(cx.listener(move |view, taken: &bool, _, cx| {
                        view.take_since(id.clone(), *taken, cx)
                    })),
            )
    });
    let commits = list("since-list", 160.).children(commits.collect::<Vec<_>>());
    let muted = cx.theme().muted_foreground;
    let heading = match since.is_empty() {
        true => div().text_color(muted).child(t!("before_rebase.no_since")),
        false => div()
            .child(div().font_semibold().child(t!("before_rebase.since")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("before_rebase.since_hint")),
            ),
    };
    let told = prompt.forecast().map(|(fine, text)| {
        let theme = cx.theme();
        let clean = matches!(&prompt.told, Some(Ok(f)) if f.stop.is_none() && f.checked == f.total);
        let sign = match fine {
            false => Some((Sign::Alert, theme.warning)),
            true => clean.then_some((Sign::Check, theme.success)),
        };
        div()
            .id("before-forecast")
            .test_support()
            .aria_label(text.clone())
            .child(line(sign, text))
    });
    let notes = prompt.notes();
    let notes = (!notes.is_empty()).then(|| {
        div()
            .id("before-notes")
            .test_support()
            .aria_label(notes.join("\n"))
            .flex()
            .flex_col()
            .gap_1()
            .text_color(muted)
            .children(notes.into_iter().map(|note| line(None, note)))
    });
    let heading_text = t!("before_rebase.title", branch = prompt.branch).into_owned();
    let compare = button(
        "before-compare",
        t!("before_rebase.compare"),
        Look::Plain,
        cx,
        |view, _, cx| view.compare_way_back(cx),
    );
    card.child(title(heading_text))
        .child(rebases)
        .child(div().flex().child(compare))
        .child(heading)
        .child(commits)
        .children(told)
        .children(notes)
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
                t!("before_rebase.confirm"),
                Look::Main,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
        .into_any_element()
}

fn rebase_rows(prompt: &BeforeRebasePrompt, cx: &Context<RepoView>) -> Vec<AnyElement> {
    let app: &App = cx;
    let theme = app.theme();
    let (muted, hover) = (theme.muted_foreground, theme.list_hover);
    let radius = skin(app).row_radius;
    let rows = prompt.rebases.iter().enumerate().map(|(index, rebase)| {
        let mark = Mark::choice(index == prompt.chosen);
        let (date, text) = (full_date(rebase.time), what(rebase));
        div()
            .id(("before-rebase", index))
            .test_support()
            .aria_label(format!("{mark} {text}"))
            .flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(zoomed(radius))
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .on_click(cx.listener(move |view, _, _, cx| view.choose_rebase(index, cx)))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(date)
                    .child(div().truncate().text_xs().text_color(muted).child(text)),
            )
            .into_any_element()
    });
    rows.collect()
}
