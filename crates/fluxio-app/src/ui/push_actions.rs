//! Pushes: where a branch goes, what is asked before, and what is said after.

use fluxio_core::{CommitId, PushTarget, RefKind};
use fluxio_git::actions::{GitAction, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, FontWeight, SharedString, Subscription, TestSupportExt, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, listed, title};
use super::form;
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::i18n::edit_menu;
use crate::model::branch_state::BranchState;
use crate::model::commits::Picked;
use crate::settings::Settings;

/// Asks where a branch goes, when the one it follows has another name.
pub struct DestinationPrompt {
    branch: String,
    /// The branch of the same name.
    own: PushTarget,
    followed: PushTarget,
    /// Commits the followed branch does not have.
    count: usize,
    without_hooks: bool,
}

/// Asks for a remote, and the name of the branch there.
pub struct PushToPrompt {
    branch: String,
    remote: String,
    name: Entity<InputState>,
    follow: bool,
    _events: Subscription,
}

impl PushToPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
    }

    fn target(&self, cx: &App) -> PushTarget {
        PushTarget {
            remote: self.remote.clone(),
            branch: self.name.read(cx).value().trim().to_owned(),
            follow: self.follow,
        }
    }
}

/// What a push would do, as far as this computer knows.
enum Outlook {
    Creates,
    Sends(usize),
    /// Nothing to send.
    Same,
    /// The branch there has this many commits of its own.
    Refused(usize),
    Invalid(String),
}

pub(super) fn name_of(target: &PushTarget) -> String {
    format!("{}/{}", target.remote, target.branch)
}

impl RepoView {
    /// Sends the current branch, as the Push button does.
    pub fn push(&mut self, cx: &mut Context<Self>) {
        self.push_current(false, cx);
    }

    /// Pushes the current branch once without the hook that may refuse it.
    pub fn push_without_hooks(&mut self, cx: &mut Context<Self>) {
        self.push_current(true, cx);
    }

    fn push_current(&mut self, without_hooks: bool, cx: &mut Context<Self>) {
        if let Some(state) = self.head_state() {
            let branch = state.tracking.branch.clone();
            self.push_by(&branch, without_hooks, cx);
        }
    }

    fn start_push(&mut self, push: GitAction, without_hooks: bool, cx: &mut Context<Self>) {
        match without_hooks {
            true => self.run_without_hooks(push, cx),
            false => self.run_action(push, cx),
        }
    }

    /// Sends a branch, checked out or not; asks first when it follows one of another name.
    pub fn push_branch(&mut self, branch: &str, cx: &mut Context<Self>) {
        self.push_by(branch, false, cx);
    }

    fn push_by(&mut self, branch: &str, without_hooks: bool, cx: &mut Context<Self>) {
        if self.waits_for_history(cx) {
            return;
        }
        let Some(state) = self.snapshot().and_then(|s| s.branch_state(branch)) else {
            return;
        };
        let Some(target) = self.push_target(state) else {
            return self.say_no_remote(cx);
        };
        let upstream = state.tracking.upstream.as_ref();
        let goes_back = upstream.is_some_and(|u| u.remote == target.remote) && !target.follow;
        if goes_back && state.on_remote && state.ahead == 0 {
            let text = match state.behind {
                0 => t!("push.up_to_date", name = branch),
                _ => t!("push.behind", name = branch),
            };
            let text = text.into_owned();
            self.announce(t!("push.nothing").into_owned(), text, cx);
            return;
        }
        // One that is gone cannot be meant any more.
        if let Some(upstream) = upstream.filter(|_| target.follow && state.on_remote) {
            self.prompt = Some(Prompt::Destination(DestinationPrompt {
                branch: branch.to_owned(),
                followed: PushTarget {
                    remote: upstream.remote.clone(),
                    branch: upstream.branch.clone(),
                    follow: false,
                },
                own: target,
                count: state.ahead,
                without_hooks,
            }));
            cx.notify();
            return;
        }
        let branch = branch.to_owned();
        self.start_push(GitAction::Push { branch, target }, without_hooks, cx);
    }

    fn say_no_remote(&mut self, cx: &mut Context<Self>) {
        let text = t!("push.no_remote").into_owned();
        self.show_failure(t!("push.failed").into_owned(), text, cx);
    }

