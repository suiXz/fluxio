//! The settings window: one at a time, opened with ⌘,.

use std::rc::Rc;

use fluxio_git::external_tools::ToolKind;
use fluxio_git::programs::is_bundled;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, FontWeight, Global, SharedString,
    TestSupportExt, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{CheckForUpdates, CloseTab, CloseWindow};
use super::auto_fetch;
use super::command_window::open_command;
use super::connections::ConnectionsPage;
use super::form::{self, Choice, Entry};
use super::identity_form::{IdentityForm, IdentityTyped};
use super::profiles_page::ProfilesPage;
use super::shell::failure_line;
use super::signing_form::SigningForm;
use super::theme::{
    apply_transparency, change_appearance, change_transparency, current_appearance, skin,
    transparency,
};
use super::theme_picker::themes;
use super::{app_window, icons, setup, shell, update_pill, zoomed};
use crate::command_line::{Installed, command_line};
use crate::git_choice::{change_git, current_git, find_gits, known_gits, pick_git};
use crate::host::desktop_menu::desktop_menu;
use crate::i18n::{change_language, current_language};
use crate::model::skin::MAX_TRANSPARENCY;
use crate::open_with::{AppKind, app_choices, change_app, current_app, pick_app};
use crate::settings::{
    Appearance, AutoFetch, Language, Settings, UpdateMode, change_settings, set_edits_files,
    settings_dir,
};
use crate::tool_choice::{change_tool, current_tool, read_tools, tool_choices, tool_name};
use crate::updates::{Step, updates};

const SIDEBAR: f32 = 204.0;
const SLIDER: f32 = 200.0;

/// Brings the settings window forward on the screen in use, opening it first if needed.
pub fn open_settings(cx: &mut App) {
    // They may have changed since.
    read_tools(cx);
    app_window::show(
        || t!("settings.title").into(),
        size(px(880.), px(560.)),
        app_window::Frame::Own,
        SettingsView::new,
        cx,
    );
}

/// Opens the settings where the SSH keys are.
pub fn open_connections(cx: &mut App) {
    cx.set_global(LastPage(Page::Logins));
    open_settings(cx);
}

/// Opens the settings on the page of git, where commits are signed.
pub fn open_git_settings(cx: &mut App) {
    cx.set_global(LastPage(Page::Git));
    open_settings(cx);
}

/// Opens the settings where the applications are chosen.
pub fn open_app_settings(cx: &mut App) {
    cx.set_global(LastPage(Page::Apps));
    open_settings(cx);
}

/// Opens the settings where the profiles are.
pub fn open_profiles(cx: &mut App) {
    cx.set_global(LastPage(Page::Profiles));
    open_settings(cx);
}

/// What the settings are sorted into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Appearance,
    Git,
    Profiles,
    Logins,
    Apps,
}

impl Page {
    pub const ALL: [Page; 6] = [
        Page::General,
        Page::Appearance,
        Page::Git,
        Page::Profiles,
        Page::Logins,
        Page::Apps,
    ];

    fn name(self) -> SharedString {
        match self {
            Page::General => t!("settings.general"),
            Page::Appearance => t!("settings.appearance.group"),
            Page::Git => t!("settings.git.group"),
            Page::Profiles => t!("settings.profiles.group"),
            Page::Logins => t!("settings.logins.group"),
            Page::Apps => t!("settings.apps.group"),
        }
        .into_owned()
        .into()
    }

    fn icon(self) -> gpui_kit::assets::IconName {
        match self {
            Page::General => icons::GENERAL,
            Page::Appearance => icons::APPEARANCE,
            Page::Git => icons::BRANCH,
            Page::Profiles => icons::PROFILES,
            Page::Logins => icons::KEY,
            Page::Apps => icons::APPS,
        }
    }
}

/// The page seen last, shown again as long as Fluxio runs.
struct LastPage(Page);

impl Global for LastPage {}

fn last_page(cx: &App) -> Page {
    let last = cx.try_global::<LastPage>();
    last.map_or(Page::default(), |last| last.0)
}

