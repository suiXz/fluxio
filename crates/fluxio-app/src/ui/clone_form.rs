//! The window that asks what to clone, and where.

use std::path::{Component, Path, PathBuf};

use fluxio_core::folder_of_address;
use fluxio_git::create::{CloneRequest, CloneScope};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, PathPromptOptions, Subscription,
    TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG};
use super::branch_actions::{Look, button, buttons, dialog, title};
use super::clone_scope::ScopeChoice;
use super::form::{Entry, select};
use super::marks::Mark;
use super::notifications::home_path;
use super::profile::label;
use super::worktree_actions::{holds_files, typed_path};
use crate::i18n::edit_menu;
use crate::profiles::{Profile, ProfileId};
use crate::settings::Settings;

/// What the window answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloneFormEvent {
    Cancelled,
    Confirmed(CloneRequest),
}

pub struct CloneForm {
    address: Entity<InputState>,
    parent: Entity<InputState>,
    name: Entity<InputState>,
    submodules: bool,
    /// The folders are chosen once it is cloned.
    choose_folders: bool,
    scope: ScopeChoice,
    /// Where the profiles are, and their folders.
    settings: Settings,
    /// The profile the user chose, rather than the one of the folder.
    picked: Option<ProfileId>,
    /// The name last proposed; once the name differs, it is the user's.
    proposed: String,
    _events: [Subscription; 4],
}

impl EventEmitter<CloneFormEvent> for CloneForm {}

impl CloneForm {
    /// An empty form, to clone in `parent`.
    pub fn new(
        parent: &Path,
        settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_scope(CloneScope::default(), parent, settings, window, cx)
    }

    fn with_scope(
        scope: CloneScope,
        parent: &Path,
        settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let address = field(String::new(), window, cx);
        let parent = field(home_path(parent), window, cx);
        let name = field(String::new(), window, cx);
        let scope = ScopeChoice::new(scope, window, cx);
        let typed = |follows: bool| {
            move |form: &mut Self,
                  _: &Entity<InputState>,
                  event: &InputEvent,
                  window: &mut Window,
                  cx: &mut Context<Self>| match event {
                InputEvent::PressEnter { .. } => form.confirm(cx),
                InputEvent::Change if follows => form.follow_address(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        };
        let events = [
            cx.subscribe_in(&address, window, typed(true)),
            cx.subscribe_in(&parent, window, typed(false)),
            cx.subscribe_in(&name, window, typed(false)),
            cx.subscribe_in(&scope.count, window, typed(false)),
        ];
        address.update(cx, |input, cx| input.focus(window, cx));
        Self {
            address,
            parent,
            name,
            submodules: true,
            choose_folders: false,
            scope,
            settings,
            picked: None,
            proposed: String::new(),
            _events: events,
        }
    }

    /// The form as it was when `request` was confirmed.
    pub fn again(
        request: &CloneRequest,
        settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let parent = request.folder.parent().unwrap_or(Path::new("/"));
        let mut form = Self::with_scope(request.scope, parent, settings, window, cx);
        let name = request.folder.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        form.proposed = folder_of_address(&request.address);
        form.submodules = request.submodules;
        form.choose_folders = request.without_folders;
        form.picked = form.settings.profile_with(request.profile.as_ref());
        for (field, value) in [(&form.address, &request.address), (&form.name, &name)] {
            field.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        }
        form
    }

    /// Keeps the folder on the name of the repository until the user picks one of their own.
    fn follow_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let proposed = folder_of_address(&self.address.read(cx).value());
        if self.name.read(cx).value().as_ref() == self.proposed {
            let value = proposed.clone();
            self.name
                .update(cx, |name, cx| name.set_value(value, window, cx));
            self.proposed = proposed;
        }
        cx.notify();
    }

    pub(super) fn scope_mut(&mut self) -> &mut ScopeChoice {
        &mut self.scope
    }

    fn text(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_owned()
    }

    /// The folder the clone makes; nothing while a part of it is missing.
    fn folder(&self, cx: &App) -> Option<PathBuf> {
        let (parent, name) = (Self::text(&self.parent, cx), Self::text(&self.name, cx));
        (!parent.is_empty() && !name.is_empty()).then(|| typed_path(&parent).join(name))
    }

    /// Who will work in the repository, and the folder that says so.
    fn profile(&self, cx: &App) -> (&Profile, Option<&Path>) {
        let picked = self.picked.and_then(|id| self.settings.profile(id));
        if let Some(profile) = picked {
            return (profile, None);
        }
        let folder = self.folder(cx);
        let attached = folder.and_then(|folder| self.settings.attached_profile(&folder));
        match attached {
            Some((profile, folder)) => (profile, Some(folder)),
            None => (&self.settings.default_profile, None),
        }
    }

    /// The menu of the profiles; nothing while there is only one.
    fn profile_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choices = self.settings.usable_profiles();
        if choices.is_empty() {
            return None;
        }
        let (profile, folder) = self.profile(cx);
        let entries = choices.iter().map(|profile| Entry {
            key: profile.id.to_string().into(),
            name: label(profile).into(),
        });
        let entity = cx.entity().downgrade();
        let shown = label(profile);
        let entries = entries.collect();
        let control = select("clone-profile", shown, entries, move |key, cx| {
            let _ = entity.update(cx, |form, cx| {
                form.picked = key.parse().ok();
                cx.notify();
            });
        });
        let why = folder.map(|folder| {
            let why = t!("clone.profile_why", folder = home_path(folder)).into_owned();
            div()
                .id("clone-profile-why")
                .test_support()
                .aria_label(why.clone())
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(why)
        });
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t!("clone.profile"))
                    .children(why),
            )
            .child(control);
        Some(row.into_any_element())
    }

    /// Why the folder cannot be used.
    fn error(&self, cx: &App) -> Option<String> {
        let folder = self.folder(cx)?;
        let name = Self::text(&self.name, cx);
        let mut parts = Path::new(&name).components();
        let one = matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
        let problem = if !one {
            t!("clone.bad_name")
        } else if !folder.is_absolute() {
            t!("worktree.relative_path")
        } else if holds_files(&folder) {
            t!("worktree.folder_not_empty")
        } else {
            return None;
        };
        Some(problem.into_owned())
    }

    /// What the window would clone; nothing while the answer is not usable.
    fn request(&self, cx: &App) -> Option<CloneRequest> {
        let address = Self::text(&self.address, cx);
        if address.is_empty() || self.error(cx).is_some() {
            return None;
        }
        Some(CloneRequest {
            address,
            folder: self.folder(cx)?,
            submodules: self.submodules,
            scope: self.scope.scope(cx)?,
            without_folders: self.choose_folders,
            profile: self.profile(cx).0.config(),
        })
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.request(cx) {
            cx.emit(CloneFormEvent::Confirmed(request));
        }
    }
}

