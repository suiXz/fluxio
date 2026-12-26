//! Who commits in the repository shown: the profile above the message, the one its folder gives,
//! and the question before a commit with another.

use std::path::{Path, PathBuf};

use fluxio_git::identity::{Identity, UserConfig};
use fluxio_git::profile::{ProfileConfig, RepoIdentity};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Context, Hsla, Task, TestSupportExt, WeakEntity, div, prelude::*, rgb,
};
use rust_i18n::t;

use super::form::marked;
use super::notifications::home_path;
use super::repo_view::RepoView;
use super::settings_window::open_profiles;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::profiles::{DEFAULT, Profile, ProfileId, UsedProfile};
use crate::settings::Settings;

/// Who commits here; empty while there is one profile only.
#[derive(Default)]
pub(super) struct RepoProfile {
    choices: Vec<Profile>,
    /// The profile of the folder that holds the repository.
    attached: Option<(ProfileId, PathBuf)>,
    /// `None` until git has answered.
    known: Option<RepoIdentity>,
    used: Option<UsedProfile>,
    /// Who the user is without any profile.
    everywhere: Identity,
    /// A profile is being written: a commit waits for it.
    writing: bool,
    waiting: Option<CommitWay>,
    _work: Option<Task<()>>,
}

/// A way to commit, done once the profile is settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommitWay {
    Usual,
    WithoutHooks,
    AndPush,
}

/// What a message about profiles lets do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ProfileOffer {
    /// The repository took the one of its folder.
    Taken,
    /// A commit would go with another one than this.
    Commit(CommitWay, ProfileId),
}

/// What is shown of a profile: the default one is named by Fluxio until the user does.
pub(super) fn label(profile: &Profile) -> String {
    match profile.label.trim() {
        "" if profile.is_default() => t!("profile.personal").into_owned(),
        "" => t!("profile.unnamed").into_owned(),
        label => label.to_owned(),
    }
}

/// Every profile has its color, the same in every place.
pub(super) fn color(id: ProfileId, cx: &App) -> Hsla {
    let lane = usize::try_from(id).unwrap_or_default();
    rgb(skin(cx).lanes.color(lane, cx.theme().is_dark())).into()
}

impl RepoProfile {
    fn choice(&self, id: ProfileId) -> Option<&Profile> {
        self.choices.iter().find(|profile| profile.id == id)
    }

    fn follow(&mut self, settings: &Settings, repo: &Path) {
        self.choices = settings.usable_profiles().into_iter().cloned().collect();
        let attached = settings.attached_profile(repo);
        self.attached = attached.map(|(profile, folder)| (profile.id, folder.to_owned()));
        let known = self.known.as_ref();
        self.used = known.map(|known| settings.used_profile(repo, known));
    }
}

