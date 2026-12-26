//! The page of the settings about the profiles: who commits, with which keys, in which folders.

use std::path::{Path, PathBuf};

use fluxio_git::identity::UserConfig;
use fluxio_git::signing::GpgKey;
use fluxio_git::ssh_keys::{SshKey, SshKeys};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, PathPromptOptions, SharedString, Subscription,
    TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::connections::{file_name, ssh_folder};
use super::form::{self, Entry};
use super::identity_form::IdentityForm;
use super::notifications::home_path;
use super::profile::{color, label};
use super::signing_form::short_id;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::edit_menu;
use crate::profiles::{DEFAULT, Profile, ProfileId, ProfileSigning};
use crate::settings::{Settings, change_settings, settings_dir};

pub struct ProfilesPage {
    /// Who the default profile is.
    identity: Entity<IdentityForm>,
    chosen: ProfileId,
    label: Entity<InputState>,
    name: Entity<InputState>,
    email: Entity<InputState>,
    ssh: Vec<SshKey>,
    gpg: Vec<GpgKey>,
    /// Whether the user is asked to confirm that the profile goes away.
    deleting: bool,
    failure: Option<String>,
    _events: [Subscription; 3],
}

/// The keys of the menus that are no key.
const NOTHING: &str = "";
const WITH_SSH: &str = "ssh";