    /// Where a branch goes: where git says, unless the user chose the one it follows.
    fn push_target(&self, state: &BranchState) -> Option<PushTarget> {
        let target = state.tracking.push.clone()?;
        let followed = state.tracking.upstream.as_ref();
        let Some(followed) = followed.filter(|_| target.follow && state.on_remote) else {
            return Some(target);
        };
        let settings = Settings::load(self.settings_dir());
        let chosen = settings.push_destination(self.path(), &state.tracking.branch);
        Some(match chosen == Some(followed.name.as_str()) {
            true => PushTarget {
                remote: followed.remote.clone(),
                branch: followed.branch.clone(),
                follow: false,
            },
            false => target,
        })
    }

    /// Pushes to one of the two branches the window shows, and keeps the answer.
    fn choose_destination(&mut self, own: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let Some(Prompt::Destination(prompt)) = self.prompt.take() else {
            return;
        };
        let target = match own {
            true => prompt.own,
            false => prompt.followed,
        };
        // Pushed to its own, a branch follows it: there is nothing more to ask.
        self.keep_destination(&prompt.branch, &target, cx);
        self.close_prompt(cx);
        self.focus_center(window, cx);
        let (branch, without_hooks) = (prompt.branch, prompt.without_hooks);
        self.start_push(GitAction::Push { branch, target }, without_hooks, cx);
    }

    pub(super) fn keep_destination(&self, branch: &str, target: &PushTarget, cx: &mut App) {
        let kept = (target.branch != branch).then(|| name_of(target));
        let keep = |settings: &mut Settings| {
            settings.set_push_destination(self.path(), branch, kept);
        };
        self.change_settings(keep, cx);
    }

    /// Asks for the remote and the name of the branch to send `branch` to.
    pub fn ask_push_to(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.snapshot().and_then(|s| s.branch_state(branch));
        let Some(target) = state.and_then(|state| self.push_target(state)) else {
            return self.say_no_remote(cx);
        };
        self.ask_push_there(
            branch,
            PushTarget {
                follow: true,
                ..target
            },
            window,
            cx,
        );
    }

    /// Asks before `branch` is sent to `target`, which can still be changed.
    pub(super) fn ask_push_there(
        &mut self,
        branch: &str,
        target: PushTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(target.branch));
        let events =
            cx.subscribe_in(
                &name,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
        let prompt = PushToPrompt {
            branch: branch.to_owned(),
            remote: target.remote,
            name,
            follow: target.follow,
            _events: events,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::PushTo(prompt));
        cx.notify();
    }

    fn change_push_to(&mut self, change: impl FnOnce(&mut PushToPrompt), cx: &mut Context<Self>) {
        if let Some(Prompt::PushTo(prompt)) = &mut self.prompt {
            change(prompt);
            cx.notify();
        }
    }

    fn outlook(&self, prompt: &PushToPrompt, cx: &App) -> Outlook {
        let target = prompt.target(cx);
        if target.branch.is_empty() {
            return Outlook::Invalid(t!("push.to.no_name").into_owned());
        }
        if !is_branch_name(&target.branch) {
            return Outlook::Invalid(t!("branch.invalid_name").into_owned());
        }
        let there = self.remote_tip(&target);
        let (Some(here), Some(there)) = (self.local_tip(&prompt.branch), there) else {
            return Outlook::Creates;
        };
        let count = |a, b| self.snapshot().map_or(0, |s| s.only_in(a, b).len());
        match (count(&there, &here), count(&here, &there)) {
            (0, 0) => Outlook::Same,
            (0, ahead) => Outlook::Sends(ahead),
            (behind, _) => Outlook::Refused(behind),
        }
    }

    /// The push the window would do; nothing while the answer is not usable.
    pub(super) fn prompted_push(&self, prompt: &PushToPrompt, cx: &App) -> Option<GitAction> {
        let target = prompt.target(cx);
        let is_useful = match self.outlook(prompt, cx) {
            Outlook::Creates | Outlook::Sends(_) => true,
            Outlook::Same => target.follow && !self.is_followed(&prompt.branch, &target),
            Outlook::Refused(_) | Outlook::Invalid(_) => false,
        };
        is_useful.then(|| GitAction::Push {
            branch: prompt.branch.clone(),
            target,
        })
    }

