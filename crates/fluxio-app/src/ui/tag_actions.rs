//! Tags: the window that creates one, and the remotes they are sent to.

use fluxio_core::{CommitId, RefKind};
use fluxio_git::actions::{GitAction, PushReport, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, ClipboardItem, Context, Entity, SharedString, Subscription, TestSupportExt, WeakEntity,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, title};
use super::repo_view::RepoView;
use crate::i18n::edit_menu;
use crate::model::version_order::{next_minor, parse};
use crate::settings::Settings;

/// Commits looked at, from the new tag down, for a version to follow.
const VERSION_SEARCH: usize = 1000;

/// Asks for the name of a new tag, its kind and its message.
pub struct TagPrompt {
    at: CommitId,
    name: Entity<InputState>,
    message: Entity<TextareaState>,
    annotated: bool,
    /// Remote the tag is sent to at once, when the box is ticked; `None` without any remote.
    remote: Option<String>,
    push: bool,
    /// The name the message last followed; once they differ, the message is the user's.
    last: String,
    _events: [Subscription; 2],
}

impl TagPrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
    }
}

impl RepoView {
    /// Remotes known here, the one the current branch is pushed to first, then origin.
    pub fn remotes(&self) -> Vec<String> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let mut names: Vec<String> = snapshot
            .refs
            .iter()
            .filter_map(|r| match &r.kind {
                RefKind::RemoteBranch { remote } => Some(remote.clone()),
                _ => None,
            })
            .chain(
                snapshot
                    .head_state()
                    .and_then(|s| s.tracking.push.clone())
                    .map(|p| p.remote),
            )
            .collect();
        names.sort();
        names.dedup();
        let first = snapshot
            .head_state()
            .and_then(|state| state.tracking.push.as_ref())
            .map(|push| push.remote.clone())
            .unwrap_or_else(|| "origin".to_owned());
        names.sort_by_key(|name| *name != first);
        names
    }

    /// Name proposed for a new tag on `at`: the version after the nearest one below it.
    pub fn proposed_tag_name(&self, at: &CommitId) -> Option<String> {
        let snapshot = self.snapshot()?;
        let mut row = snapshot.row_of(at)?;
        for _ in 0..VERSION_SEARCH {
            let tags = snapshot.tags_on(&snapshot.commits[row].id);
            if let Some(version) = tags.iter().find(|tag| parse(&tag.name).is_some()) {
                return next_minor(&version.name);
            }
            let parent = snapshot.commits[row].parents.first()?;
            row = snapshot.row_of(parent)?;
        }
        None
    }

    pub fn ask_new_tag(&mut self, at: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        let proposed = self.proposed_tag_name(&at).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(proposed.clone()));
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .default_value(proposed.clone())
        });
        name.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let named =
            cx.subscribe_in(
                &name,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                    InputEvent::Change => view.follow_tag_name(window, cx),
                    _ => {}
                },
            );
        let typed = cx.subscribe(&message, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let remote = self.remotes().into_iter().next();
        let push =
            remote.is_some() && Settings::load(self.settings_dir()).pushes_new_tags(self.path());
        self.prompt = Some(Prompt::Tag(TagPrompt {
            at,
            name,
            message,
            annotated: true,
            remote,
            push,
            last: proposed,
            _events: [named, typed],
        }));
        cx.notify();
    }

    /// Keeps the message equal to the name until the user writes one of their own.
    fn follow_tag_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Prompt::Tag(prompt)) = &mut self.prompt {
            let name = prompt.name.read(cx).value().to_string();
            if prompt.message.read(cx).value().as_ref() == prompt.last {
                let value = name.clone();
                prompt
                    .message
                    .update(cx, |message, cx| message.set_value(value, window, cx));
            }
            prompt.last = name;
        }
        cx.notify();
    }

    /// Why the tag name typed cannot be used; nothing while there is none.
    pub(super) fn tag_name_error(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        if !is_branch_name(name) {
            return Some(t!("branch.invalid_name").into_owned());
        }
        let taken = self.snapshot().is_some_and(|s| s.tag(name).is_some());
        taken.then(|| t!("tag.name_taken", name = name).into_owned())
    }

    /// The tag the window would create, then its push; nothing while the answer is not usable.
    pub(super) fn prompted_tag(&self, prompt: &TagPrompt, cx: &App) -> Option<Vec<GitAction>> {
        let name = prompt.name.read(cx).value().trim().to_owned();
        if name.is_empty() || self.tag_name_error(&name).is_some() {
            return None;
        }
        let message = prompt.message.read(cx).value().trim().to_owned();
        if prompt.annotated && message.is_empty() {
            return None;
        }
        let create = GitAction::CreateTag {
            name: name.clone(),
            at: prompt.at.clone(),
            message: prompt.annotated.then_some(message),
        };
        let push = prompt
            .remote
            .clone()
            .filter(|_| prompt.push)
            .map(|remote| GitAction::PushTag { name, remote });
        Some([create].into_iter().chain(push).collect())
    }

    /// Annotated or lightweight; the name keeps the keyboard.
    fn set_tag_kind(&mut self, annotated: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Prompt::Tag(prompt)) = &mut self.prompt {
            prompt.annotated = annotated;
            prompt.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_tag_push(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Tag(prompt)) = &mut self.prompt else {
            return;
        };
        prompt.push = !prompt.push;
        let push = prompt.push;
        let mut settings = Settings::load(self.settings_dir());
        settings.set_pushes_new_tags(self.path(), push);
        let _ = settings.save(self.settings_dir());
        cx.notify();
    }
}

