//! Adding a remote, changing its name or its addresses, and removing it.

use fluxio_core::{HIDDEN_SECRET, RefKind, Remote, without_secrets};
use fluxio_git::actions::{GitAction, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, Context, Entity, Subscription, TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, title};
use super::repo_view::RepoView;
use crate::i18n::edit_menu;

/// More branches than this are counted, not named.
const MAX_NAMED: usize = 5;

/// Asks for the name of a remote and its addresses.
pub struct RemotePrompt {
    name: Entity<InputState>,
    address: Entity<InputState>,
    /// Only for a remote whose pushes go somewhere else.
    push: Option<Entity<InputState>>,
    /// The remote to change; none to add one.
    changed: Option<Remote>,
    /// Whether a new remote is fetched at once.
    fetch: bool,
    _events: Vec<Subscription>,
}

impl RemotePrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        let field = match self.name.read(cx).value().is_empty() {
            true => &self.name,
            false => &self.address,
        };
        field.update(cx, |input, cx| input.focus(window, cx));
    }
}

fn typed(field: &Entity<InputState>, cx: &App) -> String {
    field.read(cx).value().trim().to_owned()
}

/// The new address typed over `old`, which was shown without its password.
fn new_address(typed: String, old: Option<&str>) -> Option<String> {
    let shown = old.map(without_secrets);
    (shown.as_deref() != Some(typed.as_str())).then_some(typed)
}

/// Whether a remote can be changed here: one with several addresses is left to git.
fn is_simple(remote: &Remote) -> bool {
    remote.addresses.len() == 1 && remote.push_addresses.len() <= 1
}

impl RepoView {
    pub fn ask_new_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_remote(None, window, cx);
    }

    pub fn ask_edit_remote(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let remote = self.remote(name).filter(is_simple);
        if remote.is_some() {
            self.ask_remote(remote, window, cx);
        }
    }

    fn remote(&self, name: &str) -> Option<Remote> {
        let mut remotes = self.snapshot()?.remotes.iter();
        remotes.find(|remote| remote.name == name).cloned()
    }

    fn ask_remote(&mut self, changed: Option<Remote>, window: &mut Window, cx: &mut Context<Self>) {
        let name = match &changed {
            Some(remote) => remote.name.clone(),
            None if self.remotes().is_empty() => "origin".to_owned(),
            None => String::new(),
        };
        let shown = |address: Option<&str>| {
            let address = address.map(|address| without_secrets(address).into_owned());
            address.unwrap_or_default()
        };
        let address = shown(changed.as_ref().and_then(Remote::address));
        let push = changed.as_ref().and_then(Remote::push_address);
        let push = push.map(|push| shown(Some(push)));
        let mut field =
            |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
        let (name, address, push) = (field(name), field(address), push.map(&mut field));
        let events = [Some(&name), Some(&address), push.as_ref()];
        let events = events.into_iter().flatten().map(|input| {
            cx.subscribe_in(
                input,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
        });
        let prompt = RemotePrompt {
            _events: events.collect(),
            name,
            address,
            push,
            changed,
            fetch: true,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::Remote(prompt));
        cx.notify();
    }

    /// Why the answer cannot be used; nothing while a part of it is missing.
    fn remote_error(&self, prompt: &RemotePrompt, cx: &App) -> Option<String> {
        let name = typed(&prompt.name, cx);
        let old = prompt.changed.as_ref();
        if !name.is_empty() && old.is_none_or(|old| old.name != name) {
            if !is_branch_name(&name) {
                return Some(t!("branch.invalid_name").into_owned());
            }
            if self.remote(&name).is_some() {
                return Some(t!("remote.name_taken", name = name).into_owned());
            }
        }
        // The dots stand for a password that is not typed: git would take them as they are.
        let masked = |field: &Entity<InputState>, old: Option<&str>| {
            new_address(typed(field, cx), old).is_some_and(|new| new.contains(HIDDEN_SECRET))
        };
        let address = masked(&prompt.address, old.and_then(Remote::address));
        let push = prompt.push.as_ref();
        let push = push.is_some_and(|push| masked(push, old.and_then(Remote::push_address)));
        (address || push).then(|| t!("remote.password_hidden").into_owned())
    }

    /// What the window would do, in order; nothing while the answer is not usable.
    pub(super) fn prompted_remote(
        &self,
        prompt: &RemotePrompt,
        cx: &App,
    ) -> Option<Vec<GitAction>> {
        let (name, address) = (typed(&prompt.name, cx), typed(&prompt.address, cx));
        let push = prompt.push.as_ref().map(|push| typed(push, cx));
        let missing = name.is_empty() || address.is_empty() || push.as_deref() == Some("");
        if missing || self.remote_error(prompt, cx).is_some() {
            return None;
        }
        let Some(old) = &prompt.changed else {
            let fetch = prompt.fetch.then(|| GitAction::Fetch {
                remote: Some(name.clone()),
            });
            let add = GitAction::AddRemote { name, address };
            return Some([add].into_iter().chain(fetch).collect());
        };
        let rename = (old.name != name).then(|| GitAction::RenameRemote {
            from: old.name.clone(),
            to: name.clone(),
        });
        let set = |address: Option<String>, push: bool| {
            address.map(|address| GitAction::SetRemoteAddress {
                name: name.clone(),
                address,
                push,
            })
        };
        let address = new_address(address, old.address());
        // A push address equal to the other one is not shown: it goes with it.
        let push = match push {
            Some(push) => new_address(push, old.push_address()),
            None => address.clone().filter(|_| !old.push_addresses.is_empty()),
        };
        let actions = [rename, set(address, false), set(push, true)];
        let actions: Vec<_> = actions.into_iter().flatten().collect();
        (!actions.is_empty()).then_some(actions)
    }

    fn toggle_remote_fetch(&mut self, cx: &mut Context<Self>) {
        if let Some(Prompt::Remote(prompt)) = &mut self.prompt {
            prompt.fetch = !prompt.fetch;
            cx.notify();
        }
    }

    /// Says what goes away with a remote, then asks before removing it.
    pub fn ask_remove_remote(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(snapshot), Some(remote)) = (self.snapshot(), self.remote(name)) else {
            return;
        };
        let branches = snapshot
            .refs
            .iter()
            .filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }) && remote.holds(&r.name))
            .count();
        let locals = snapshot.refs.iter();
        let locals = locals.filter(|r| r.kind == RefKind::LocalBranch);
        let followers: Vec<String> = locals
            .filter(|r| {
                let state = snapshot.branch_state(&r.name);
                let upstream = state.and_then(|state| state.tracking.upstream.as_ref());
                upstream.is_some_and(|upstream| upstream.remote == name)
            })
            .map(|r| r.name.clone())
            .collect();
        let gone = match branches {
            0 => t!("remote.remove.none"),
            1 => t!("remote.remove.one"),
            count => t!("remote.remove.other", count = count),
        };
        let warning = (!followers.is_empty()).then(|| {
            let mut names = followers
                .iter()
                .take(MAX_NAMED)
                .cloned()
                .collect::<Vec<_>>();
            if followers.len() > MAX_NAMED {
                names.push(format!("+{}", followers.len() - MAX_NAMED));
            }
            t!("remote.remove.followers", names = names.join(", ")).into_owned()
        });
        let confirm = Confirm {
            title: t!("remote.remove.title", name = name).into_owned(),
            text: format!("{gone} {}", t!("remote.remove.server")),
            warning,
            button: t!("remote.remove.confirm").into_owned(),
            lines: Vec::new(),
            actions: vec![GitAction::RemoveRemote {
                name: name.to_owned(),
            }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }
}