/// Content of the settings window.
pub struct SettingsView {
    focus: FocusHandle,
    page: Page,
    slider: Entity<SliderState>,
    identity: Entity<IdentityForm>,
    /// The name and the email address are being changed.
    signing: bool,
    /// Why the menu of the desktop stayed as it was.
    menu_error: Option<String>,
    connections: Entity<ConnectionsPage>,
    signing_form: Entity<SigningForm>,
    profiles: Entity<ProfilesPage>,
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        find_gits(cx);
        let identity = cx.new(|cx| IdentityForm::new(window, cx));
        cx.observe(&identity, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&identity, |view, _, _: &IdentityTyped, cx| view.sign(cx))
            .detach();
        let connections = cx.new(|_| ConnectionsPage::new(identity.clone()));
        cx.observe(&connections, |_, _, cx| cx.notify()).detach();
        let signing_form = cx.new(|_| SigningForm::new());
        cx.observe(&signing_form, |_, _, cx| cx.notify()).detach();
        let profiles = cx.new(|cx| ProfilesPage::new(identity.clone(), window, cx));
        cx.observe(&profiles, |_, _, cx| cx.notify()).detach();
        // Another window may ask for a page.
        cx.observe_global_in::<LastPage>(window, |view, _, cx| {
            view.page = last_page(cx);
            view.read_page(cx);
            cx.notify();
        })
        .detach();
        let view = Self {
            focus,
            page: last_page(cx),
            slider: transparency_slider(cx),
            identity,
            signing: false,
            menu_error: None,
            connections,
            signing_form,
            profiles,
        };
        view.read_page(cx);
        view
    }

    /// Writes the name and the email address, and closes the fields once git has them.
    fn sign(&mut self, cx: &mut Context<Self>) {
        let saved = self.identity.update(cx, |form, cx| form.save(cx));
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |view, cx| {
                view.signing &= !saved;
                cx.notify();
            });
        })
        .detach();
    }

    /// Who signs the commits, or the fields to change it; nothing until git has answered.
    fn identity_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let known = self.identity.read(cx).known()?.clone();
        if self.signing {
            let close = cx.listener(|view, _: &(), _, cx| {
                view.signing = false;
                cx.notify();
            });
            let save = cx.listener(|view, _: &(), _, cx| view.sign(cx));
            let fields = div()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("settings.identity.label")),
                )
                .child(self.identity.clone())
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(form::button(
                            "identity-cancel",
                            t!("command.cancel"),
                            move |window, cx| close(&(), window, cx),
                        ))
                        .child(form::button(
                            "identity-save",
                            t!("settings.identity.save"),
                            move |window, cx| save(&(), window, cx),
                        )),
                );
            return Some(fields.into_any_element());
        }
        let edit = cx.listener(|view, _: &(), window, cx| {
            view.identity.update(cx, |form, cx| form.reset(window, cx));
            view.signing = true;
            cx.notify();
        });
        let shown = match known.is_complete() {
            true => format!("{} <{}>", known.name, known.email),
            false => t!("settings.identity.missing").into_owned(),
        };
        let control = div()
            .id("settings-identity")
            .test_support()
            .aria_label(shown.clone())
            .child(form::button(
                "identity-edit",
                t!("settings.identity.edit"),
                move |window, cx| edit(&(), window, cx),
            ));
        Some(form::row(
            t!("settings.identity.label"),
            Some(shown.into()),
            control,
            cx,
        ))
    }

    /// Adds Fluxio to the menu of the desktop, or takes it away.
    fn menu_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = desktop_menu(cx)?;
        let is_there = menu.is_installed();
        let name = match is_there {
            true => t!("settings.menu.remove"),
            false => t!("settings.menu.add"),
        };
        let change = cx.listener(move |view, _: &(), _, cx| {
            let changed = match is_there {
                true => menu.remove(),
                false => menu.install(),
            };
            view.menu_error = changed.err().map(|error| error.to_string());
            cx.notify();
        });
        let control = form::button("settings-menu", name, move |window, cx| {
            change(&(), window, cx)
        });
        Some(form::row(
            t!("settings.menu.label"),
            note(t!("settings.menu.note")),
            control,
            cx,
        ))
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.set_global(LastPage(page));
        cx.notify();
    }

    /// Reads what the page shows, if it may have changed since the last time.
    fn read_page(&self, cx: &mut Context<Self>) {
        match self.page {
            Page::Logins => self.connections.update(cx, |page, cx| page.refresh(cx)),
            Page::Git => self.signing_form.update(cx, |form, cx| form.refresh(cx)),
            Page::Profiles => self.profiles.update(cx, |page, cx| page.refresh(cx)),
            Page::General | Page::Appearance | Page::Apps => {}
        }
    }

    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (active, hover) = (cx.theme().accent, cx.theme().list_hover);
        let radius = skin(cx).row_radius;
        let entries: Vec<_> = Page::ALL
            .into_iter()
            .enumerate()
            .map(|(i, page)| {
                let selected = page == self.page;
                div()
                    .id(("settings-page", i))
                    .test_support()
                    .aria_label(form::marked(&page.name(), selected))
                    .h(zoomed(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(zoomed(radius))
                    .cursor_pointer()
                    .map(|entry| match selected {
                        true => entry.bg(active).font_weight(FontWeight::MEDIUM),
                        false => entry.hover(move |d| d.bg(hover)),
                    })
                    .on_click(cx.listener(move |view, _, _, cx| view.show(page, cx)))
                    .child(Icon::new(page.icon()).small())
                    .child(page.name())
            })
            .collect();
        div()
            .flex_none()
            .w(zoomed(SIDEBAR))
            .flex()
            .flex_col()
            .children(shell::bare_strip(window, cx))
            .child(
                div()
                    .p(zoomed(skin(cx).gutter.max(8.)))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(entries),
            )
            .into_any_element()
    }

    fn content(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let themes = (self.page == Page::Appearance).then(|| themes(cx));
        let boxes = match self.page {
            Page::General => vec![
                vec![language_row(cx)],
                update_rows(cx),
                // Nothing here outside of an app, as with `cargo run`.
                self.menu_row(cx)
                    .into_iter()
                    .chain(command_row(cx))
                    .collect(),
                vec![setup_row(cx)],
            ],
            Page::Appearance => {
                let mut rows = vec![appearance_row(cx)];
                rows.extend(shell::shows_desktop(cx).then(|| transparency_row(&self.slider, cx)));
                rows.push(hover_row(cx));
                vec![rows]
            }
            Page::Git => vec![
                [git_row(cx)]
                    .into_iter()
                    .chain(self.identity_row(cx))
                    .chain([lfs_row(cx)])
                    .collect(),
                self.signing_form.update(cx, |form, cx| form.rows(cx)),
                vec![
                    auto_fetch_row(cx),
                    prune_row(cx),
                    submodules_row(cx),
                    worktree_row(cx),
                ],
            ],
            Page::Profiles => {
                let identity = self.identity_row(cx).into_iter();
                let of_git = identity.chain([signing_link_row(cx)]).collect();
                return self
                    .profiles
                    .update(cx, |page, cx| page.content(of_git, cx));
            }
            Page::Logins => {
                return self.connections.update(cx, |page, cx| page.content(cx));
            }
            Page::Apps => vec![app_rows(cx), tool_rows(cx)],
        };
        let boxes = boxes
            .into_iter()
            .filter(|rows| !rows.is_empty())
            .map(|rows| form::rows(rows, cx).into_any_element());
        let below = (self.page == Page::Apps).then(|| {
            div()
                .px(zoomed(16.))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.tools.note"))
                .into_any_element()
        });
        themes.into_iter().chain(boxes).chain(below).collect()
    }
}

