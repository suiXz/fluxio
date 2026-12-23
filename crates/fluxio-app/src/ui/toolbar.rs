//! The current branch and the actions on the whole repository, above the graph.

use std::sync::atomic::Ordering;

use fluxio_core::{Head, RefKind};
use fluxio_git::actions::{GitAction, PullMode};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, FontWeight, SharedString, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::{icons, zoomed};
use crate::model::branch_state::BranchState;

const HEIGHT: f32 = 44.0;

impl RepoView {
    /// Fetches from every remote.
    pub fn fetch(&mut self, cx: &mut Context<Self>) {
        self.run_action(GitAction::Fetch { remote: None }, cx);
    }

    /// Whether git talks to a remote, which can be stopped.
    pub fn is_on_network(&self) -> bool {
        self.network.is_some()
    }

    pub fn stop_network(&mut self) {
        if let Some(cancelled) = &self.network {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn head_state(&self) -> Option<&BranchState> {
        self.snapshot()?.head_state()
    }

    /// Brings the new commits of the followed branch, as the Pull button does here.
    pub fn pull(&mut self, cx: &mut Context<Self>) {
        self.pull_by(self.pull_mode, cx);
    }

    /// Makes `mode` the choice of the Pull button, and pulls.
    pub fn choose_pull_mode(&mut self, mode: PullMode, cx: &mut Context<Self>) {
        self.keep_pull_mode(mode);
        self.pull(cx);
    }

    /// Pulls once with `mode`, whatever the button does.
    pub fn pull_by(&mut self, mode: PullMode, cx: &mut Context<Self>) {
        self.pull_with(mode, false, cx);
    }

    /// Rebases on the followed branch with the changed files put aside, then brought back.
    pub fn pull_stashed(&mut self, cx: &mut Context<Self>) {
        self.pull_with(PullMode::Rebase, true, cx);
    }

    fn pull_with(&mut self, mode: PullMode, stash: bool, cx: &mut Context<Self>) {
        let Some(state) = self.head_state() else {
            return;
        };
        let branch = state.tracking.branch.clone();
        let Some(upstream) = &state.tracking.upstream else {
            let text = t!("pull.no_upstream", name = branch).into_owned();
            self.announce(t!("pull.nothing").into_owned(), text, cx);
            return;
        };
        let action = GitAction::Pull {
            branch,
            remote: upstream.remote.clone(),
            upstream: upstream.full_name.clone(),
            mode,
            stash,
        };
        self.run_action(action, cx);
    }

    /// Sends the current branch; asks first when it would follow another branch than before.
    pub fn push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.head_state() else {
            return;
        };
        let tracking = &state.tracking;
        let branch = tracking.branch.clone();
        let Some(target) = tracking.push.clone() else {
            let text = t!("push.no_remote").into_owned();
            self.show_failure(t!("push.failed").into_owned(), text, cx);
            return;
        };
        let followed = tracking.upstream.as_ref();
        let goes_back = followed.is_some_and(|u| u.remote == target.remote) && !target.follow;
        if goes_back && state.on_remote && state.ahead == 0 {
            let text = match state.behind {
                0 => t!("push.up_to_date", name = branch),
                _ => t!("push.behind", name = branch),
            };
            let text = text.into_owned();
            self.announce(t!("push.nothing").into_owned(), text, cx);
            return;
        }
        let followed = followed.filter(|_| target.follow).map(|u| u.name.clone());
        let new = format!("{}/{}", target.remote, target.branch);
        let action = GitAction::Push {
            branch: branch.clone(),
            target,
        };
        match followed {
            Some(old) => self.ask_push(&branch, &old, &new, action, window, cx),
            None => self.run_action(action, cx),
        }
    }

    /// What to say once `action`, a push, is done.
    pub(super) fn push_message(&self, action: &GitAction) -> Option<(String, String)> {
        if let GitAction::ForcePush { branch, target, .. } = action {
            let name = format!("{}/{}", target.remote, target.branch);
            let text = t!("push.force.text", name = name, branch = branch).into_owned();
            return Some((t!("push.force.done").into_owned(), text));
        }
        let GitAction::Push { branch, target } = action else {
            return None;
        };
        let name = format!("{}/{}", target.remote, target.branch);
        let snapshot = self.snapshot()?;
        let is_there = |r: &fluxio_core::GitRef| {
            matches!(r.kind, RefKind::RemoteBranch { .. }) && r.name == name
        };
        let title = match snapshot.refs.iter().any(is_there) {
            true => t!("push.done"),
            false => t!("push.created", remote = target.remote),
        };
        let state = snapshot.branch_state(branch);
        let count = state.map_or(0, |state| state.ahead);
        let text = match count {
            0 => name,
            1 => t!("push.sent.one", count = count, name = name).into_owned(),
            _ => t!("push.sent.other", count = count, name = name).into_owned(),
        };
        Some((title.into_owned(), text))
    }

    /// Asks for the name of a branch on the current commit.
    pub fn ask_branch_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.snapshot().and_then(|s| s.head.target().cloned());
        if let Some(head) = head {
            self.ask_new_branch(head, window, cx);
        }
    }