    fn is_followed(&self, branch: &str, target: &PushTarget) -> bool {
        let state = self.snapshot().and_then(|s| s.branch_state(branch));
        let upstream = state.and_then(|state| state.tracking.upstream.as_ref());
        upstream.is_some_and(|u| u.remote == target.remote && u.branch == target.branch)
    }

    fn local_tip(&self, branch: &str) -> Option<CommitId> {
        let mut refs = self.snapshot()?.refs.iter();
        let found = refs.find(|r| r.kind == RefKind::LocalBranch && r.name == branch)?;
        Some(found.target.clone())
    }

    /// The branch a push goes to, as last seen here.
    fn remote_tip(&self, target: &PushTarget) -> Option<CommitId> {
        let full_name = format!("refs/remotes/{}", name_of(target));
        let mut refs = self.snapshot()?.refs.iter();
        let found = refs.find(|r| r.full_name == full_name)?;
        Some(found.target.clone())
    }

    /// What to say once `action`, a push, is done.
    pub(super) fn push_message(&self, action: &GitAction) -> Option<(String, String)> {
        if let GitAction::ForcePush { branch, target, .. } = action {
            let text = t!("push.force.text", name = name_of(target), branch = branch);
            return Some((t!("push.force.done").into_owned(), text.into_owned()));
        }
        let GitAction::Push { branch, target } = action else {
            return None;
        };
        let (name, snapshot) = (name_of(target), self.snapshot()?);
        let there = self.remote_tip(target);
        let title = match there {
            Some(_) => t!("push.done"),
            None => t!("push.created", remote = target.remote),
        };
        let count = match (self.local_tip(branch), there) {
            (Some(here), Some(there)) => snapshot.only_in(&here, &there).len(),
            _ => snapshot.branch_state(branch).map_or(0, |state| state.ahead),
        };
        let text = match count {
            0 => name,
            1 => t!("push.sent.one", count = count, name = name).into_owned(),
            _ => t!("push.sent.other", count = count, name = name).into_owned(),
        };
        Some((title.into_owned(), text))
    }

    /// Whether a push that was refused is what the Pull button would bring back.
    pub(super) fn can_pull_for(&self, branch: &str, target: &PushTarget) -> bool {
        let is_current = |state: &BranchState| state.tracking.branch == branch;
        self.head_state().is_some_and(is_current) && self.is_followed(branch, target)
    }

    /// Asks before the current branch replaces the remote one.
    pub fn ask_force_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.head_state() else {
            return;
        };
        let branch = state.tracking.branch.clone();
        match self.push_target(state) {
            Some(target) => self.ask_force_push_to(branch, target, window, cx),
            None => self.say_no_remote(cx),
        }
    }

    /// Asks before replacing the remote branch, with the commits it would lose there.
    pub(super) fn ask_force_push_to(
        &mut self,
        branch: String,
        target: PushTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.waits_for_history(cx) {
            return;
        }
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let name = name_of(&target);
        let expected = self.remote_tip(&target);
        let removed = match (&expected, self.local_tip(&branch)) {
            (Some(theirs), Some(ours)) => snapshot.only_in(theirs, &ours),
            _ => Picked::new(snapshot.all_commits(), Vec::new()),
        };
        let text = match removed.len() {
            0 => t!("push.force.none", name = name),
            1 => t!("push.force.removed.one", count = 1, name = name),
            count => t!("push.force.removed.other", count = count, name = name),
        };
        let confirm = Confirm {
            warning: None,
            other: None,
            title: t!("push.force.title", branch = branch, name = name).into_owned(),
            text: text.into_owned(),
            button: t!("push.force.button").into_owned(),
            lines: listed(&removed),
            actions: vec![GitAction::ForcePush {
                branch,
                target,
                expected,
            }],
        };
        self.ask(confirm, window, cx);
    }
}

