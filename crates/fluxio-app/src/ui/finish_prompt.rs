//! The window that finishes a branch of GitFlow: what will be done, and the conflicts to expect.

use fluxio_core::{ChangeArea, ChangeStatus, FlowKind, FlowStep, GitRef, RefKind};
use fluxio_git::actions::{Git, GitAction, GitProblem, MergeMode};
use fluxio_git::finish_flow::{FinishFlow, FinishedFlow, Forecast};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, Context, Entity, Subscription, Task, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::form::marked;
use super::gitflow::{answers, error_line, note};
use super::repo_view::RepoView;
use super::squash_prompt::{Gathered, SquashMessage};
use crate::git_choice::ready_git;
use crate::i18n::{edit_menu, explain_git_problem};

/// Asks how to finish a branch.
pub struct FinishPrompt {
    /// Everything but what is typed.
    finish: FinishFlow,
    /// The message of the tag.
    message: Option<Entity<InputState>>,
    /// The message of a single commit, for a feature.
    pub(super) squash: Option<SquashMessage>,
    squashes: bool,
    /// The remote that a push would go to.
    remote: Option<String>,
    /// The branches the remote is ahead of; the window only says so while there are some.
    late: Vec<Late>,
    forecasts: Vec<Forecast>,
    _forecast: Task<()>,
    _events: Option<Subscription>,
}

/// A branch that is behind the one it follows.
struct Late {
    branch: String,
    upstream: String,
    behind: usize,
    /// What brings it up to date, unless it has commits of its own.
    update: Option<GitAction>,
}

impl FinishPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(message) = &self.message {
            message.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// Whether the keyboard goes to a field of the window.
    pub(super) fn is_typed(&self) -> bool {
        self.late.is_empty() && (self.message.is_some() || self.squashes)
    }

    /// What to do as the window says it; nothing while a message is missing.
    fn finish(&self, cx: &App) -> Option<FinishFlow> {
        let mut finish = self.finish.clone();
        if let (Some((_, message)), Some(field)) = (&mut finish.tag, &self.message) {
            *message = field.read(cx).value().trim().to_owned();
            if message.is_empty() {
                return None;
            }
        }
        if let Some(squash) = self.squash.as_ref().filter(|_| self.squashes) {
            finish.squash = Some(squash.message(cx)?);
        }
        Some(finish)
    }
}

/// What is finished, in the current language.
fn finish_title(kind: FlowKind, name: &str) -> String {
    match kind {
        FlowKind::Feature => t!("flow.finish.feature", name = name),
        FlowKind::Release => t!("flow.finish.release", name = name),
        FlowKind::Hotfix => t!("flow.finish.hotfix", name = name),
    }
    .into_owned()
}

/// Names one after the other, as they are said.
fn listed(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => {
            t!("flow.and", first = first.join(", "), last = last).into_owned()
        }
        _ => names.concat(),
    }
}

/// What a branch of this kind is asked to do, from its menu or the palette.
pub(super) fn finish_command(kind: FlowKind, name: &str, language: &str) -> String {
    match kind {
        FlowKind::Feature => t!("flow.finish_menu.feature", locale = language, name = name),
        FlowKind::Release => t!("flow.finish_menu.release", locale = language, name = name),
        FlowKind::Hotfix => t!("flow.finish_menu.hotfix", locale = language, name = name),
    }
    .into_owned()
}

impl RepoView {
    /// The kind and the short name of a local branch of GitFlow.
    pub(super) fn flow_part(&self, git_ref: &GitRef) -> Option<(FlowKind, String)> {
        let is_local = git_ref.kind == RefKind::LocalBranch;
        let flow = self.flow().filter(|_| is_local)?;
        let (kind, name) = flow.part_of(&git_ref.name)?;
        Some((kind, name.to_owned()))
    }

    /// Why a branch cannot be finished now.
    pub(super) fn finish_reason(&self) -> Option<String> {
        let busy = self.snapshot()?.operation.is_some();
        busy.then(|| t!("pick.busy").into_owned())
    }

    /// Files that git follows and that have changes: a merge could mix them with its own.
    fn has_followed_changes(&self) -> bool {
        let is_new = |status| status == ChangeStatus::Added;
        let mut unstaged = self.working.files(ChangeArea::Unstaged).iter();
        !self.working.files(ChangeArea::Staged).is_empty()
            || unstaged.any(|file| !is_new(file.status))
    }

