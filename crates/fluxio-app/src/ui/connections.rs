//! The page of the settings about servers: the accounts, the SSH keys, and what is kept in the vault.

use std::path::{Path, PathBuf};

use fluxio_core::Service;
use fluxio_git::ssh_keys::{NEW_KEY, SshKey, SshKeys};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, FontWeight, Global, KeyDownEvent,
    SharedString, Subscription, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG};
use super::ask_card::{asker, copyable};
use super::branch_actions::{Look, button, buttons, dialog, title};
use super::forge::sign_in::{Closed, SignIn, place};
use super::identity_form::IdentityForm;
use super::{form, icons};
use crate::accounts::{Account, accounts, remove};
use crate::git_choice::ready_git;
use crate::host::{self, System};
use crate::i18n::{edit_menu, explain_git_problem};
use crate::keeping::{Place, forget};
use crate::settings::{Settings, settings_dir};

/// Where the SSH keys are, when it is not `~/.ssh`.
pub struct SshFolder(pub PathBuf);

impl Global for SshFolder {}

pub(super) fn ssh_folder(cx: &App) -> Option<PathBuf> {
    match cx.try_global::<SshFolder>() {
        Some(folder) => Some(folder.0.clone()),
        None => Some(host::home()?.join(".ssh")),
    }
}

pub struct ConnectionsPage {
    /// Proposes the email address as the name of a new key.
    identity: Entity<IdentityForm>,
    /// `None` until they were read.
    keys: Option<Vec<SshKey>>,
    /// Whether a key has the name of the one to make.
    has_new_key: bool,
    copied: Option<PathBuf>,
    card: Option<Card>,
    /// What had the keyboard before the card.
    before: Option<FocusHandle>,
}

/// What is over the page.
enum Card {
    Form(KeyForm),
    SignIn {
        card: Entity<SignIn>,
        _closed: Subscription,
    },
    /// The new key is there.
    Ready(SshKey, FocusHandle),
}

struct KeyForm {
    name: Entity<InputState>,
    passphrase: Entity<InputState>,
    again: Entity<InputState>,
    making: bool,
    failure: Option<String>,
    _events: [Subscription; 3],
}

impl KeyForm {
    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().to_string()
    }

    fn has_passphrase(&self, cx: &App) -> bool {
        !self.passphrase.read(cx).value().is_empty()
    }

    fn is_ready(&self, cx: &App) -> bool {
        let same = Self::text(&self.passphrase, cx) == Self::text(&self.again, cx);
        !self.making && (same || !self.has_passphrase(cx))
    }
}

impl ConnectionsPage {
    pub fn new(identity: Entity<IdentityForm>) -> Self {
        Self {
            identity,
            keys: None,
            has_new_key: false,
            copied: None,
            card: None,
            before: None,
        }
    }