/// Applies the transparency while the slider moves, and saves it once released.
pub(super) fn transparency_slider<V: 'static>(cx: &mut Context<V>) -> Entity<SliderState> {
    let start = f32::from(transparency(cx));
    let slider = cx.new(|_| {
        SliderState::new()
            .min(0.)
            .max(f32::from(MAX_TRANSPARENCY))
            .step(1.)
            .default_value(start)
    });
    cx.subscribe(&slider, |_, _, event: &SliderEvent, cx| match event {
        SliderEvent::Change(value) => apply_transparency(Some(value.end() as u8), cx),
        SliderEvent::Release(value) => change_transparency(value.end() as u8, cx),
    })
    .detach();
    slider
}

fn change(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    change_settings(&settings_dir(cx), change, cx);
    cx.refresh_windows();
}

fn note(text: std::borrow::Cow<'static, str>) -> Option<SharedString> {
    Some(text.into_owned().into())
}

fn language_row(cx: &App) -> AnyElement {
    let languages = Language::ALL.map(|language| Choice {
        id: ("settings-language", language as usize).into(),
        name: language.native_name().into(),
        selected: current_language() == language,
        off: false,
        choose: Rc::new(|i, _, cx| change_language(Language::ALL[i], cx)),
    });
    let control = form::choices(languages, cx);
    form::row(t!("settings.language.label"), None, control, cx)
}

fn change_updates(mode: UpdateMode, cx: &mut App) {
    change(cx, |settings| settings.updates = mode);
    // What was already found comes too.
    if let (UpdateMode::Automatic, Some(updates)) = (mode, updates(cx)) {
        updates.update(cx, |updates, cx| updates.download(cx));
    }
}