    /// Asks how to finish a branch of GitFlow.
    pub fn ask_finish_flow(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits_for_history(cx) {
            return;
        }
        if self.finish_reason().is_some() {
            return;
        }
        let Some(git_ref) = self.local_branch(branch).cloned() else {
            return;
        };
        let (Some((kind, name)), Some(flow)) = (self.flow_part(&git_ref), self.flow()) else {
            return;
        };
        let into = match kind {
            FlowKind::Feature => vec![&flow.develop],
            FlowKind::Release | FlowKind::Hotfix => vec![&flow.main, &flow.develop],
        };
        let into: Vec<_> = into
            .into_iter()
            .filter_map(|name| Some((name.clone(), self.local_branch(name)?.target.clone())))
            .collect();
        let late = into
            .iter()
            .filter_map(|(name, _)| self.late(name))
            .collect();
        let tag = (kind != FlowKind::Feature).then(|| {
            let message = t!("flow.finish.version", name = name).into_owned();
            (format!("{}{name}", flow.tag), message)
        });
        let message = tag.as_ref().map(|(_, message)| {
            let message = message.clone();
            cx.new(|cx| InputState::new(window, cx).default_value(message))
        });
        let events = message.as_ref().map(|field| {
            cx.subscribe_in(
                field,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
        });
        let develop = into.last().map(|(_, at)| at.clone());
        let gathered = self.snapshot().zip(develop).map(|(snapshot, develop)| {
            Gathered::new(&snapshot.only_in(&git_ref.target, &develop).all())
        });
        let squash = gathered
            .filter(|_| kind == FlowKind::Feature)
            .map(|gathered| SquashMessage::new(gathered, window, cx));
        let finish = FinishFlow {
            kind,
            name,
            branch: branch.to_owned(),
            at: git_ref.target,
            into,
            tag,
            squash: None,
            keep: false,
            push: None,
        };
        let prompt = FinishPrompt {
            _forecast: self.foresee_finish(finish.clone(), cx),
            finish,
            message,
            squash,
            squashes: false,
            remote: self.remotes().into_iter().next(),
            late,
            forecasts: Vec::new(),
            _events: events,
        };
        if prompt.is_typed() {
            prompt.focus(window, cx);
        }
        self.prompt = Some(Prompt::Finish(prompt));
        cx.notify();
    }

    /// Asks git which merges will meet conflicts; the window does not wait for it.
    fn foresee_finish(&self, finish: FinishFlow, cx: &mut Context<Self>) -> Task<()> {
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let git = Git { program, env, root };
            let told = cx.background_spawn(async move { git.forecast_flow(&finish) });
            let told = told.await;
            let _ = this.update(cx, |view, cx| {
                view.change_finish(|prompt| prompt.forecasts = told, cx)
            });
        })
    }

    fn change_finish(&mut self, change: impl FnOnce(&mut FinishPrompt), cx: &mut Context<Self>) {
        if let Some(Prompt::Finish(prompt)) = &mut self.prompt {
            change(prompt);
            cx.notify();
        }
    }

    /// How far `branch` is behind the one it follows, as last seen here.
    fn late(&self, branch: &str) -> Option<Late> {
        let snapshot = self.snapshot()?;
        let state = snapshot.branch_state(branch).filter(|s| s.behind > 0)?;
        let upstream = state.tracking.upstream.as_ref()?;
        let mut refs = snapshot.refs.iter();
        let to = refs.find(|r| r.full_name == upstream.full_name);
        let here = self.local_branch(branch)?;
        let update = to.filter(|_| state.ahead == 0).map(|to| {
            let to = to.target.clone();
            match self.is_current_ref(here) {
                true => GitAction::Merge {
                    commit: to,
                    mode: MergeMode::FastForwardOnly,
                    message: String::new(),
                },
                false => GitAction::MoveBranch {
                    branch: branch.to_owned(),
                    from: here.target.clone(),
                    to,
                },
            }
        });
        Some(Late {
            branch: branch.to_owned(),
            upstream: upstream.name.clone(),
            behind: state.behind,
            update,
        })
    }

    /// Goes on although the server has commits that are not here.
    fn finish_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_finish(|prompt| prompt.late.clear(), cx);
        if let Some(Prompt::Finish(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        }
    }

    /// Brings the late branches up to date with what was already fetched.
    fn update_late(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Finish(prompt)) = &mut self.prompt else {
            return;
        };
        let updates = prompt.late.drain(..).filter_map(|late| late.update);
        let mut updates = updates.collect::<Vec<_>>().into_iter();
        if self.is_acting() {
            return;
        }
        let first = updates.next();
        self.queue = updates.collect();
        self.close_prompt(cx);
        self.focus_center(window, cx);
        if let Some(first) = first {
            self.run_action(first, cx);
        }
    }

    /// Why the branch cannot be finished as the window says.
    fn finish_error(&self, prompt: &FinishPrompt) -> Option<String> {
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        let is_taken = prompt.finish.tag.as_ref().is_some_and(|(tag, _)| {
            let mut tags = refs.iter().filter(|r| r.kind == RefKind::Tag);
            tags.any(|r| r.name == *tag)
        });
        let problem = match () {
            _ if self.has_followed_changes() => GitProblem::ChangesFirst,
            _ if is_taken => GitProblem::TagExists,
            _ => return None,
        };
        Some(explain_git_problem(&problem))
    }

    pub(super) fn prompted_finish(&self, prompt: &FinishPrompt, cx: &App) -> Option<GitAction> {
        if !prompt.late.is_empty() || self.finish_error(prompt).is_some() {
            return None;
        }
        let finish = prompt.finish(cx)?;
        Some(GitAction::FinishFlow(Box::new(finish)))
    }

    /// What is said once a branch is finished.
    pub(super) fn finished_message(&self, finished: &FinishedFlow) -> (String, String) {
        let name = &finished.name;
        let title = match finished.kind {
            FlowKind::Feature => t!("flow.done.finish_feature", name = name),
            FlowKind::Release => t!("flow.done.finish_release", name = name),
            FlowKind::Hotfix => t!("flow.done.finish_hotfix", name = name),
        };
        let branches = finished.moved.iter().map(|moved| moved.branch.as_str());
        let tag = finished.tag.iter().map(|(name, _)| name.as_str());
        let text = match &finished.sent {
            Some(remote) => {
                let names: Vec<&str> = branches.chain(tag).collect();
                t!("flow.done.sent", names = listed(&names), remote = remote)
            }
            None => {
                let names: Vec<&str> = branches.collect();
                t!("flow.done.joined", names = listed(&names))
            }
        };
        (title.into_owned(), text.into_owned())
    }
}