    /// Reads the keys again: they may have changed since the page was last seen.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let git = ready_git(cx);
        let folder = ssh_folder(cx);
        cx.spawn(async move |this, cx| {
            let (Some((program, env)), Some(folder)) = (git.await, folder) else {
                return;
            };
            let keys = SshKeys {
                program: program.path,
                env,
                folder,
            };
            let read = cx.background_spawn(async move { (keys.list(), keys.has_new_key()) });
            let (keys, has_new_key) = read.await;
            let _ = this.update(cx, |page, cx| {
                page.keys = Some(keys);
                page.has_new_key = has_new_key;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let email = self.identity.read(cx).known().map(|known| &known.email);
        let email = email.cloned().unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(email));
        let [passphrase, again] =
            [(); 2].map(|()| cx.new(|cx| InputState::new(window, cx).masked(true)));
        let events = [&name, &passphrase, &again].map(|field| {
            cx.subscribe_in(
                field,
                window,
                |page, field, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => page.press_enter(field, window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
        });
        self.before = window.focused(cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        self.card = Some(Card::Form(KeyForm {
            name,
            passphrase,
            again,
            making: false,
            failure: None,
            _events: events,
        }));
        cx.notify();
    }

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before = window.focused(cx);
        let card = cx.new(|cx| SignIn::anywhere(window, cx));
        let _closed = cx.subscribe_in(&card, window, |page, _, _: &Closed, window, cx| {
            page.close(window, cx);
        });
        self.card = Some(Card::SignIn { card, _closed });
        cx.notify();
    }

    /// Goes to the next field, or makes the key after the last one.
    fn press_enter(
        &mut self,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Card::Form(form)) = &self.card else {
            return;
        };
        let next = if *field == form.name {
            &form.passphrase
        } else if *field == form.passphrase && form.has_passphrase(cx) {
            &form.again
        } else {
            return self.make(window, cx);
        };
        next.clone().update(cx, |next, cx| next.focus(window, cx));
    }

    fn make(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Card::Form(form)) = &mut self.card else {
            return;
        };
        let (Some(folder), true) = (ssh_folder(cx), form.is_ready(cx)) else {
            return;
        };
        form.making = true;
        form.failure = None;
        let name = KeyForm::text(&form.name, cx).trim().to_owned();
        let passphrase = KeyForm::text(&form.passphrase, cx);
        let asker = asker(cx).unwrap_or_default();
        let git = ready_git(cx);
        cx.spawn_in(window, async move |this, cx| {
            let made = match git.await {
                Some((program, env)) => {
                    let keys = SshKeys {
                        program: program.path,
                        env,
                        folder,
                    };
                    let made = async move { keys.make(&name, &passphrase, &asker) };
                    cx.background_spawn(made).await
                }
                None => Err(Default::default()),
            };
            let _ = this.update_in(cx, |page, window, cx| {
                match (made, &mut page.card) {
                    (Ok(key), _) => {
                        let focus = cx.focus_handle();
                        focus.focus(window, cx);
                        page.card = Some(Card::Ready(key, focus));
                    }
                    (Err(failure), Some(Card::Form(form))) => {
                        form.making = false;
                        form.failure = Some(match &failure.problem {
                            Some(problem) => explain_git_problem(problem),
                            None => failure.message,
                        });
                    }
                    _ => {}
                }
                page.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn copy(&mut self, key: &SshKey, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(key.public.clone()));
        self.copied = Some(key.path.clone());
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.card = None;
        if let Some(before) = self.before.take() {
            before.focus(window, cx);
        }
        cx.notify();
    }

    pub fn content(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let accounts = self.account_rows(cx);
        let what = t!("settings.accounts.where");
        let mut shown = vec![section(t!("settings.accounts.group"), what, accounts, cx)];
        if let Some(keys) = &self.keys {
            let rows = self.key_rows(keys, cx);
            let place = t!("settings.keys.where", path = shown_folder(cx));
            shown.push(section(t!("settings.keys.group"), place, rows, cx));
        }
        let place = match System::HERE {
            System::Mac => t!("settings.logins.where.mac"),
            System::Windows => t!("settings.logins.where.windows"),
            System::Linux => t!("settings.logins.where.linux"),
        };
        let kept = kept_rows(cx);
        shown.push(section(t!("settings.logins.kept"), place, kept, cx));
        shown.push(
            div()
                .px_4()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.logins.note").into_owned())
                .into_any_element(),
        );
        shown
    }

    fn account_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let accounts = accounts(cx).into_iter().enumerate();
        let mut rows: Vec<_> = accounts.map(|(i, a)| account_row(i, a, cx)).collect();
        let open = cx.listener(|page, _: &(), window, cx| page.sign_in(window, cx));
        let control = form::button(
            "settings-add-account",
            t!("settings.accounts.add_button"),
            move |window, cx| open(&(), window, cx),
        );
        let note = t!("settings.accounts.add_note").into_owned();
        let title = t!("settings.accounts.add");
        rows.push(form::row(title, Some(note.into()), control, cx));
        rows
    }

    fn key_rows(&self, keys: &[SshKey], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows: Vec<_> = keys
            .iter()
            .enumerate()
            .map(|(i, key)| {
                let copy = cx.listener({
                    let key = key.clone();
                    move |page, _: &(), _, cx| page.copy(&key, cx)
                });
                let label = self.copy_label(key);
                let control = form::button(("settings-copy-key", i), label, move |window, cx| {
                    copy(&(), window, cx)
                });
                let file = file_name(&key.path);
                form::row(file, Some(details(key).into()), control, cx)
            })
            .collect();
        let make = t!("settings.keys.make");
        rows.push(match self.has_new_key {
            true => {
                let why = t!("settings.keys.never_replaced", name = NEW_KEY).into_owned();
                let control = form::button_off("settings-make-key", make.clone());
                form::row(make, Some(why.into()), control, cx)
            }
            false => {
                let open = cx.listener(|page, _: &(), window, cx| page.open_form(window, cx));
                let title = match keys.is_empty() {
                    true => t!("settings.keys.none"),
                    false => make.clone(),
                };
                let control = form::button("settings-make-key", make, move |window, cx| {
                    open(&(), window, cx)
                });
                let why = t!("settings.keys.why").into_owned();
                form::row(title, Some(why.into()), control, cx)
            }
        });
        rows
    }

    fn copy_label(&self, key: &SshKey) -> SharedString {
        match self.copied.as_ref() == Some(&key.path) {
            true => t!("settings.keys.copied"),
            false => t!("settings.keys.copy"),
        }
        .into()
    }

    /// The card over the window, if one is open.
    pub fn overlay(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = match self.card.as_ref()? {
            Card::SignIn { card, .. } => return Some(card.clone().into_any_element()),
            Card::Form(form) => dialog(render_form(form, cx), window, cx),
            Card::Ready(key, focus) => dialog(self.render_ready(key, cx), window, cx)
                .track_focus(focus)
                .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" {
                        page.close(window, cx);
                    }
                })),
        };
        let card = card
            .key_context(DIALOG)
            .on_action(cx.listener(|page, _: &CloseOverlay, window, cx| page.close(window, cx)));
        Some(card.into_any_element())
    }

    fn render_ready(&self, key: &SshKey, cx: &mut Context<Self>) -> AnyElement {
        let copied = key.clone();
        let link = |id: &'static str, text: SharedString, page: &'static str| {
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .flex()
                .items_center()
                .gap_1()
                .text_color(cx.theme().link)
                .cursor_pointer()
                .on_click(move |_, _, cx| cx.open_url(page))
                .child(text)
                .child(Icon::new(icons::OUTSIDE).xsmall())
        };
        let add = |site| SharedString::from(t!("settings.keys.add", site = site).into_owned());
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title(t!("settings.keys.ready")))
            .child(
                div()
                    .text_color(muted)
                    .child(t!("settings.keys.give").into_owned()),
            )
            .child(copyable("key-public", key.public.clone(), cx))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .text_xs()
                    .child(link("key-github", add("GitHub"), GITHUB))
                    .child(link("key-gitlab", add("GitLab"), GITLAB)),
            )
            .child(buttons([
                button(
                    "key-copy",
                    self.copy_label(key),
                    Look::Plain,
                    cx,
                    move |page: &mut Self, _, cx| page.copy(&copied, cx),
                ),
                button(
                    "key-done",
                    t!("settings.keys.done"),
                    Look::Main,
                    cx,
                    |page: &mut Self, window, cx| page.close(window, cx),
                ),
            ]))
            .into_any_element()
    }
}