/// What Fluxio does by itself about its next version; nothing in a window that is not told about the
/// versions, as in most tests.
pub(super) fn update_mode_row(cx: &App) -> Option<AnyElement> {
    updates(cx)?;
    let current = Settings::load(&settings_dir(cx)).updates;
    let modes = UpdateMode::ALL.map(|mode| Choice {
        id: ("settings-updates", mode as usize).into(),
        name: match mode {
            UpdateMode::Automatic => t!("settings.updates.automatic"),
            UpdateMode::Tell => t!("settings.updates.tell"),
            UpdateMode::Manual => t!("settings.updates.manual"),
        }
        .into_owned()
        .into(),
        selected: mode == current,
        off: false,
        choose: Rc::new(|i, _, cx| change_updates(UpdateMode::ALL[i], cx)),
    });
    let about = match current {
        UpdateMode::Automatic => t!("settings.updates.automatic_note"),
        UpdateMode::Tell => t!("settings.updates.tell_note"),
        UpdateMode::Manual => t!("settings.updates.manual_note"),
    };
    let control = form::choices(modes, cx);
    Some(form::row(
        t!("settings.updates.label"),
        note(about),
        control,
        cx,
    ))
}

fn update_rows(cx: &App) -> Vec<AnyElement> {
    let (Some(updates), Some(mode)) = (updates(cx), update_mode_row(cx)) else {
        return Vec::new();
    };
    let is_known = matches!(
        updates.read(cx).step(),
        Step::Found(..) | Step::Downloading(..) | Step::Ready(..)
    );
    // The card opens over the tabs: only for a version, the rest is told here.
    let check = match is_known {
        true => form::button(
            "settings-check",
            t!("settings.updates.see"),
            |window, cx| window.dispatch_action(Box::new(CheckForUpdates), cx),
        ),
        false => {
            let updates = updates.clone();
            form::button(
                "settings-check",
                t!("settings.updates.check"),
                move |_, cx| updates.update(cx, |updates, cx| updates.search(cx)),
            )
        }
    };
    let version = update_pill::name_of(updates.read(cx).now());
    vec![
        mode,
        form::row(version, update_pill::last_search(cx), check, cx),
    ]
}

/// Leads from the default profile to where its commits are signed.
fn signing_link_row(cx: &mut Context<SettingsView>) -> AnyElement {
    let show = cx.listener(|view, _: &(), _, cx| view.show(Page::Git, cx));
    let control = form::button(
        "profile-git-signing",
        t!("settings.profiles.git_settings"),
        move |window, cx| show(&(), window, cx),
    );
    form::row(
        t!("settings.signing.label"),
        note(t!("settings.profiles.git_signing_note")),
        control,
        cx,
    )
}

fn setup_row(cx: &App) -> AnyElement {
    let control = form::button("settings-setup", t!("settings.setup.show"), |_, cx| {
        setup::show_setup_again(cx)
    });
    form::row(
        t!("settings.setup.label"),
        note(t!("settings.setup.note")),
        control,
        cx,
    )
}

pub(super) fn appearance_row(cx: &App) -> AnyElement {
    let appearances = Appearance::ALL.map(|appearance| Choice {
        id: ("settings-appearance", appearance as usize).into(),
        name: t!(format!("settings.appearance.{}", appearance.code()))
            .into_owned()
            .into(),
        selected: current_appearance(cx) == appearance,
        off: false,
        choose: Rc::new(|i, _, cx| change_appearance(Appearance::ALL[i], cx)),
    });
    let control = form::choices(appearances, cx);
    form::row(t!("settings.appearance.label"), None, control, cx)
}

pub(super) fn transparency_row(slider: &Entity<SliderState>, cx: &App) -> AnyElement {
    let percent = format!("{} %", transparency(cx));
    let control = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .id("settings-transparency")
                .test_support()
                .w(zoomed(SLIDER))
                .child(Slider::new(slider).accessibility_label(t!("settings.transparency.label"))),
        )
        .child(
            div()
                .id("settings-transparency-value")
                .test_support()
                .aria_label(percent.clone())
                .w(zoomed(40.))
                .text_right()
                .child(percent),
        );
    form::row(
        t!("settings.transparency.label"),
        note(t!("settings.transparency.note")),
        control,
        cx,
    )
}

/// Key of the entry asking for a program that is not listed.
const OTHER: &str = "";