/// Entry that adds a remote.
pub(super) fn add_entry(view: &WeakEntity<RepoView>) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(t!("remote.add.menu")).on_click(move |_, window, cx| {
        let _ = view.update(cx, |view, cx| view.ask_new_remote(window, cx));
    })
}

/// Entries that change a remote, or remove it.
pub(super) fn change_entries(
    menu: PopupMenu,
    remote: &Remote,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    type Ask = fn(&mut RepoView, &str, &mut Window, &mut Context<RepoView>);
    let item = |label: String, ask: Ask| {
        let (view, name) = (view.clone(), remote.name.clone());
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| ask(view, &name, window, cx));
        })
    };
    let simple = is_simple(remote);
    let edit = match simple {
        true => t!("remote.edit.menu", name = remote.name),
        false => t!("remote.edit.several", name = remote.name),
    };
    let remove = t!("remote.remove.menu", name = remote.name);
    menu.item(item(edit.into_owned(), RepoView::ask_edit_remote).disabled(!simple))
        .item(item(remove.into_owned(), RepoView::ask_remove_remote))
}

/// The window that adds or changes a remote.
pub(super) fn remote_card(
    view: &RepoView,
    prompt: &RemotePrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let error = view.remote_error(prompt, cx);
    let ready = view.prompted_remote(prompt, cx).is_some();
    let theme = cx.theme();
    let (danger, muted) = (theme.danger, theme.muted_foreground);
    let label = |text: std::borrow::Cow<'static, str>| {
        div().text_xs().text_color(muted).child(text.into_owned())
    };
    let field = |id: &'static str, input: &Entity<InputState>| {
        Input::new(input).id(id).context_menu(edit_menu)
    };
    let (heading, confirm) = match &prompt.changed {
        Some(remote) => (
            t!("remote.edit.title", name = remote.name),
            t!("remote.edit.confirm"),
        ),
        None => (t!("remote.add.title"), t!("remote.add.confirm")),
    };
    card.child(title(heading))
        .child(label(t!("remote.name")))
        .child(field("remote-name", &prompt.name))
        .child(label(t!("remote.address")))
        .child(field("remote-address", &prompt.address))
        .when_some(prompt.push.as_ref(), |card, push| {
            card.child(label(t!("remote.push_address")))
                .child(field("remote-push-address", push))
        })
        .children(error.map(|error| {
            div()
                .id("remote-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .when(prompt.changed.is_none(), |card| {
            let mark = if prompt.fetch { "☑" } else { "☐" };
            let text = t!("remote.add.fetch");
            card.child(
                div()
                    .id("remote-fetch")
                    .test_support()
                    .aria_label(format!("{mark} {text}"))
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_remote_fetch(cx)))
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
                confirm,
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}
