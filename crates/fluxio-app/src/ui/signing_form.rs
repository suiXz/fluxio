//! The settings that sign the commits.

use std::path::PathBuf;
use std::rc::Rc;

use fluxio_git::identity::UserConfig;
use fluxio_git::signing::{GpgKey, Signing, SigningKind, key_file, written_key_file};
use fluxio_git::ssh_keys::{SshKey, SshKeys};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, SharedString, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::connections::{GITHUB, file_name, ssh_folder};
use super::form::{self, Choice, Entry};
use super::icons;
use super::settings_window::open_connections;
use crate::git_choice::ready_git;
use crate::host;
use crate::settings::{Settings, settings_dir};

const KINDS: [Option<SigningKind>; 3] = [None, Some(SigningKind::Ssh), Some(SigningKind::Gpg)];

pub struct SigningForm {
    /// `None` until git has answered.
    known: Option<Known>,
    /// What was chosen without any key for it yet: nothing is written.
    waiting: Option<SigningKind>,
    copied: bool,
    failure: Option<String>,
}

struct Known {
    signing: Signing,
    ssh: Vec<SshKey>,
    /// `None` without GPG.
    gpg: Option<Vec<GpgKey>>,
    /// Open repositories with settings of their own.
    apart: Vec<String>,
}

/// A key as it is written in the settings of git, and as it is shown.
struct Key {
    written: String,
    name: String,
    is_current: bool,
}

impl SigningForm {
    pub fn new() -> Self {
        Self {
            known: None,
            waiting: None,
            copied: false,
            failure: None,
        }
    }