fn other() -> Entry {
    Entry {
        key: OTHER.into(),
        name: t!("settings.apps.other").into_owned().into(),
    }
}

fn bundled_name(version: &str) -> SharedString {
    let name = t!("settings.git.bundled", version = version);
    name.into_owned().into()
}

fn git_row(cx: &App) -> AnyElement {
    let known = known_gits(cx);
    let entries = known.programs().unwrap_or_default().iter().map(|program| {
        let path = program.path.display().to_string();
        let name = match is_bundled(&program.path) {
            true => bundled_name(&program.version),
            false => format!("{} — {path}", program.version).into(),
        };
        Entry {
            name,
            key: path.into(),
        }
    });
    let current = current_git(cx);
    let shown: SharedString = match &current {
        Some(git) if is_bundled(&git.path) => bundled_name(&git.version),
        Some(git) => git.version.clone().into(),
        None if known.programs().is_none() => t!("setup.searching").into_owned().into(),
        None => t!("settings.git.none").into_owned().into(),
    };
    let control = form::select(
        "settings-git",
        shown,
        entries.chain([other()]).collect(),
        |path, cx| match path {
            OTHER => pick_git(cx),
            path => change_git(path.as_ref(), cx),
        },
    );
    let place = current.map(|git| match is_bundled(&git.path) {
        true => t!("settings.git.bundled_note").into_owned().into(),
        false => git.path.display().to_string().into(),
    });
    form::row(t!("settings.git.label"), place, control, cx)
}

fn lfs_row(cx: &App) -> AnyElement {
    let known = known_gits(cx);
    let shown: SharedString = match known.lfs() {
        Some(lfs) if lfs.is_bundled => bundled_name(&lfs.version),
        Some(lfs) => lfs.version.clone().into(),
        None if known.programs().is_none() => t!("setup.searching").into_owned().into(),
        None => t!("settings.lfs.none").into_owned().into(),
    };
    let note = match known.lfs() {
        Some(_) => t!("settings.lfs.note"),
        None => t!("settings.lfs.none_note"),
    };
    let shown = div()
        .id("settings-lfs")
        .test_support()
        .aria_label(shown.clone())
        .text_color(cx.theme().muted_foreground)
        .child(shown);
    let note = Some(note.into_owned().into());
    form::row(t!("settings.lfs.label"), note, shown, cx)
}

fn auto_fetch_row(cx: &App) -> AnyElement {
    let current = Settings::load(&settings_dir(cx)).auto_fetch;
    let choose = |i: usize, _: &mut Window, cx: &mut App| {
        auto_fetch::change_auto_fetch(AutoFetch::ALL[i], cx)
    };
    let control = auto_fetch::choices(current, Rc::new(choose), cx);
    let about = note(t!("auto_fetch.note"));
    form::row(t!("auto_fetch.label"), about, control, cx)
}

fn prune_row(cx: &App) -> AnyElement {
    let on = !Settings::load(&settings_dir(cx)).keeps_gone_branches;
    let control = form::switch("settings-prune", on, |on, _, cx| {
        change(cx, |settings| settings.keeps_gone_branches = !on)
    });
    let about = note(t!("settings.prune.note"));
    form::row(t!("settings.prune.label"), about, control, cx)
}

fn submodules_row(cx: &App) -> AnyElement {
    let on = Settings::load(&settings_dir(cx)).update_submodules_automatically;
    let control = form::switch("settings-submodules", on, |on, _, cx| {
        change(cx, |settings| settings.update_submodules_automatically = on)
    });
    form::row(
        t!("settings.submodules.label"),
        note(t!("settings.submodules.note")),
        control,
        cx,
    )
}

fn hover_row(cx: &App) -> AnyElement {
    let on = !Settings::load(&settings_dir(cx)).hover_dims_nothing;
    let control = form::switch("settings-hover", on, |on, _, cx| {
        change(cx, |settings| settings.hover_dims_nothing = !on)
    });
    form::row(
        t!("settings.hover.label"),
        note(t!("settings.hover.note")),
        control,
        cx,
    )
}

fn worktree_row(cx: &App) -> AnyElement {
    let on = !Settings::load(&settings_dir(cx)).worktrees_stay_closed;
    let control = form::switch("settings-worktree", on, |on, _, cx| {
        change(cx, |settings| settings.worktrees_stay_closed = !on)
    });
    form::row(
        t!("settings.worktree.label"),
        note(t!("settings.worktree.note")),
        control,
        cx,
    )
}