/// What each step does, and what is known of it beforehand.
fn steps(prompt: &FinishPrompt, cx: &App) -> impl IntoElement + use<> {
    let (finish, muted) = (&prompt.finish, cx.theme().muted_foreground);
    let border = cx.theme().border;
    let tag = finish.tag.as_ref().map(|(tag, _)| tag.as_str());
    let first = finish.into.first().map(|(name, _)| name.as_str());
    let mut forecasts = prompt.forecasts.iter();
    let steps = finish.steps().into_iter().enumerate().map(|(i, step)| {
        let mut forecast = None;
        let text = match &step {
            FlowStep::Merge(into) => {
                forecast = forecasts.next();
                match tag.filter(|_| Some(into.as_str()) != first) {
                    Some(tag) => t!("flow.step.merge_tag", name = tag, into = into),
                    None if prompt.squashes => {
                        t!("flow.step.squash", name = finish.branch, into = into)
                    }
                    None => t!("flow.step.merge", name = finish.branch, into = into),
                }
            }
            FlowStep::Tag => t!(
                "flow.step.tag",
                name = tag.unwrap_or_default(),
                into = first.unwrap_or_default()
            ),
            FlowStep::Delete => t!("flow.step.delete", name = finish.branch),
            FlowStep::Push => t!(
                "flow.step.push",
                remote = finish.push.as_deref().unwrap_or_default()
            ),
        };
        let (told, color) = match forecast {
            Some(Forecast::Clean) => (t!("flow.forecast.clean").into_owned(), muted),
            Some(Forecast::Conflicts(files)) => {
                let told = match files.len() {
                    1 => t!("operation.conflicts.one", count = 1),
                    count => t!("operation.conflicts.other", count = count),
                };
                (told.into_owned(), cx.theme().warning)
            }
            Some(Forecast::Unknown) | None => (String::new(), muted),
        };
        let label = match told.is_empty() {
            true => text.to_string(),
            false => format!("{text}, {told}"),
        };
        div()
            .id(("flow-step", i))
            .test_support()
            .aria_label(label)
            .py_1p5()
            .flex()
            .gap_2()
            .when(i > 0, |row| row.border_t_1().border_color(border))
            .child(
                div()
                    .w_4()
                    .flex_none()
                    .text_color(muted)
                    .child((i + 1).to_string()),
            )
            .child(div().flex_1().min_w_0().child(text.into_owned()))
            .child(div().flex_none().text_xs().text_color(color).child(told))
    });
    div().flex().flex_col().children(steps)
}