/// The window that creates a tag.
pub(super) fn tag_card(
    view: &RepoView,
    prompt: &TagPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let name = prompt.name.read(cx).value().trim().to_owned();
    let error = view.tag_name_error(&name);
    let ready = view.prompted_tag(prompt, cx).is_some();
    let theme = cx.theme();
    let (danger, muted, hover) = (theme.danger, theme.muted_foreground, theme.list_hover);
    let kind = |id: &'static str, annotated: bool, label: String, cx: &mut Context<RepoView>| {
        let mark = if prompt.annotated == annotated {
            "◉"
        } else {
            "○"
        };
        div()
            .id(id)
            .test_support()
            .aria_label(format!("{mark} {label}"))
            .flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .on_click(
                cx.listener(move |view, _, window, cx| view.set_tag_kind(annotated, window, cx)),
            )
            .child(mark)
            .child(label)
    };
    let annotated = kind(
        "tag-annotated",
        true,
        t!("tag.create.annotated").into_owned(),
        cx,
    );
    let light = kind(
        "tag-lightweight",
        false,
        t!("tag.create.lightweight").into_owned(),
        cx,
    );
    card.child(title(t!("tag.create.title", sha = prompt.at.short())))
        .child(
            Input::new(&prompt.name)
                .id("tag-name")
                .context_menu(edit_menu),
        )
        .children(error.map(|error| {
            div()
                .id("tag-name-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .child(div().flex().gap_2().child(annotated).child(light))
        .map(|card| match prompt.annotated {
            true => card.child(
                Textarea::new(&prompt.message)
                    .aria_label(t!("tag.create.message"))
                    .context_menu(edit_menu),
            ),
            false => card.child(
                div()
                    .id("tag-lightweight-hint")
                    .test_support()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("tag.create.lightweight_hint")),
            ),
        })
        .when_some(prompt.remote.clone(), |card, remote| {
            let mark = if prompt.push { "☑" } else { "☐" };
            let text = t!("tag.create.push", remote = remote);
            card.child(
                div()
                    .id("tag-push")
                    .test_support()
                    .aria_label(format!("{mark} {text}"))
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_tag_push(cx)))
                    .child(mark)
                    .child(text),
            )
        })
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
                t!("tag.create.confirm"),
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// Whether git says, for this action, what it did to each tag.
pub(super) fn is_tag_push(action: &GitAction) -> bool {
    matches!(
        action,
        GitAction::PushTag { .. } | GitAction::PushTags { .. } | GitAction::DeleteRemoteTag { .. }
    )
}

/// Title and text once tags are sent to a remote, or deleted there.
pub(super) fn tag_push_message(
    action: &GitAction,
    report: &PushReport,
) -> Option<(String, String)> {
    let (title, text) = match action {
        GitAction::PushTag { name, remote } if report.sent.is_empty() => (
            t!("push.nothing"),
            t!("tag.push.already", name = name, remote = remote),
        ),
        GitAction::PushTag { name, remote } => (
            t!("push.done"),
            t!("tag.push.sent", name = name, remote = remote),
        ),
        GitAction::PushTags { remote } => match report.sent.len() {
            0 => (
                t!("push.nothing"),
                t!("tag.push.all_there", remote = remote),
            ),
            1 => (
                t!("push.done"),
                t!("tag.push.count.one", count = 1, remote = remote),
            ),
            count => (
                t!("push.done"),
                t!("tag.push.count.other", count = count, remote = remote),
            ),
        },
        GitAction::DeleteRemoteTag { name, remote } if !report.absent.is_empty() => (
            t!("tag.done.delete_remote", remote = remote),
            t!("tag.remote_absent", name = name, remote = remote),
        ),
        GitAction::DeleteRemoteTag { name, remote } => (
            t!("tag.done.delete_remote", remote = remote),
            name.clone().into(),
        ),
        _ => return None,
    };
    Some((title.into_owned(), text.into_owned()))
}

impl RepoView {
    /// Asks before a checkout that leaves every branch.
    pub fn ask_checkout_tag(
        &mut self,
        tag: &str,
        at: CommitId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let confirm = Confirm {
            warning: None,
            other: None,
            lines: Vec::new(),
            title: t!("tag.checkout.title", name = tag).into_owned(),
            text: t!("tag.checkout.text").into_owned(),
            button: t!("tag.checkout.confirm").into_owned(),
            actions: vec![GitAction::Detach {
                tag: tag.to_owned(),
                at,
            }],
        };
        self.ask(confirm, window, cx);
    }
}

/// What a menu entry does to the view.
type MenuAction = Box<dyn Fn(&mut RepoView, &mut Window, &mut Context<RepoView>)>;

/// Entries that act on a tag: checkout, a branch on it, push and copy its name.
pub(super) fn tag_entries(
    menu: PopupMenu,
    name: &str,
    at: &CommitId,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let remotes = view
        .upgrade()
        .map(|view| view.read(cx).remotes())
        .unwrap_or_default();
    let acting = view.upgrade().is_some_and(|view| view.read(cx).is_acting());
    let item = |label: SharedString, action: MenuAction| {
        let view = view.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| action(view, window, cx));
        })
    };
    let (tag, commit) = (name.to_owned(), at.clone());
    let checkout = item(
        t!("tag.checkout.menu", name = name).into(),
        Box::new(move |view, window, cx| view.ask_checkout_tag(&tag, commit.clone(), window, cx)),
    );
    let commit = at.clone();
    let branch = item(
        t!("branch.create.menu").into(),
        Box::new(move |view, window, cx| view.ask_new_branch(commit.clone(), window, cx)),
    );
    let mut menu = menu
        .item(checkout.disabled(acting))
        .item(branch)
        .separator();
    for remote in &remotes {
        let push = GitAction::PushTag {
            name: name.to_owned(),
            remote: remote.clone(),
        };
        let entry = item(
            t!("tag.push.menu", name = name, remote = remote).into(),
            Box::new(move |view, _, cx| view.run_action(push.clone(), cx)),
        );
        menu = menu.item(entry.disabled(acting));
    }
    let tag = name.to_owned();
    let delete = item(
        t!("tag.delete.menu", name = name).into(),
        Box::new(move |view, window, cx| view.ask_delete_tag(&tag, window, cx)),
    );
    let copied = name.to_owned();
    menu.when(!remotes.is_empty(), |menu| menu.separator())
        .item(delete.disabled(acting))
        .separator()
        .item(
            PopupMenuItem::new(t!("tag.copy_name")).on_click(move |_, _, cx: &mut App| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            }),
        )
}