    fn can_stash(&self) -> bool {
        let head = self.snapshot().map(|s| &s.head);
        !self.working.is_empty() && head.is_some_and(|head| head.target().is_some())
    }

    /// Brings the files of the newest stash back.
    pub fn pop_stash(&mut self, cx: &mut Context<Self>) {
        if let Some(stash) = self.newest_stash() {
            self.run_action(GitAction::StashPop { stash }, cx);
        }
    }

    fn newest_stash(&self) -> Option<fluxio_core::CommitId> {
        let refs = &self.snapshot()?.refs;
        let stash = refs.iter().find(|r| r.kind == RefKind::Stash)?;
        Some(stash.target.clone())
    }
}

/// How many commits are to pull and to push: "↓1 ↑2", or nothing.
pub(super) fn counts(state: &BranchState) -> String {
    let parts = [("↓", state.behind), ("↑", state.ahead)];
    let parts = parts.into_iter().filter(|(_, count)| *count > 0);
    let parts: Vec<_> = parts.map(|(sign, n)| format!("{sign}{n}")).collect();
    parts.join(" ")
}

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("toolbar")
        .test_support()
        .flex_none()
        .h(zoomed(HEIGHT))
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(theme.border)
        .child(place(view, cx))
        .children(running(view, cx))
        .child(buttons(view, cx))
        .into_any_element()
}

/// Where HEAD is, and the remote branch it follows.
fn place(view: &RepoView, cx: &Context<RepoView>) -> impl IntoElement {
    let name = view.snapshot().map(|s| match &s.head {
        Head::Branch { name, .. } | Head::Unborn { name } => name.clone(),
        Head::Detached { target } => target.short().to_owned(),
    });
    let follows = view
        .head_state()
        .map(|state| match &state.tracking.upstream {
            Some(upstream) if state.on_remote => t!("toolbar.follows", name = upstream.name),
            Some(upstream) => t!("toolbar.gone", name = upstream.name),
            None => t!("toolbar.no_upstream"),
        });
    let muted = cx.theme().muted_foreground;
    div()
        .flex_1()
        .min_w_0()
        .children(name.map(|name| {
            div()
                .id("toolbar-branch")
                .test_support()
                .aria_label(name.clone())
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(name)
        }))
        .children(follows.map(|text| {
            let text = SharedString::from(text.into_owned());
            div()
                .id("toolbar-upstream")
                .test_support()
                .aria_label(text.clone())
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(text)
        }))
}

/// Says that git is at work, once it takes time; what uses the network can be stopped.
fn running(view: &RepoView, cx: &Context<RepoView>) -> Option<impl IntoElement> {
    let theme = cx.theme();
    let hover = theme.list_hover;
    view.acting_slowly.then(|| {
        div()
            .id("git-running")
            .test_support()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(t!("branch.running"))
            .when(view.is_on_network(), |status| {
                status.child(
                    div()
                        .id("git-stop")
                        .test_support()
                        .px_2()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .cursor_pointer()
                        .hover(move |d| d.bg(hover))
                        .on_click(cx.listener(|view, _, _, _| view.stop_network()))
                        .child(t!("branch.cancel")),
                )
            })
    })
}