/// The two branches a push could go to.
pub(super) fn destination_card(
    view: &RepoView,
    prompt: &DestinationPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, border, hover) = (theme.muted_foreground, theme.border, theme.list_hover);
    let radius = skin(cx).row_radius;
    let choice = |id: &'static str, target: &PushTarget, text: String, own: bool| {
        let name = t!("push.where.to", name = name_of(target)).into_owned();
        div()
            .id(id)
            .test_support()
            .aria_label(format!("{name}\n{text}"))
            .px_3()
            .py_2()
            .rounded(zoomed(radius))
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |choice| choice.bg(hover))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.choose_destination(own, window, cx);
            }))
            .child(div().font_weight(FontWeight::MEDIUM).child(name))
            .child(div().text_xs().text_color(muted).child(text))
    };
    let own = match view.remote_tip(&prompt.own) {
        Some(_) => t!("push.where.own"),
        None => t!("push.where.own_new", remote = prompt.own.remote),
    };
    let there = prompt.followed.branch.as_str();
    let followed = match prompt.count {
        0 => t!("push.where.followed.none", name = there),
        1 => t!("push.where.followed.one", count = 1, name = there),
        count => t!("push.where.followed.other", count = count, name = there),
    };
    let text = t!(
        "push.where.text",
        name = prompt.branch,
        followed = name_of(&prompt.followed)
    )
    .into_owned();
    card.child(title(t!("push.where.title", name = prompt.branch)))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone())
                .text_color(muted)
                .child(text),
        )
        .child(choice("push-own", &prompt.own, own.into_owned(), true))
        .child(choice(
            "push-followed",
            &prompt.followed,
            followed.into_owned(),
            false,
        ))
        .child(buttons([button(
            "prompt-cancel",
            t!("branch.cancel"),
            Look::Plain,
            cx,
            |view, _, cx| view.close_prompt(cx),
        )]))
}

/// The window that sends a branch where the user says.
pub(super) fn push_to_card(
    view: &RepoView,
    prompt: &PushToPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (danger, muted, success) = (theme.danger, theme.muted_foreground, theme.success);
    let name = name_of(&prompt.target(cx));
    let branch = prompt.branch.as_str();
    let (text, color) = match view.outlook(prompt, cx) {
        Outlook::Creates => (t!("push.to.creates", name = name).into_owned(), success),
        Outlook::Sends(1) => (
            t!("push.to.sends.one", count = 1, name = name).into_owned(),
            success,
        ),
        Outlook::Sends(count) => (
            t!("push.to.sends.other", count = count, name = name).into_owned(),
            success,
        ),
        Outlook::Same => (t!("push.to.same", name = name).into_owned(), muted),
        Outlook::Refused(1) => (
            t!(
                "push.to.refused.one",
                count = 1,
                name = name,
                branch = branch
            )
            .into_owned(),
            danger,
        ),
        Outlook::Refused(count) => (
            t!(
                "push.to.refused.other",
                count = count,
                name = name,
                branch = branch
            )
            .into_owned(),
            danger,
        ),
        Outlook::Invalid(why) => (why, danger),
    };
    let look = match view.prompted_push(prompt, cx) {
        Some(_) => Look::Main,
        None => Look::Off,
    };
    let label = |text: std::borrow::Cow<'static, str>| {
        div().text_xs().text_color(muted).child(text.into_owned())
    };
    let remotes = view.remotes().into_iter().enumerate().map(|(i, remote)| {
        let is_chosen = remote == prompt.remote;
        let look = match is_chosen {
            true => Look::Main,
            false => Look::Plain,
        };
        let name = SharedString::from(remote.clone());
        button(("push-remote", i), name, look, cx, move |view, _, cx| {
            let remote = remote.clone();
            view.change_push_to(|prompt| prompt.remote = remote, cx)
        })
    });
    let follow = t!("push.to.follow").into_owned();
    let follow = div()
        .id("push-follow")
        .test_support()
        .aria_label(form::marked(&follow, prompt.follow))
        .child(
            Checkbox::new(("push-follow", 0usize))
                .label(follow)
                .checked(prompt.follow)
                .on_click(cx.listener(|view, follow: &bool, _, cx| {
                    view.change_push_to(|prompt| prompt.follow = *follow, cx)
                })),
        );
    card.child(title(t!("push.to.title", name = branch)))
        .child(label(t!("push.to.remote")))
        .child(div().flex().flex_wrap().gap_2().children(remotes))
        .child(label(t!("push.to.name")))
        .child(
            Input::new(&prompt.name)
                .id("push-name")
                .context_menu(edit_menu),
        )
        .child(
            div()
                .id("push-outlook")
                .test_support()
                .aria_label(text.clone())
                .text_xs()
                .text_color(color)
                .child(text),
        )
        .child(follow)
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
                t!("push.button"),
                look,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}