/// Entries that send every tag, one per remote.
pub(super) fn push_tags_entries(
    menu: PopupMenu,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let (remotes, acting) = {
        let view = entity.read(cx);
        (view.remotes(), view.is_acting())
    };
    remotes.into_iter().fold(menu, |menu, remote| {
        let view = view.clone();
        let label = t!("tag.push.all_menu", remote = remote);
        let push = GitAction::PushTags { remote };
        menu.item(
            PopupMenuItem::new(label)
                .disabled(acting)
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.run_action(push.clone(), cx));
                }),
        )
    })
}

impl RepoView {
    /// Asks before deleting a tag: here only, or on a remote too.
    pub fn ask_delete_tag(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(object) = self
            .snapshot()
            .and_then(|s| s.tag(name))
            .map(|t| t.object.clone())
        else {
            return;
        };
        let delete = GitAction::DeleteTag {
            name: name.to_owned(),
            object,
        };
        let remote = self.remotes().into_iter().next();
        let other = remote.map(|remote| {
            let text = t!("tag.delete.with_remote", remote = remote).into_owned();
            let remote = GitAction::DeleteRemoteTag {
                name: name.to_owned(),
                remote,
            };
            (text, vec![delete.clone(), remote])
        });
        let confirm = Confirm {
            warning: None,
            other,
            lines: Vec::new(),
            title: t!("tag.delete.title", name = name).into_owned(),
            text: t!("tag.delete.text").into_owned(),
            button: t!("tag.delete.confirm").into_owned(),
            actions: vec![delete],
        };
        self.ask(confirm, window, cx);
    }
}
