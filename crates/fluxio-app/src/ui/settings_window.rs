//! The settings window: one at a time, opened with ⌘,.

use gpui_kit::component::setting::{
    SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, FocusHandle, Global, SharedString,
    StyleRefinement, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    size,
};
use rust_i18n::t;

use super::actions::{CloseTab, CloseWindow};
use super::setup;
use super::theme::{change_appearance, current_appearance};
use crate::git_choice::{KnownGits, change_git, current_git, find_gits, known_gits, pick_git};
use crate::i18n::{change_language, current_language};
use crate::open_with::{AppKind, app_choices, change_app, current_app, pick_app};
use crate::settings::{Appearance, Language, Settings as Preferences, settings_dir};

/// The open settings window, if any.
#[derive(Clone, Copy)]
struct SettingsWindow(AnyWindowHandle);

impl Global for SettingsWindow {}

/// Brings the settings window forward on the screen in use, opening it first if needed.
pub fn open_settings(cx: &mut App) {
    let screen = cx.active_display().map(|display| display.id());
    // The handle may be busy (the command came from that window): only its existence counts.
    if let Some(&SettingsWindow(handle)) = cx.try_global::<SettingsWindow>()
        && cx.windows().contains(&handle)
    {
        let stays = handle.update(cx, |_, window, cx| {
            let shown_on = window.display(cx).map(|display| display.id());
            if screen.is_some() && shown_on != screen {
                window.remove_window();
                return false;
            }
            window.activate_window();
            true
        });
        if stays.unwrap_or(true) {
            return;
        }
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("settings.title").into_owned().into()),
            ..Default::default()
        }),
        display_id: screen,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            screen,
            size(px(600.), px(700.)),
            cx,
        ))),
        ..Default::default()
    };
    if let Ok((handle, _)) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| SettingsView::new(window, cx))
    }) {
        cx.set_global(SettingsWindow(handle));
    }
}

/// Content of the settings window.
pub struct SettingsView {
    focus: FocusHandle,
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        find_gits(cx);
        Self { focus }
    }
}

fn language_field() -> SettingField<SharedString> {
    let options = Language::ALL
        .into_iter()
        .map(|language| {
            let code: SharedString = language.code().into();
            (code, language.native_name().into())
        })
        .collect();
    SettingField::dropdown(
        options,
        |_| current_language().code().into(),
        |code, cx| {
            if let Some(language) = Language::from_code(&code) {
                change_language(language, cx);
            }
        },
    )
}

fn appearance_field() -> SettingField<SharedString> {
    let options = Appearance::ALL
        .into_iter()
        .map(|appearance| {
            let code: SharedString = appearance.code().into();
            let name = t!(format!("settings.appearance.{}", appearance.code())).into_owned();
            (code, name.into())
        })
        .collect();
    SettingField::dropdown(
        options,
        |cx| current_appearance(cx).code().into(),
        |code, cx| {
            if let Some(appearance) = Appearance::from_code(&code) {
                change_appearance(appearance, cx);
            }
        },
    )
}

fn submodules_field() -> SettingField<bool> {
    SettingField::checkbox(
        |cx| Preferences::load(&settings_dir(cx)).update_submodules_automatically,
        |checked, cx| {
            let dir = settings_dir(cx);
            let mut settings = Preferences::load(&dir);
            settings.update_submodules_automatically = checked;
            let _ = settings.save(&dir);
        },
    )
}

/// Value of the entry asking for a program that is not listed.
const OTHER_APP: &str = "";

fn git_field(known: &KnownGits) -> SettingField<SharedString> {
    let options = known
        .programs()
        .unwrap_or_default()
        .iter()
        .map(|program| {
            let path = program.path.display().to_string();
            let name = format!("{} — {path}", program.version);
            (path.into(), name.into())
        })
        .chain([(
            OTHER_APP.into(),
            t!("settings.apps.other").into_owned().into(),
        )])
        .collect();
    SettingField::dropdown(
        options,
        |cx| match current_git(cx) {
            Some(git) => git.path.display().to_string().into(),
            None if known_gits(cx).programs().is_none() => t!("setup.searching").into(),
            None => t!("settings.git.none").into(),
        },
        |path, cx| match path.as_ref() {
            OTHER_APP => pick_git(cx),
            path => change_git(path.as_ref(), cx),
        },
    )
}

fn app_field(kind: AppKind, cx: &App) -> SettingField<SharedString> {
    let options = app_choices(kind, cx)
        .into_iter()
        .map(|app| (app.key.into(), app.name.into()))
        .chain([(
            OTHER_APP.into(),
            t!("settings.apps.other").into_owned().into(),
        )])
        .collect();
    SettingField::dropdown(
        options,
        move |cx| current_app(kind, cx).map_or_else(SharedString::default, |app| app.key.into()),
        move |key, cx| match key.as_ref() {
            OTHER_APP => pick_app(kind, cx),
            key => change_app(kind, key, cx),
        },
    )
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&t!("settings.title"));
        let apps = [
            (AppKind::Editor, t!("settings.apps.editor")),
            (AppKind::Terminal, t!("settings.apps.terminal")),
        ]
        .into_iter()
        .filter(|(kind, _)| current_app(*kind, cx).is_some())
        .map(|(kind, label)| SettingItem::new(label, app_field(kind, cx)))
        .collect::<Vec<_>>();
        let apps = (!apps.is_empty()).then(|| {
            SettingGroup::new()
                .title(t!("settings.apps.group"))
                .items(apps)
        });
        let known = known_gits(cx);
        div()
            .id("settings-window")
            .size_full()
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &CloseTab, window, _| window.remove_window())
            .child(
                Settings::new("settings")
                    .sidebar_width(px(160.))
                    // One page needs no search box, and GPUI Kit has it in a few languages only.
                    .header_style(&StyleRefinement::default().hidden())
                    .page(
                        SettingPage::new(t!("settings.general"))
                            .group(
                                SettingGroup::new()
                                    .title(t!("settings.language.group"))
                                    .item(SettingItem::new(
                                        t!("settings.language.label"),
                                        language_field(),
                                    )),
                            )
                            .group(
                                SettingGroup::new()
                                    .title(t!("settings.appearance.group"))
                                    .item(SettingItem::new(
                                        t!("settings.appearance.label"),
                                        appearance_field(),
                                    )),
                            )
                            .group(
                                SettingGroup::new()
                                    .title(t!("settings.git.group"))
                                    .item(SettingItem::new(
                                        t!("settings.git.label"),
                                        git_field(&known),
                                    ))
                                    .item(SettingItem::new(
                                        t!("settings.submodules.label"),
                                        submodules_field(),
                                    )),
                            )
                            .groups(apps),
                    ),
            )
            .children(
                setup::refused(&known, cx)
                    .map(|text| div().absolute().bottom_2().right_4().child(text)),
            )
    }
}