impl RepoView {
    /// Reads who commits here, and takes the profile of the folder in a repository that has none.
    pub(super) fn read_profile(&mut self, cx: &mut Context<Self>) {
        if self.profile.writing {
            return;
        }
        let settings = Settings::load(self.settings_dir());
        let repo = self.path().to_path_buf();
        self.profile.follow(&settings, &repo);
        if self.profile.choices.is_empty() {
            self.profile._work = None;
            return;
        }
        let is_new = !settings.repo_profiles.contains_key(self.path());
        let attached = self.profile.attached.as_ref().filter(|_| is_new);
        let taken = attached.and_then(|(id, _)| Some((*id, settings.profile(*id)?.config()?)));
        let (git, folder) = (ready_git(cx), self.path().to_path_buf());
        self.profile._work = Some(cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let program = program.path;
            let read = cx.background_spawn(async move {
                let git = UserConfig { program, env };
                let taken = taken.filter(|_| git.is_free_for_profile(&folder));
                let taken = taken.map(|(id, config)| (id, git.set_profile(&folder, &config)));
                (git.repo_identity(&folder), git.identity(), taken)
            });
            let (known, everywhere, taken) = read.await;
            let _ = this.update(cx, |view, cx| {
                view.profile.known = Some(known);
                view.profile.everywhere = everywhere;
                match taken {
                    Some((id, Ok(()))) => view.tell_taken(id, cx),
                    Some((_, Err(failure))) => {
                        let title = t!("profile.failed").into_owned();
                        view.show_failure(title, failure.message, cx);
                    }
                    None => {}
                }
                view.follow_profiles(cx);
            });
        }));
    }

    fn follow_profiles(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::load(self.settings_dir());
        let repo = self.path().to_path_buf();
        self.profile.follow(&settings, &repo);
        cx.notify();
    }

    fn tell_taken(&mut self, id: ProfileId, cx: &mut Context<Self>) {
        let repo = self.path().to_path_buf();
        self.change_settings(|settings| _ = settings.repo_profiles.insert(repo, id), cx);
        if let Some(profile) = self.profile.choice(id) {
            let title = t!("profile.taken.title", name = label(profile)).into_owned();
            let text = t!("profile.taken.text", email = profile.email).into_owned();
            self.announce_profile(title, text, ProfileOffer::Taken, cx);
        }
    }

    /// Writes the choice of the user in the settings of the repository.
    pub fn use_profile(&mut self, id: ProfileId, cx: &mut Context<Self>) {
        let Some(profile) = self.profile.choice(id) else {
            return;
        };
        let config: Option<ProfileConfig> = profile.config();
        let repo = self.path().to_path_buf();
        self.change_settings(|settings| _ = settings.repo_profiles.insert(repo, id), cx);
        self.close_profile_offers(cx);
        self.profile.writing = true;
        let (git, folder) = (ready_git(cx), self.path().to_path_buf());
        self.profile._work = Some(cx.spawn(async move |this, cx| {
            let written = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let write = cx.background_spawn(async move {
                        let git = UserConfig { program, env };
                        let written = match config {
                            Some(config) => git.set_profile(&folder, &config),
                            None => git.clear_profile(&folder),
                        };
                        (written, git.repo_identity(&folder))
                    });
                    Some(write.await)
                }
                None => None,
            };
            let _ = this.update(cx, |view, cx| {
                view.profile.writing = false;
                let waiting = view.profile.waiting.take();
                let Some((written, known)) = written else {
                    return;
                };
                view.profile.known = Some(known);
                view.follow_profiles(cx);
                match (written, waiting) {
                    (Err(failure), _) => {
                        let title = t!("profile.failed").into_owned();
                        view.show_failure(title, failure.message, cx);
                    }
                    (Ok(()), Some(way)) => view.commit_by(way, cx),
                    (Ok(()), None) => {}
                }
            });
        }));
        cx.notify();
    }

    /// Keeps what the user has everywhere, rather than the profile of the folder.
    pub(super) fn keep_default_profile(&mut self, cx: &mut Context<Self>) {
        self.confirm_profile(cx);
        self.use_profile(DEFAULT, cx);
    }

    /// The user knows that this repository does not follow its folder: it is not asked again.
    fn confirm_profile(&mut self, cx: &mut Context<Self>) {
        let repo = self.path().to_path_buf();
        self.change_settings(|settings| _ = settings.profile_confirmed.insert(repo), cx);
    }

    /// Whether a commit waits: for the profile to be written, or for the user to choose it.
    pub(super) fn waits_for_profile(&mut self, way: CommitWay, cx: &mut Context<Self>) -> bool {
        if self.profile.writing {
            self.profile.waiting = Some(way);
            return true;
        }
        let (Some((wanted, folder)), Some(UsedProfile::Known(used))) =
            (&self.profile.attached, self.profile.used)
        else {
            return false;
        };
        let (Some(wanted), Some(used)) = (self.profile.choice(*wanted), self.profile.choice(used))
        else {
            return false;
        };
        let settings = Settings::load(self.settings_dir());
        if wanted.id == used.id || settings.profile_confirmed.contains(self.path()) {
            return false;
        }
        let title = t!("profile.other.title", folder = home_path(folder)).into_owned();
        let text = t!("profile.other.text", name = label(used)).into_owned();
        let offer = ProfileOffer::Commit(way, wanted.id);
        self.close_profile_offers(cx);
        self.announce_profile(title, text, offer, cx);
        true
    }

    /// Commits with the profile in use, now and from now on.
    pub(super) fn commit_anyway(&mut self, way: CommitWay, cx: &mut Context<Self>) {
        self.confirm_profile(cx);
        self.commit_by(way, cx);
    }

    /// Commits once the repository has the profile of its folder.
    pub(super) fn commit_with(&mut self, id: ProfileId, way: CommitWay, cx: &mut Context<Self>) {
        self.use_profile(id, cx);
        if self.profile.writing {
            self.profile.waiting = Some(way);
        }
    }

    fn commit_by(&mut self, way: CommitWay, cx: &mut Context<Self>) {
        match way {
            CommitWay::Usual => self.commit(cx),
            CommitWay::WithoutHooks => self.commit_without_hooks(cx),
            CommitWay::AndPush => self.commit_and_push(cx),
        }
    }

    /// The label of a profile that can be chosen here.
    pub(super) fn profile_label(&self, id: ProfileId) -> String {
        self.profile.choice(id).map(label).unwrap_or_default()
    }

    /// Who commits, with the menu of the profiles; nothing while there is only one.
    pub(super) fn profile_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (known, used) = (self.profile.known.as_ref()?, self.profile.used?);
        if self.profile.choices.is_empty() {
            return None;
        }
        let (dot, profile) = match used {
            UsedProfile::Known(id) => (color(id, cx), self.profile.choice(id).map(label)),
            UsedProfile::Own => (cx.theme().muted_foreground, None),
        };
        let shown = match profile {
            Some(label) => format!("{} · {label}", known.identity.name),
            None => format!("{} <{}>", known.identity.name, known.identity.email),
        };
        let view = cx.entity().downgrade();
        let button = Button::new("commit-profile-button")
            .w_full()
            .justify_start()
            .dropdown_caret(true)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(profile_dot(dot))
                    .child(div().min_w_0().truncate().child(shown.clone())),
            )
            .dropdown_menu(move |menu, _, cx| profile_menu(menu, &view, cx));
        let chip = div()
            .id("commit-profile")
            .test_support()
            .aria_label(shown)
            .w_full()
            .child(button);
        Some(chip.into_any_element())
    }
}

pub(super) fn profile_dot(color: Hsla) -> impl IntoElement {
    let size = zoomed(10.);
    div().flex_none().size(size).rounded_full().bg(color)
}

fn profile_menu(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let profile = &entity.read(cx).profile;
    let menu =
        profile.choices.iter().fold(menu, |menu, choice| {
            let (id, view) = (choice.id, view.clone());
            let is_used = profile.used == Some(UsedProfile::Known(id));
            let email = match choice.is_default() {
                true => profile.everywhere.email.clone(),
                false => choice.email.clone(),
            };
            let name = label(choice);
            let spoken = marked(&name, is_used);
            let item = PopupMenuItem::element(move |_, cx| {
                let muted = cx.theme().muted_foreground;
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(profile_dot(color(id, cx)))
                    .child(div().flex_1().child(name.clone()))
                    .child(div().text_xs().text_color(muted).child(email.clone()))
            });
            menu.item(item.accessibility_label(spoken).checked(is_used).on_click(
                move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.use_profile(id, cx));
                },
            ))
        });
    menu.separator().item(
        PopupMenuItem::new(t!("profile.manage").into_owned())
            .on_click(|_, _, cx| open_profiles(cx)),
    )
}