/// A box to tick, with its text.
fn choice(
    id: &'static str,
    text: String,
    ticked: bool,
    cx: &mut Context<RepoView>,
    change: impl Fn(&mut FinishPrompt, bool) + 'static,
) -> AnyElement {
    let tick = cx.listener(move |view, ticked: &bool, _, cx| {
        view.change_finish(|prompt| change(prompt, *ticked), cx)
    });
    div()
        .id(id)
        .test_support()
        .aria_label(marked(&text, ticked))
        .child(
            Checkbox::new((id, 0usize))
                .label(text)
                .checked(ticked)
                .on_click(tick),
        )
        .into_any_element()
}

pub(super) fn finish_card(
    view: &RepoView,
    prompt: &FinishPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let finish = &prompt.finish;
    let card = card.child(title(finish_title(finish.kind, &finish.name)));
    if !prompt.late.is_empty() {
        return late_card(prompt, card, cx).into_any_element();
    }
    let error = view.finish_error(prompt);
    let ready = view.prompted_finish(prompt, cx).is_some();
    let push = prompt.remote.clone().map(|remote| {
        let names = finish.into.iter().map(|(name, _)| name.as_str());
        let names: Vec<&str> = names
            .chain(finish.tag.iter().map(|(name, _)| name.as_str()))
            .collect();
        let text = t!("flow.finish.push", names = listed(&names), remote = remote);
        let ticked = finish.push.is_some();
        choice(
            "flow-push",
            text.into_owned(),
            ticked,
            cx,
            move |prompt, push| prompt.finish.push = push.then(|| remote.clone()),
        )
    });
    let squash = prompt.squash.is_some().then(|| {
        let text = t!("flow.finish.squash").into_owned();
        let set = |prompt: &mut FinishPrompt, ticked| prompt.squashes = ticked;
        choice("flow-squash", text, prompt.squashes, cx, set)
    });
    let fields = prompt.squash.as_ref().filter(|_| prompt.squashes);
    let keep = choice(
        "flow-keep",
        t!("flow.finish.keep").into_owned(),
        finish.keep,
        cx,
        |prompt, keep| prompt.finish.keep = keep,
    );
    let message = prompt.message.as_ref().map(|field| {
        let label = t!("flow.finish.message");
        let muted = cx.theme().muted_foreground;
        let input = Input::new(field)
            .id("flow-message")
            .aria_label(label.clone())
            .context_menu(edit_menu);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(muted).child(label))
            .child(input)
    });
    card.child(steps(prompt, cx))
        .children(message)
        .children(squash)
        .children(fields.map(SquashMessage::fields))
        .child(keep)
        .children(push)
        .child(note(t!("flow.finish.note").into_owned(), cx))
        .children(error.map(|error| error_line(error, cx)))
        .child(answers(t!("flow.finish.confirm").into_owned(), ready, cx))
        .into_any_element()
}

/// Says that the server has more, before the push that it would refuse.
fn late_card(
    prompt: &FinishPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let lines = prompt.late.iter().map(|late| {
        let (name, upstream, count) = (&late.branch, &late.upstream, late.behind);
        let line = match count {
            1 => t!("flow.late.one", name = name, upstream = upstream),
            _ => t!(
                "flow.late.other",
                name = name,
                upstream = upstream,
                count = count
            ),
        };
        line.into_owned()
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    let can_update = prompt.late.iter().all(|late| late.update.is_some());
    let hint = match can_update {
        true => t!("flow.late.update_first"),
        false => t!("flow.late.pull_first"),
    };
    let cancel = button(
        "prompt-cancel",
        t!("branch.cancel"),
        Look::Plain,
        cx,
        |view, _, cx| view.close_prompt(cx),
    );
    let anyway = button(
        "flow-anyway",
        t!("flow.late.anyway"),
        Look::Plain,
        cx,
        |view, window, cx| view.finish_anyway(window, cx),
    );
    let update = can_update.then(|| {
        let text = t!("flow.late.update");
        button("flow-update", text, Look::Main, cx, |view, window, cx| {
            view.update_late(window, cx)
        })
    });
    card.child(
        div()
            .id("flow-late")
            .test_support()
            .aria_label(text.clone())
            .text_color(cx.theme().warning)
            .child(text),
    )
    .child(note(hint.into_owned(), cx))
    .child(buttons([cancel, anyway].into_iter().chain(update)))
}
