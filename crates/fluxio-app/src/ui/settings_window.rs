//! The settings window: one at a time, opened with ⌘,.

use gpui_kit::component::setting::{
    SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, FocusHandle, Global, SharedString,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{CloseTab, CloseWindow};
use super::theme::{CurrentAppearance, change_appearance};
use crate::i18n::{change_language, current_language};
use crate::open_with::{AppKind, app_choices, change_app, current_app, pick_app};
use crate::settings::{Appearance, Language};

/// The open settings window, if any.
#[derive(Clone, Copy)]
struct SettingsWindow(AnyWindowHandle);

impl Global for SettingsWindow {}

/// Brings the settings window forward, opening it first if needed.
pub fn open_settings(cx: &mut App) {
    // The handle may be busy (the command came from that window): only its existence counts.
    if let Some(&SettingsWindow(handle)) = cx.try_global::<SettingsWindow>()
        && cx.windows().contains(&handle)
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("settings.title").into_owned().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(600.), px(580.)),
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
        |cx| {
            cx.try_global::<CurrentAppearance>()
                .map_or(Appearance::default(), |current| current.0)
                .code()
                .into()
        },
        |code, cx| {
            if let Some(appearance) = Appearance::from_code(&code) {
                change_appearance(appearance, cx);
            }
        },
    )
}

/// Value of the entry asking for an application that is not listed.
const OTHER_APP: &str = "";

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
        div()
            .id("settings-window")
            .size_full()
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &CloseTab, window, _| window.remove_window())
            .child(
                Settings::new("settings").sidebar_width(px(160.)).page(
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
                        .groups(apps),
                ),
            )
    }
}
