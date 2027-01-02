//! The current branch and the actions on the whole repository, above the graph.

use std::sync::atomic::Ordering;

use fluxio_core::{Head, RefKind};
use fluxio_git::actions::{GitAction, PullMode};
use fluxio_git::local_merges::Accepted;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, SharedString, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::ask_card::large_file_text;
use super::commands::{RepoCommand, item_of, pull_mode_name};
use super::repo_view::RepoView;
use super::shell;
use super::shortcuts::written_for;
use super::theme::skin;
use super::{auto_fetch, folders_prompt, icons, open_commit, zoomed};
use crate::i18n::current_language;
use crate::model::branch_state::BranchState;
use crate::model::skin::ActionStyle;

const GROUP_HEIGHT: f32 = 34.0;
const BLOCK_HEIGHT: f32 = 40.0;
/// Space at the right of the actions, where the panels touch the edge of the window.
const MIN_MARGIN: f32 = 8.0;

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
        self.keep_pull_mode(mode, cx);
        self.keep_flat_pulls(false, cx);
        self.pull(cx);
    }

    /// Pulls once with `mode`, whatever the button does.
    pub fn pull_by(&mut self, mode: PullMode, cx: &mut Context<Self>) {
        let accepted = Accepted {
            flat: self.flat_pulls,
            edits: false,
        };
        self.pull_with(mode, accepted, false, cx);
    }

    /// Does the last pull again with the changed files put aside, then brought back.
    pub fn pull_stashed(&mut self, cx: &mut Context<Self>) {
        let (mode, accepted) = self.last_pull;
        self.pull_with(mode, accepted, true, cx);
    }

    fn pull_with(
        &mut self,
        mode: PullMode,
        accepted: Accepted,
        stash: bool,
        cx: &mut Context<Self>,
    ) {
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
            accepted,
        };
        self.run_action(action, cx);
    }

    /// Asks for the name of a branch on the current commit.
    pub fn ask_branch_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.snapshot().and_then(|s| s.head.target().cloned());
        if let Some(head) = head {
            self.ask_new_branch(head, window, cx);
        }
    }

    /// Brings the files of the newest stash back.
    pub fn pop_stash(&mut self, cx: &mut Context<Self>) {
        if let Some(stash) = self.newest_stash() {
            self.run_action(GitAction::StashPop { stash }, cx);
        }
    }

    pub(super) fn newest_stash(&self) -> Option<fluxio_core::CommitId> {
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

/// The name of a button, with how many commits it is about: "Pull ↓1".
pub(super) fn counts_of(text: impl std::fmt::Display, sign: &str, count: usize) -> String {
    match count {
        0 => text.to_string(),
        _ => format!("{text} {sign}{count}"),
    }
}

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let header = shell::header(cx);
    div()
        .id("toolbar")
        .test_support()
        .flex_none()
        .h(zoomed(skin(cx).toolbar_height))
        .pl(zoomed(18.))
        .pr(zoomed(skin(cx).gutter.max(MIN_MARGIN)))
        .when_some(header.fill, |bar, fill| bar.bg(fill))
        .text_color(header.ink)
        .flex()
        .items_center()
        .gap_3()
        .text_size(zoomed(skin(cx).text))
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
    let muted = shell::header(cx).quiet;
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap_2()
        .children(name.map(|name| {
            div()
                .id("toolbar-branch")
                .test_support()
                .aria_label(name.clone())
                .min_w_0()
                .truncate()
                .text_size(zoomed(skin(cx).place_text))
                .font_weight(FontWeight::BOLD)
                .child(name)
        }))
        .children(follows.map(|text| {
            let text = SharedString::from(text.into_owned());
            div()
                .id("toolbar-upstream")
                .test_support()
                .aria_label(text.clone())
                .min_w_0()
                // Cut long before the name of the branch.
                .flex_shrink(1000.)
                .truncate()
                .text_color(muted)
                .child(text)
        }))
        .children(open_commit::no_branch(view, cx))
        .children(auto_fetch::status(view, cx))
        .children(folders_prompt::pill(view, cx))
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
            .text_color(shell::header(cx).quiet)
            .child(match &view.large_file {
                Some(file) => large_file_text(file),
                None => t!("branch.running").into_owned(),
            })
            .when(view.is_on_network(), |status| {
                status.child(
                    div()
                        .id("git-stop")
                        .test_support()
                        .px_2()
                        .rounded(zoomed(skin(cx).button_radius))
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
    let entity = cx.entity().downgrade();
    let current = view.pull_mode;
    let ink = shell::header(cx).ink;
    let menu = Button::new("pull-menu-button")
        .icon(Icon::new(icons::MORE).text_color(ink))
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, cx| {
            let fetch = item_of(&entity, RepoCommand::Fetch, cx);
            let menu = menu.when_some(fetch, |menu, item| menu.item(item));
            let by_itself = entity
                .upgrade()
                .and_then(|view| auto_fetch::menu_item(&view, cx));
            let menu = menu.when_some(by_itself, |menu, item| menu.item(item));
            let menu = menu.separator();
            let language = current_language().code();
            PullMode::ALL.into_iter().fold(menu, |menu, mode| {
                let entity = entity.clone();
                menu.item(
                    PopupMenuItem::new(pull_mode_name(mode, language))
                        .checked(mode == current)
                        .on_click(move |_, _, cx| {
                            let _ = entity.update(cx, |view, cx| view.choose_pull_mode(mode, cx));
                        }),
                )
            })
        });
    let entity = cx.entity().downgrade();
    let push_menu = Button::new("push-menu-button")
        .icon(Icon::new(icons::MORE).text_color(ink))
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, cx| {
            let force = item_of(&entity, RepoCommand::ForcePush, cx);
            let menu = menu.when_some(force, |menu, item| menu.item(item));
            let command = entity.upgrade().map(|view| {
                let view = view.read(cx);
                let is_free = view.command(RepoCommand::Push).reason.is_none();
                (view.has_hook(&["pre-push"]), is_free)
            });
            let entity = entity.clone();
            menu.when_some(
                command.filter(|(has_hook, _)| *has_hook),
                |menu, (_, is_free)| {
                    let item = PopupMenuItem::new(t!("hook.without.push")).disabled(!is_free);
                    menu.item(item.on_click(move |_, _, cx| {
                        let _ = entity.update(cx, |view, cx| view.push_without_hooks(cx));
                    }))
                },
            )
        });
    let item = |id, icon, command| button(view, id, icon, command, cx);
    let sync = group(cx)
        .child(item("pull", icons::PULL, RepoCommand::Pull))
        .children(mode_tag(current, cx))
        .child(div().id("pull-menu").test_support().child(menu))
        .child(item("push", icons::PUSH, RepoCommand::Push))
        .child(div().id("push-menu").test_support().child(push_menu));
    let terminal = group(cx).child(item(
        "terminal-toggle",
        icons::TERMINAL,
        RepoCommand::Terminal,
    ));
    let local = group(cx)
        .child(item("new-branch", icons::BRANCH, RepoCommand::NewBranch))
        .child(item("stash-push", icons::STASH_PUSH, RepoCommand::Stash))
        .child(item("stash-pop", icons::STASH_POP, RepoCommand::Pop));
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .child(sync)
        .child(terminal)
        .child(local)
}

/// Buttons that go together, in one capsule where the theme has some.
fn group(cx: &Context<RepoView>) -> Div {
    let theme = cx.theme();
    let group = div().flex().items_center();
    if skin(cx).actions != ActionStyle::Capsules {
        return group.gap_1();
    }
    group
        .h(zoomed(GROUP_HEIGHT))
        .px_1()
        .rounded(zoomed(skin(cx).button_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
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
            .bg(shell::header(cx).active)
            .text_xs()
            .text_color(shell::header(cx).quiet)
            .child(mode.code())
    })
}

/// Dimmed when there is nothing to do, or while git takes its time.
fn button(
    view: &RepoView,
    id: &'static str,
    icon: IconName,
    command: RepoCommand,
    cx: &Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let header = shell::header(cx);
    let actions = skin(cx).actions;
    let blocks = actions == ActionStyle::Blocks;
    let (primary, on_primary) = match blocks {
        true => (header.ink, gpui_kit::white()),
        false => (theme.primary, theme.primary_foreground),
    };
    let (hover, pressed) = (header.hover, header.active);
    let is_terminal = matches!(command, RepoCommand::Terminal);
    let is_open = is_terminal && view.shown_terminal().is_some();
    let is_main = actions != ActionStyle::Capsules && matches!(command, RepoCommand::Push);
    let stands_out = is_main || is_open;
    // Not `Command::reason`: a short action must not make the toolbar blink.
    let ready = view.snapshot().is_some() && view.command_reason(&command).is_none();
    // It does not wait for git.
    let usable = ready && (is_terminal || !view.acting_slowly);
    let name = view.command(command.clone()).label;
    let keys = command.action().and_then(|does| written_for(&*does, cx));
    let tip = keys.map(|keys| format!("{name}  {keys}"));
    // Two buttons are too narrow for the whole name.
    let (text, label) = match command {
        RepoCommand::NewBranch => {
            let text = t!("toolbar.branch").into_owned();
            (text.clone(), text)
        }
        RepoCommand::Pop => (t!("stash.pop.menu").into_owned(), name),
        _ => (name.clone(), name),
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
        .rounded(zoomed(skin(cx).button_radius))
        .when(blocks, |button| {
            button
                .h(zoomed(BLOCK_HEIGHT))
                .px_4()
                .bg(hover)
                .font_weight(FontWeight::MEDIUM)
        })
        .map(|button| match usable {
            true => button
                .cursor_pointer()
                .map(|button| match stands_out {
                    true => button
                        .bg(primary)
                        .text_color(on_primary)
                        .font_weight(FontWeight::MEDIUM),
                    false => button.hover(move |d| d.bg(if blocks { pressed } else { hover })),
                })
                .on_click(
                    cx.listener(move |view, _, window, cx| view.run_command(&command, window, cx)),
                ),
            false => button.text_color(header.quiet.opacity(0.6)),
        })
        .when_some(tip, |button, tip| {
            button.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .child(Icon::new(icon).small())
        .child(text)
        .into_any_element()
}