/// Where these sites take a public key.
pub(super) const GITHUB: &str = "https://github.com/settings/ssh/new";
const GITLAB: &str = "https://gitlab.com/-/user_settings/ssh_keys";

fn render_form(form: &KeyForm, cx: &mut Context<ConnectionsPage>) -> AnyElement {
    let theme = cx.theme();
    let (muted, danger) = (theme.muted_foreground, theme.danger);
    let field = |id: &'static str, label: SharedString, input: &Entity<InputState>| {
        let input = Input::new(input).id(id).aria_label(label.clone());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(muted).child(label))
            .child(input.context_menu(edit_menu))
    };
    let line = |id: &'static str, text: String, color| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .text_xs()
            .text_color(color)
            .child(text)
    };
    let has_passphrase = form.has_passphrase(cx);
    let differs = has_passphrase
        && !form.again.read(cx).value().is_empty()
        && !form.is_ready(cx)
        && !form.making;
    let look = match form.is_ready(cx) {
        true => Look::Main,
        false => Look::Off,
    };
    let name = t!("settings.keys.name").into();
    let passphrase = t!("settings.keys.passphrase").into();
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(title(t!("settings.keys.title")))
        .child(field("key-name", name, &form.name))
        .child(field("key-passphrase", passphrase, &form.passphrase))
        .map(|card| match has_passphrase {
            true => card.child(field(
                "key-again",
                t!("settings.keys.again").into(),
                &form.again,
            )),
            false => card.child(line(
                "key-unprotected",
                t!("settings.keys.unprotected").into_owned(),
                muted,
            )),
        })
        .when(differs, |card| {
            let text = t!("settings.keys.differ").into_owned();
            card.child(line("key-differ", text, danger))
        })
        .children(form.failure.clone().map(|failure| {
            let text = format!("{}\n{failure}", t!("settings.keys.failed"));
            line("key-failure", text, danger)
        }))
        .child(buttons([
            button(
                "key-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |page: &mut ConnectionsPage, window, cx| page.close(window, cx),
            ),
            button(
                "key-confirm",
                t!("settings.keys.confirm"),
                look,
                cx,
                |page: &mut ConnectionsPage, window, cx| page.make(window, cx),
            ),
        ]))
        .into_any_element()
}