    /// Reads the settings and the keys again: a terminal may have changed them.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let git = ready_git(cx);
        let folder = ssh_folder(cx);
        let tabs = Settings::load(&settings_dir(cx)).session.tabs;
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let read = cx.background_spawn(async move {
                let git = UserConfig { program, env };
                let keys = folder.map(|folder| {
                    let keys = SshKeys {
                        program: git.program.clone(),
                        env: git.env.clone(),
                        folder,
                    };
                    keys.list()
                });
                let apart = tabs.iter().filter(|tab| git.signs_apart(tab));
                let apart = apart.filter_map(|tab| Some(tab.file_name()?.display().to_string()));
                Known {
                    signing: git.signing(),
                    ssh: keys.unwrap_or_default(),
                    gpg: git.gpg_keys(),
                    apart: apart.collect(),
                }
            });
            let known = read.await;
            let _ = this.update(cx, |form, cx| {
                form.known = Some(known);
                cx.notify();
            });
        })
        .detach();
    }

    fn change(&mut self, signing: Signing, cx: &mut Context<Self>) {
        self.waiting = None;
        self.failure = None;
        self.copied = false;
        if let Some(known) = &mut self.known {
            known.signing = signing.clone();
        }
        let git = ready_git(cx);
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let write = cx.background_spawn(async move {
                let git = UserConfig { program, env };
                git.set_signing(&signing)
            });
            let written = write.await;
            let _ = this.update(cx, |form, cx| {
                form.failure = written.err().map(|failure| failure.message);
                form.refresh(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_kind(&mut self, kind: Option<SigningKind>, cx: &mut Context<Self>) {
        let Some(known) = &self.known else {
            return;
        };
        let signing = Signing {
            kind,
            ..known.signing.clone()
        };
        let Some(kind) = kind else {
            return self.change(signing, cx);
        };
        let keys = known.keys(kind);
        let key = keys.iter().find(|key| key.is_current).or(keys.first());
        match key {
            Some(key) => {
                let key = key.written.clone();
                self.change(Signing { key, ..signing }, cx);
            }
            None => {
                self.waiting = Some(kind);
                cx.notify();
            }
        }
    }

    fn choose_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(known) = &self.known {
            let signing = Signing {
                key: key.to_owned(),
                ..known.signing.clone()
            };
            self.change(signing, cx);
        }
    }

    fn sign_tags(&mut self, tags: bool, cx: &mut Context<Self>) {
        if let Some(known) = &self.known {
            let signing = Signing {
                tags,
                ..known.signing.clone()
            };
            self.change(signing, cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let key = self.known.as_ref().and_then(Known::ssh_key);
        if let Some(key) = key {
            cx.write_to_clipboard(ClipboardItem::new_string(key.public.clone()));
            self.copied = true;
            cx.notify();
        }
    }

    pub fn rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(known) = &self.known else {
            return Vec::new();
        };
        let kind = self.waiting.or(known.signing.kind);
        let mut rows = vec![self.kind_row(known, kind, cx)];
        if let Some(kind @ (SigningKind::Ssh | SigningKind::Gpg)) = kind {
            rows.push(key_row(known, kind, cx));
        }
        if self.waiting.is_none() {
            if kind == Some(SigningKind::Ssh) && known.ssh_key().is_some() {
                rows.push(self.github_row(cx));
            }
            if kind.is_some() {
                let change = cx.listener(|form, on: &bool, _, cx| form.sign_tags(*on, cx));
                let on = known.signing.tags;
                let control = form::switch("settings-sign-tags", on, move |on, window, cx| {
                    change(&on, window, cx)
                });
                rows.push(form::row(t!("settings.signing.tags"), None, control, cx));
            }
        }
        rows
    }

    fn kind_row(
        &self,
        known: &Known,
        kind: Option<SigningKind>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let choose = Rc::new(cx.listener(|form, i: &usize, _, cx| {
            form.choose_kind(KINDS[*i], cx);
        }));
        let no_gpg = known.gpg.is_none();
        let choices = KINDS.into_iter().enumerate().map(|(i, choice)| {
            let choose = choose.clone();
            Choice {
                id: ("settings-signing", i).into(),
                name: match choice {
                    Some(SigningKind::Ssh) => t!("settings.signing.ssh"),
                    Some(_) => "GPG".into(),
                    None => t!("settings.signing.none"),
                }
                .into_owned()
                .into(),
                selected: kind == choice,
                off: choice == Some(SigningKind::Gpg) && no_gpg,
                choose: Rc::new(move |i, window, cx| choose(&i, window, cx)),
            }
        });
        let control = form::choices(choices, cx);
        let mut note = vec![t!("settings.signing.note").into_owned()];
        if no_gpg {
            note.push(t!("settings.signing.no_gpg").into_owned());
        }
        if !known.apart.is_empty() {
            let names = known.apart.join(", ");
            note.push(t!("settings.signing.apart", names = names).into_owned());
        }
        note.extend(self.failure.clone());
        let note = note.join(" ");
        let row = form::row(
            t!("settings.signing.label"),
            Some(note.clone().into()),
            control,
            cx,
        );
        div()
            .id("settings-signing-note")
            .test_support()
            .aria_label(note)
            .child(row)
            .into_any_element()
    }

    fn github_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let copy = cx.listener(|form, _: &(), _, cx| form.copy(cx));
        let label = match self.copied {
            true => t!("settings.keys.copied"),
            false => t!("settings.keys.copy"),
        };
        let add: SharedString = t!("settings.signing.add").into_owned().into();
        let control = div()
            .flex()
            .items_center()
            .gap_3()
            .child(form::button(
                "settings-signing-copy",
                label,
                move |window, cx| copy(&(), window, cx),
            ))
            .child(
                div()
                    .id("settings-signing-github")
                    .test_support()
                    .aria_label(add.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(cx.theme().link)
                    .cursor_pointer()
                    .on_click(|_, _, cx| cx.open_url(GITHUB))
                    .child(add)
                    .child(Icon::new(icons::OUTSIDE).xsmall()),
            );
        let note = t!("settings.signing.on_github_note").into_owned();
        form::row(
            t!("settings.signing.on_github"),
            Some(note.into()),
            control,
            cx,
        )
    }
}

impl Known {
    /// The SSH key that signs.
    fn ssh_key(&self) -> Option<&SshKey> {
        let file = private_part(key_file(&self.signing.key, &host::home()?));
        self.ssh.iter().find(|key| key.path == file)
    }

    fn keys(&self, kind: SigningKind) -> Vec<Key> {
        match kind {
            SigningKind::Ssh => {
                let current = self.ssh_key().map(|key| &key.path);
                let keys = self.ssh.iter().map(|key| {
                    let mut public = key.path.clone().into_os_string();
                    public.push(".pub");
                    let public = PathBuf::from(public);
                    let written = host::home().map(|home| written_key_file(&public, &home));
                    Key {
                        written: written.unwrap_or_else(|| public.display().to_string()),
                        name: match key.name.is_empty() {
                            true => file_name(&key.path),
                            false => format!("{}, {}", file_name(&key.path), key.name),
                        },
                        is_current: current == Some(&key.path),
                    }
                });
                keys.collect()
            }
            SigningKind::Gpg => {
                let keys = self.gpg.iter().flatten().map(|key| Key {
                    written: key.fingerprint.clone(),
                    name: format!("{}, {}", short_id(&key.fingerprint), owner_name(&key.owner)),
                    is_current: is_named(key, &self.signing.key),
                });
                keys.collect()
            }
            SigningKind::Other => Vec::new(),
        }
    }
}

/// The menu of the keys, or a way to have one.
fn key_row(known: &Known, kind: SigningKind, cx: &mut Context<SigningForm>) -> AnyElement {
    let is_ssh = kind == SigningKind::Ssh;
    let keys = known.keys(kind);
    let title = t!("settings.signing.key");
    if keys.is_empty() {
        let note = match is_ssh {
            true => t!("settings.keys.none"),
            false => t!("settings.signing.no_gpg_key"),
        };
        let make = is_ssh.then(|| {
            let make = t!("settings.keys.make");
            form::button("settings-signing-make", make, |_, cx| open_connections(cx))
        });
        return form::row(
            title,
            Some(note.into_owned().into()),
            div().children(make),
            cx,
        );
    }
    let current = keys.iter().find(|key| key.is_current);
    // Whatever git has is shown, even a key that is gone.
    let shown = current.map_or(&known.signing.key, |key| &key.name).clone();
    let entries = keys.iter().map(|key| Entry {
        key: key.written.clone().into(),
        name: key.name.clone().into(),
    });
    let entity = cx.entity().downgrade();
    let control = form::select(
        "settings-signing-key",
        shown,
        entries.collect(),
        move |key: &str, cx: &mut App| {
            let _ = entity.update(cx, |form, cx| form.choose_key(key, cx));
        },
    );
    let note = match (current, is_ssh) {
        (None, _) => t!("settings.signing.key_gone"),
        (_, true) => t!("settings.signing.key_ssh"),
        (_, false) => t!("settings.signing.key_gpg"),
    };
    form::row(title, Some(note.into_owned().into()), control, cx)
}

/// The file of the private part, whichever the settings name.
fn private_part(file: PathBuf) -> PathBuf {
    match file.extension().is_some_and(|end| end == "pub") {
        true => file.with_extension(""),
        false => file,
    }
}

/// The end of a fingerprint, as GPG shows it.
pub(super) fn short_id(fingerprint: &str) -> String {
    let start = fingerprint.len().saturating_sub(16);
    let id: Vec<char> = fingerprint.chars().skip(start).collect();
    let parts = id.chunks(4).map(|part| part.iter().collect::<String>());
    parts.collect::<Vec<_>>().join(" ")
}

/// The name of an owner, or all there is without one.
fn owner_name(owner: &str) -> &str {
    let name = owner.split_once(" <").map(|(name, _)| name.trim());
    name.filter(|name| !name.is_empty()).unwrap_or(owner)
}

/// Whether what the settings name is this key: its id, or its owner.
fn is_named(key: &GpgKey, written: &str) -> bool {
    let id = written.trim_start_matches("0x").trim_end_matches('!');
    let id = id.replace(' ', "").to_uppercase();
    (id.len() >= 8 && key.fingerprint.ends_with(&id))
        || (written.contains('@') && key.owner.contains(written))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpg_key_is_named_by_the_end_of_its_id_or_by_its_owner() {
        let key = GpgKey {
            fingerprint: "497611FEA484B718E745EC83C77303C855693409".into(),
            owner: "Alice Martin <alice@example.com>".into(),
        };
        assert_eq!(short_id(&key.fingerprint), "C773 03C8 5569 3409");
        assert_eq!(owner_name(&key.owner), "Alice Martin");
        assert_eq!(owner_name("alice@example.com"), "alice@example.com");
        for named in ["c77303c855693409", "0x55693409", "alice@example.com"] {
            assert!(is_named(&key, named), "{named}");
        }
        for other in ["", "09", "bob@example.com", "C53E3EA223AC52E0"] {
            assert!(!is_named(&key, other), "{other}");
        }
    }
}