pub(super) fn app_row(
    kind: AppKind,
    id: &'static str,
    title: SharedString,
    note: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let current = current_app(kind, cx).map(|app| app.name);
    let current = current.unwrap_or_else(|| t!("settings.apps.none").into_owned());
    let entries = app_choices(kind, cx).into_iter().map(|app| Entry {
        key: app.key.into(),
        name: app.name.into(),
    });
    let entries = entries.chain([other()]).collect();
    let control = form::select(id, current, entries, move |key, cx| match key {
        OTHER => pick_app(kind, cx),
        key => change_app(kind, key, cx),
    });
    form::row(title, note, control, cx)
}

fn edits_files_row(cx: &App) -> AnyElement {
    let on = Settings::load(&settings_dir(cx)).edits_files;
    let control = form::switch("settings-edit", on, |on, _, cx| {
        set_edits_files(on, cx);
        change(cx, |settings| settings.edits_files = on)
    });
    form::row(
        t!("settings.edit.label"),
        note(t!("settings.edit.note")),
        control,
        cx,
    )
}

fn app_rows(cx: &App) -> Vec<AnyElement> {
    let editor = t!("settings.apps.editor").into_owned().into();
    let terminal = t!("settings.apps.terminal").into_owned().into();
    vec![
        edits_files_row(cx),
        app_row(AppKind::Editor, "settings-editor", editor, None, cx),
        app_row(AppKind::Terminal, "settings-terminal", terminal, None, cx),
    ]
}

fn tool_row(
    kind: ToolKind,
    id: &'static str,
    title: SharedString,
    about: std::borrow::Cow<'static, str>,
    cx: &App,
) -> AnyElement {
    let none = SharedString::from(t!("settings.tools.none").into_owned());
    let current = current_tool(kind, cx).map(|tool| tool_name(&tool).into());
    let tools = tool_choices(kind, cx).into_iter().map(|tool| Entry {
        name: tool_name(&tool).into(),
        key: tool.key.into(),
    });
    let nothing = Entry {
        key: SharedString::default(),
        name: none.clone(),
    };
    let entries = tools.chain([nothing]).collect();
    let control = form::select(id, current.unwrap_or(none), entries, move |key, cx| {
        change_tool(kind, key, cx)
    });
    form::row(title, note(about), control, cx)
}

fn tool_rows(cx: &App) -> Vec<AnyElement> {
    let diff = t!("settings.tools.diff").into_owned().into();
    let merge = t!("settings.tools.merge").into_owned().into();
    let (diffs, merges) = (
        t!("settings.tools.diff_note"),
        t!("settings.tools.merge_note"),
    );
    vec![
        tool_row(ToolKind::Diff, "settings-diff-tool", diff, diffs, cx),
        tool_row(ToolKind::Merge, "settings-merge-tool", merge, merges, cx),
    ]
}

fn command_row(cx: &App) -> Option<AnyElement> {
    let name = match command_line(cx)?.installed() {
        Installed::ThisApp => t!("settings.command.remove"),
        _ => t!("settings.command.install"),
    };
    let control = form::button("settings-command", name, |_, cx| open_command(cx));
    Some(form::row(
        t!("settings.command.label"),
        note(t!("settings.command.note")),
        control,
        cx,
    ))
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&t!("settings.title"));
        let look = skin(cx);
        let known = known_gits(cx);
        let refused = (self.page == Page::Git)
            .then(|| setup::refused(&known, cx).map(IntoElement::into_any_element))
            .flatten();
        let menu_error = self.menu_error.clone();
        let menu_error = menu_error
            .filter(|_| self.page == Page::General)
            .map(|error| failure_line("settings-menu-failed", error, cx));
        let sidebar = self.sidebar(window, cx);
        let overlay = self
            .connections
            .update(cx, |page, cx| page.overlay(window, cx));
        div()
            .id("settings-window")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &CloseTab, window, _| window.remove_window())
            .flex()
            .bg(shell::color(cx))
            .text_color(cx.theme().foreground)
            .text_size(zoomed(look.text))
            .child(sidebar)
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_w_0()
                    .my(zoomed(look.gutter))
                    .mr(zoomed(look.gutter))
                    .p_6()
                    .overflow_y_scroll()
                    .rounded(zoomed(look.pane_radius))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.page.name()),
                    )
                    .children(shell::unsaved_settings(cx))
                    .children(self.content(cx))
                    .children(refused)
                    .children(menu_error),
            )
            .children(overlay)
    }
}