fn account_row(i: usize, account: Account, cx: &App) -> AnyElement {
    let service = Service::from_code(&account.service);
    let name = service.map_or(account.service.clone(), |s| s.name().to_owned());
    let place = place(&account.home);
    let who = t!(
        "settings.accounts.account",
        name = account.name,
        place = place
    )
    .into_owned();
    let sign_out = t!("settings.accounts.sign_out");
    let control = form::button(("settings-sign-out", i), sign_out, move |_, cx| {
        remove(&account.home, cx);
    });
    form::row(name, Some(who.into()), control, cx)
}

/// What is kept in the vault of the system.
fn kept_rows(cx: &App) -> Vec<AnyElement> {
    let kept = Settings::load(&settings_dir(cx)).kept_logins;
    if kept.is_empty() {
        let nothing = t!("settings.logins.none");
        return vec![form::row(nothing, None, div(), cx)];
    }
    let rows = kept.into_iter().enumerate().map(|(i, place)| {
        let (name, what) = match &place {
            Place::Login { server, user } => {
                let name = server.split_once("://").map_or(&**server, |(_, name)| name);
                (name, t!("settings.logins.login", user = user))
            }
            Place::Password { account } => (&**account, t!("settings.logins.password")),
            Place::Key { path } => (&**path, t!("settings.logins.passphrase")),
        };
        let (name, what) = (name.to_owned(), what.into_owned());
        let control = form::button(("settings-forget", i), t!("settings.logins.forget"), {
            move |_, cx| {
                forget(|other| *other == place, cx);
                cx.refresh_windows();
            }
        });
        form::row(name, Some(what.into()), control, cx)
    });
    rows.collect()
}

/// `ED25519, me@example.test, protected by a passphrase`
fn details(key: &SshKey) -> String {
    let protection = match key.has_passphrase {
        Some(true) => t!("settings.keys.protected").into_owned(),
        Some(false) => t!("settings.keys.open").into_owned(),
        None => String::new(),
    };
    let parts = [key.kind.clone(), key.name.clone(), protection];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

pub(super) fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn shown_folder(cx: &App) -> String {
    let folder = ssh_folder(cx).unwrap_or_default();
    System::HERE.shown_path(&folder, host::home().as_deref())
}

/// Rows under their title, with where they come from.
fn section(
    title: impl Into<SharedString>,
    place: impl Into<SharedString>,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let place = div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(place.into());
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_4()
                .flex()
                .items_baseline()
                .gap_2()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
                .child(place),
        )
        .child(form::rows(rows, cx))
        .into_any_element()
}