impl ProfilesPage {
    pub fn new(
        identity: Entity<IdentityForm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [label, name, email] = [(); 3].map(|()| cx.new(|cx| InputState::new(window, cx)));
        let typed =
            |page: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>| {
                match event {
                    InputEvent::PressEnter { .. } => page.save(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }
            };
        let events = [
            cx.subscribe(&label, typed),
            cx.subscribe(&name, typed),
            cx.subscribe(&email, typed),
        ];
        let mut page = Self {
            identity,
            chosen: DEFAULT,
            label,
            name,
            email,
            ssh: Vec::new(),
            gpg: Vec::new(),
            deleting: false,
            failure: None,
            _events: events,
        };
        page.choose(DEFAULT, window, cx);
        page
    }

    /// Reads the keys again: they may have changed since the page was last seen.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (git, folder) = (ready_git(cx), ssh_folder(cx));
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let read = cx.background_spawn(async move {
                let git = UserConfig { program, env };
                let ssh = folder.map(|folder| {
                    let keys = SshKeys {
                        program: git.program.clone(),
                        env: git.env.clone(),
                        folder,
                    };
                    keys.list()
                });
                (ssh.unwrap_or_default(), git.gpg_keys().unwrap_or_default())
            });
            let (ssh, gpg) = read.await;
            let _ = this.update(cx, |page, cx| {
                page.ssh = ssh;
                page.gpg = gpg;
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows a profile, with what was typed for another one dropped.
    fn choose(&mut self, id: ProfileId, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = id;
        self.deleting = false;
        self.failure = None;
        let settings = Settings::load(&settings_dir(cx));
        let profile = settings.profile(id).cloned().unwrap_or_default();
        let shown = match id {
            DEFAULT => label(&profile),
            _ => profile.label,
        };
        for (field, text) in [
            (&self.label, shown),
            (&self.name, profile.name),
            (&self.email, profile.email),
        ] {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.identity.read(cx).known();
        let name = known.map(|known| known.name.clone()).unwrap_or_default();
        let mut id = DEFAULT;
        let add = |settings: &mut Settings| id = settings.add_profile(String::new(), name);
        change_settings(&settings_dir(cx), add, cx);
        self.choose(id, window, cx);
        self.label.update(cx, |label, cx| label.focus(window, cx));
    }

    fn typed(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_owned()
    }

    /// The profile with what is typed; nothing while a field is empty or nothing is new.
    fn edited(&self, known: &Profile, cx: &App) -> Option<Profile> {
        let mut edited = Profile {
            label: Self::typed(&self.label, cx),
            ..known.clone()
        };
        if !known.is_default() {
            edited.name = Self::typed(&self.name, cx);
            edited.email = Self::typed(&self.email, cx);
        }
        let is_whole = !edited.label.is_empty() && edited.is_complete();
        let is_new = edited != *known && !(known.is_default() && edited.label == label(known));
        (is_whole && is_new).then_some(edited)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::load(&settings_dir(cx));
        let known = settings.profile(self.chosen);
        if let Some(edited) = known.and_then(|known| self.edited(known, cx)) {
            self.change(|profile| *profile = edited, cx);
        }
    }

    /// Changes the chosen profile, and the repositories that have it.
    fn change(&mut self, change: impl FnOnce(&mut Profile), cx: &mut Context<Self>) {
        let (id, dir) = (self.chosen, settings_dir(cx));
        let before = Settings::load(&dir).profile(id).cloned();
        let change = |settings: &mut Settings| {
            if let Some(profile) = settings.profile_mut(id) {
                change(profile);
            }
        };
        change_settings(&dir, change, cx);
        cx.notify();
        let settings = Settings::load(&dir);
        let after = settings.profile(id).filter(|after| after.is_complete());
        let (Some(before), Some(config)) = (before, after.and_then(Profile::config)) else {
            return;
        };
        let repos = settings.repos_of(id);
        if before.config().as_ref() == Some(&config) || repos.is_empty() {
            return;
        }
        let git = ready_git(cx);
        cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let write = cx.background_spawn(async move {
                let git = UserConfig { program, env };
                // A repository that has someone else since then is not ours to change.
                let is_same = |repo: &&PathBuf| {
                    let known = git.repo_identity(repo);
                    known.is_own && known.identity == before.identity()
                };
                let written = repos
                    .iter()
                    .filter(|repo| repo.is_dir())
                    .filter(is_same)
                    .map(|repo| git.set_profile(repo, &config));
                // All of them are written, whatever the first ones say.
                written.filter_map(Result::err).collect::<Vec<_>>().pop()
            });
            let failure = write.await;
            let _ = this.update(cx, |page, cx| {
                page.failure = failure.map(|failure| failure.message);
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_ssh(&mut self, key: &str, cx: &mut Context<Self>) {
        let key = (key != NOTHING).then(|| PathBuf::from(key));
        self.change(
            |profile| {
                if key.is_none() && profile.signing == ProfileSigning::Ssh {
                    profile.signing = ProfileSigning::Nothing;
                }
                profile.ssh_key = key;
            },
            cx,
        );
    }

    fn choose_signing(&mut self, key: &str, cx: &mut Context<Self>) {
        let signing = match key {
            NOTHING => ProfileSigning::Nothing,
            WITH_SSH => ProfileSigning::Ssh,
            key => ProfileSigning::Gpg(key.to_owned()),
        };
        self.change(|profile| profile.signing = signing, cx);
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("settings.profiles.attach").into_owned().into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |page, cx| {
                for path in paths {
                    page.attach(&path, cx);
                }
            });
        })
        .detach();
    }

    /// Attaches a folder to the chosen profile, and to no other.
    pub(super) fn attach(&mut self, folder: &Path, cx: &mut Context<Self>) {
        // As the repositories are named.
        let folder = fluxio_git::canonical(folder).unwrap_or_else(|_| folder.to_owned());
        let id = self.chosen;
        let change = |settings: &mut Settings| settings.attach_folder(id, folder);
        change_settings(&settings_dir(cx), change, cx);
        cx.notify();
    }

    fn detach(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.change(
            |profile| profile.folders.retain(|known| known != folder),
            cx,
        );
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.chosen;
        let change = |settings: &mut Settings| settings.remove_profile(id);
        change_settings(&settings_dir(cx), change, cx);
        self.choose(DEFAULT, window, cx);
    }

    /// The profiles, then the chosen one; `identity` tells who the default one is.
    pub fn content(&self, identity: Option<AnyElement>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = Settings::load(&settings_dir(cx));
        let Some(profile) = settings.profile(self.chosen) else {
            return Vec::new();
        };
        let muted = cx.theme().muted_foreground;
        let intro = div()
            .text_color(muted)
            .child(t!("settings.profiles.text"))
            .into_any_element();
        let list = settings
            .all_profiles()
            .map(|profile| self.entry(profile, &settings, cx));
        let list = form::rows(list.collect::<Vec<_>>(), cx).into_any_element();

        let mut rows = vec![self.fields(profile, cx)];
        if profile.is_default() {
            rows.extend(identity);
        } else {
            rows.push(self.ssh_row(profile, cx));
            rows.push(self.signing_row(profile, cx));
        }
        rows.push(folders_row(profile, cx));
        let detail = form::rows(rows, cx).into_any_element();
        let failure = self.failure.clone().map(|failure| {
            div()
                .id("profile-failure")
                .test_support()
                .aria_label(failure.clone())
                .text_xs()
                .text_color(cx.theme().danger)
                .child(failure)
                .into_any_element()
        });
        let parts = [intro, list, detail].into_iter().chain(failure);
        parts.chain([self.actions(profile, cx)]).collect()
    }

    fn entry(&self, profile: &Profile, settings: &Settings, cx: &Context<Self>) -> AnyElement {
        let (id, name) = (profile.id, label(profile));
        let is_chosen = id == self.chosen;
        // The chosen one follows the round corners of the box.
        let radius = zoomed(skin(cx).card_radius);
        let is_last = settings.profiles.last().is_none_or(|last| last.id == id);
        let (active, hover) = (cx.theme().secondary_active, cx.theme().list_hover);
        let muted = cx.theme().muted_foreground;
        let email = match self.identity.read(cx).known() {
            Some(known) if profile.is_default() => known.email.clone(),
            _ if profile.email.is_empty() && !profile.is_default() => {
                t!("settings.profiles.incomplete").into_owned()
            }
            _ => profile.email.clone(),
        };
        let used = settings.repos_of(id).len();
        let side = match (profile.is_default(), used) {
            (true, _) => t!("settings.profiles.default").into_owned(),
            (_, 0) => String::new(),
            (_, 1) => t!("settings.profiles.repos.one", count = used).into_owned(),
            _ => t!("settings.profiles.repos.other", count = used).into_owned(),
        };
        let first: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        let round = div()
            .flex_none()
            .size(zoomed(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(color(id, cx))
            .text_color(cx.theme().background)
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .child(first);
        div()
            .id(("profile", id as usize))
            .test_support()
            .aria_label(form::marked(&format!("{name}, {email}"), is_chosen))
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .when(profile.is_default(), |entry| entry.rounded_t(radius))
            .when(is_last, |entry| entry.rounded_b(radius))
            .cursor_pointer()
            .map(|entry| match is_chosen {
                true => entry.bg(active),
                false => entry.hover(move |d| d.bg(hover)),
            })
            .on_click(cx.listener(move |page, _, window, cx| page.choose(id, window, cx)))
            .child(round)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                    .child(div().text_xs().text_color(muted).child(email)),
            )
            .child(div().text_xs().text_color(muted).child(side))
            .into_any_element()
    }

    fn fields(&self, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let field = |id: &'static str, title: SharedString, input: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(title))
                .child(Input::new(input).id(id).context_menu(edit_menu))
        };
        let title = |text: std::borrow::Cow<'static, str>| SharedString::from(text.into_owned());
        let shown = title(t!("settings.profiles.label"));
        let others = (!profile.is_default()).then(|| {
            [
                field("profile-name", title(t!("identity.name")), &self.name),
                field("profile-email", title(t!("identity.email")), &self.email),
            ]
        });
        let save = cx.listener(|page, _: &(), _, cx| page.save(cx));
        let save = self.edited(profile, cx).map(|_| {
            div().flex().justify_end().child(form::button(
                "profile-save",
                t!("settings.identity.save"),
                move |window, cx| save(&(), window, cx),
            ))
        });
        div()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(field("profile-label", shown, &self.label))
            .children(others.map(|others| div().flex().gap_3().children(others)))
            .children(save)
            .into_any_element()
    }

    fn ssh_row(&self, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let any = t!("settings.profiles.any_key").into_owned();
        let shown = profile.ssh_key.as_deref().map(file_name);
        let keys = self.ssh.iter().map(|key| Entry {
            key: key.path.display().to_string().into(),
            name: file_name(&key.path).into(),
        });
        let first = Entry {
            key: NOTHING.into(),
            name: any.clone().into(),
        };
        let entity = cx.entity().downgrade();
        let control = form::select(
            "profile-ssh",
            shown.unwrap_or(any),
            [first].into_iter().chain(keys).collect(),
            move |key, cx| {
                let _ = entity.update(cx, |page, cx| page.choose_ssh(key, cx));
            },
        );
        let is_gone = profile.ssh_key.as_ref().is_some_and(|key| !key.exists());
        let note = match is_gone {
            true => t!("settings.signing.key_gone"),
            false => t!("settings.profiles.key_note"),
        };
        let note = Some(note.into_owned().into());
        form::row(t!("settings.profiles.key"), note, control, cx)
    }

    fn signing_row(&self, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let none = t!("settings.signing.none").into_owned();
        let with_ssh = t!("settings.profiles.with_key").into_owned();
        let shown = match &profile.signing {
            ProfileSigning::Nothing => none.clone(),
            ProfileSigning::Ssh => with_ssh.clone(),
            ProfileSigning::Gpg(key) => format!("GPG, {}", short_id(key)),
        };
        let entry = |key: &str, name: String| Entry {
            key: key.to_owned().into(),
            name: name.into(),
        };
        let with_ssh = profile.ssh_key.as_ref().map(|_| entry(WITH_SSH, with_ssh));
        let gpg = self.gpg.iter().map(|key| {
            let name = format!("GPG, {}, {}", short_id(&key.fingerprint), key.owner);
            entry(&key.fingerprint, name)
        });
        let entries = [entry(NOTHING, none)].into_iter().chain(with_ssh);
        let entity = cx.entity().downgrade();
        let control = form::select(
            "profile-signing",
            shown,
            entries.chain(gpg).collect(),
            move |key, cx| {
                let _ = entity.update(cx, |page, cx| page.choose_signing(key, cx));
            },
        );
        form::row(t!("settings.signing.label"), None, control, cx)
    }

    /// A new profile, and the end of this one, which is asked twice.
    fn actions(&self, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let add = cx.listener(|page, _: &(), window, cx| page.add(window, cx));
        let ask = cx.listener(|page, on: &bool, _, cx| {
            page.deleting = *on;
            cx.notify();
        });
        let ask = std::rc::Rc::new(ask);
        if self.deleting {
            let keep = ask.clone();
            let delete = cx.listener(|page, _: &(), window, cx| page.delete(window, cx));
            let question = t!("settings.profiles.delete_ask", name = label(profile)).into_owned();
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("profile-delete-ask")
                        .test_support()
                        .aria_label(question.clone())
                        .flex_1()
                        .min_w_0()
                        .child(question),
                )
                .child(form::button(
                    "profile-delete-cancel",
                    t!("command.cancel"),
                    move |window, cx| keep(&false, window, cx),
                ))
                .child(form::button(
                    "profile-delete-confirm",
                    t!("settings.profiles.delete"),
                    move |window, cx| delete(&(), window, cx),
                ))
                .into_any_element();
        }
        let delete = (!profile.is_default()).then(|| {
            form::button(
                "profile-delete",
                t!("settings.profiles.delete_more"),
                move |window, cx| ask(&true, window, cx),
            )
        });
        div()
            .flex()
            .justify_between()
            .child(form::button(
                "profile-add",
                t!("settings.profiles.add"),
                move |window, cx| add(&(), window, cx),
            ))
            .children(delete)
            .into_any_element()
    }
}

/// The folders whose repositories take the profile.
fn folders_row(profile: &Profile, cx: &mut Context<ProfilesPage>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let folders = profile.folders.iter().enumerate().map(|(i, folder)| {
        let (name, folder) = (home_path(folder), folder.clone());
        let remove = t!("settings.profiles.detach", folder = name).into_owned();
        div()
            .id(("profile-folder", i))
            .test_support()
            .aria_label(name.clone())
            .flex()
            .items_center()
            .gap_2()
            // A long name leaves the buttons in view.
            .child(
                div()
                    .max_w(zoomed(280.))
                    .truncate()
                    .text_ellipsis_start()
                    .child(name),
            )
            .child(
                div()
                    .id(("profile-detach", i))
                    .test_support()
                    .aria_label(remove)
                    .px_1()
                    .text_color(muted)
                    .cursor_pointer()
                    .on_click(cx.listener(move |page, _, _, cx| page.detach(&folder, cx)))
                    .child("✕"),
            )
    });
    let folders: Vec<_> = folders.collect();
    let pick = cx.listener(|page, _: &(), _, cx| page.pick_folder(cx));
    let control = div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex().flex_col().items_end().children(folders))
        .child(form::button(
            "profile-attach",
            t!("worktree.create.choose"),
            move |window, cx| pick(&(), window, cx),
        ));
    form::row(
        t!("settings.profiles.folders"),
        Some(t!("settings.profiles.folders_note").into_owned().into()),
        control,
        cx,
    )
}