/// Lets the user pick a folder of the computer for a field.
pub(super) fn choose_folder<V: 'static>(
    field: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t!("worktree.create.choose").into_owned().into()),
    });
    let field = field.downgrade();
    cx.spawn_in(window, async move |_, cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = field.update_in(cx, |field, window, cx| {
            field.set_value(home_path(&path), window, cx);
            // Set by the program, a value does not tell that it changed.
            cx.emit(InputEvent::Change);
        });
    })
    .detach();
}

impl Render for CloneForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.request(cx).is_some();
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let label = |text: std::borrow::Cow<'static, str>| {
            div().text_xs().text_color(muted).child(text.into_owned())
        };
        let field = |id: &'static str, input: &Entity<InputState>| {
            Input::new(input).id(id).context_menu(edit_menu)
        };
        let note = match self.error(cx) {
            Some(error) => Some(("clone-error", danger, error)),
            None => self.folder(cx).map(|folder| {
                let text = t!("clone.will_create", path = home_path(&folder)).into_owned();
                ("clone-folder", muted, text)
            }),
        };
        let submodules = (Mark::tick(self.submodules), t!("clone.with_submodules"));
        let folders = (Mark::tick(self.choose_folders), t!("clone.folders"));
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title(t!("clone.title")))
            .child(label(t!("clone.address")))
            .child(field("clone-address", &self.address))
            .child(label(t!("clone.parent")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(field("clone-parent", &self.parent)))
                    .child(button(
                        "clone-choose",
                        t!("worktree.create.choose"),
                        Look::Plain,
                        cx,
                        |form: &mut Self, window, cx| choose_folder(&form.parent, window, cx),
                    )),
            )
            .child(label(t!("clone.name")))
            .child(field("clone-name", &self.name))
            .children(note.map(|(id, color, text)| {
                div()
                    .id(id)
                    .test_support()
                    .aria_label(text.clone())
                    .w_full()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(color)
                    .child(text)
            }))
            .child(self.scope.render(cx))
            .child(
                div()
                    .id("clone-folders")
                    .test_support()
                    .aria_label(format!("{} {}", folders.0, folders.1))
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|form, _, _, cx| {
                        form.choose_folders = !form.choose_folders;
                        cx.notify();
                    }))
                    .child(folders.0)
                    .child(folders.1),
            )
            .child(
                div()
                    .id("clone-submodules")
                    .test_support()
                    .aria_label(format!("{} {}", submodules.0, submodules.1))
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|form, _, _, cx| {
                        form.submodules = !form.submodules;
                        cx.notify();
                    }))
                    .child(submodules.0)
                    .child(submodules.1),
            )
            .children(self.profile_row(cx))
            .child(buttons([
                button(
                    "prompt-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |_, _, cx| cx.emit(CloneFormEvent::Cancelled),
                ),
                button(
                    "prompt-confirm",
                    t!("clone.confirm"),
                    if ready { Look::Main } else { Look::Off },
                    cx,
                    |form: &mut Self, _, cx| form.confirm(cx),
                ),
            ]));
        dialog(card, window, cx)
            .key_context(DIALOG)
            .on_action(cx.listener(|_, _: &CloseOverlay, _, cx| {
                cx.emit(CloneFormEvent::Cancelled);
            }))
    }
}