fn buttons(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement {
    let state = view.head_state();
    let with_count = |text: String, sign: &str, count: usize| match count {
        0 => text,
        _ => format!("{text} {sign}{count}"),
    };
    let (ahead, behind) = state.map_or((0, 0), |s| (s.ahead, s.behind));
    let has_branch = state.is_some();
    let has_head = view.snapshot().is_some_and(|s| s.head.target().is_some());
    let pull = with_count(t!("pull.button").into_owned(), "↓", behind);
    let push = with_count(t!("push.button").into_owned(), "↑", ahead);
    let entity = cx.entity().downgrade();
    let current = view.pull_mode;
    let menu = Button::new("pull-menu-button")
        .icon(icons::MORE)
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, _| {
            let fetch = entity.clone();
            let menu = menu
                .item(
                    PopupMenuItem::new(t!("fetch.menu")).on_click(move |_, _, cx| {
                        let _ = fetch.update(cx, |view, cx| view.fetch(cx));
                    }),
                )
                .separator();
            PullMode::ALL.into_iter().fold(menu, |menu, mode| {
                let entity = entity.clone();
                menu.item(
                    PopupMenuItem::new(mode_name(mode))
                        .checked(mode == current)
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |view, cx| view.choose_pull_mode(mode, cx));
                        }),
                )
            })
        });
    let entity = cx.entity().downgrade();
    let push_menu = Button::new("push-menu-button")
        .icon(icons::MORE)
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, _| {
            let entity = entity.clone();
            menu.item(
                PopupMenuItem::new(t!("push.force.menu")).on_click(move |_, window, cx| {
                    let _ = entity.update(cx, |view, cx| view.ask_force_push(window, cx));
                }),
            )
        });
    let item =
        |id, icon, text: String, usable, action| button(view, id, icon, text, usable, action, cx);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(item(
            "pull",
            icons::PULL,
            pull,
            has_branch,
            |view, _, cx| view.pull(cx),
        ))
        .children(mode_tag(current, cx))
        .child(div().id("pull-menu").test_support().child(menu))
        .child(item(
            "push",
            icons::PUSH,
            push,
            has_branch,
            |view, window, cx| view.push(window, cx),
        ))
        .child(div().id("push-menu").test_support().child(push_menu))
        .child(item(
            "new-branch",
            icons::BRANCH,
            t!("toolbar.branch").into_owned(),
            has_head,
            |view, window, cx| view.ask_branch_here(window, cx),
        ))
        .child(item(
            "stash-push",
            icons::STASH_PUSH,
            t!("stash.push.confirm").into_owned(),
            view.can_stash(),
            |view, window, cx| view.ask_stash(window, cx),
        ))
        .child(item(
            "stash-pop",
            icons::STASH_POP,
            t!("stash.pop.menu").into_owned(),
            view.newest_stash().is_some(),
            |view, _, cx| view.pop_stash(cx),
        ))
}

/// Entry of the Pull menu.
fn mode_name(mode: PullMode) -> String {
    match mode {
        PullMode::Merge => t!("pull.mode.merge"),
        PullMode::FastForward => t!("pull.mode.ff"),
        PullMode::Rebase => t!("pull.mode.rebase"),
    }
    .into_owned()
}

/// What the Pull button does, when it is not the default; git's own words in every language.
fn mode_tag(mode: PullMode, cx: &Context<RepoView>) -> Option<impl IntoElement> {
    (mode != PullMode::default()).then(|| {
        div()
            .id("pull-mode")
            .test_support()
            .aria_label(mode.code())
            .px_1()
            .rounded_sm()
            .bg(cx.theme().muted)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(mode.code())
    })
}

type Action = fn(&mut RepoView, &mut Window, &mut Context<RepoView>);

/// Dimmed when there is nothing to do, or while git takes its time.
fn button(
    view: &RepoView,
    id: &'static str,
    icon: IconName,
    text: String,
    usable: bool,
    action: Action,
    cx: &Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let hover = theme.list_hover;
    let usable = usable && !view.acting_slowly;
    let label = match id {
        "stash-pop" => t!("toolbar.pop").into_owned(),
        _ => text.clone(),
    };
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .text_sm()
        .map(|button| match usable {
            true => button
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .on_click(cx.listener(move |view, _, window, cx| action(view, window, cx))),
            false => button.text_color(theme.muted_foreground.opacity(0.6)),
        })
        .child(Icon::new(icon).small())
        .child(text)
        .into_any_element()
}
