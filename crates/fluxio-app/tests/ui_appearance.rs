mod common;

use common::open_demo;
use fluxio_app::settings::{Appearance, Settings};
use fluxio_app::ui::actions::register_app_actions;
use fluxio_app::ui::theme::change_appearance;
use gpui_kit::component::ActiveTheme;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, MouseButton, TestAppContext};

fn is_dark(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.theme().is_dark())
}

fn click_label(cx: &mut TestAppContext, handle: AnyWindowHandle, label: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label(label).bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn changing_the_appearance_applies_and_saves_it(cx: &mut TestAppContext) {
    let (dir, _demo, _handle, _view) = open_demo(cx);
    assert!(is_dark(cx));
    cx.update(|cx| change_appearance(Appearance::Light, cx));
    assert!(!is_dark(cx));
    let saved = Settings::load(&dir.path().join("settings"));
    assert_eq!(saved.appearance, Appearance::Light);
    cx.update(|cx| change_appearance(Appearance::Dark, cx));
    assert!(is_dark(cx));
}

#[gpui_kit::test]
fn the_settings_window_offers_the_appearance(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(|cx| change_appearance(Appearance::Dark, cx));
    cx.update(register_app_actions);
    cx.update_window(handle, |_, window, cx| window.press("cmd-,", cx))
        .unwrap();
    cx.run_until_parked();
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    click_label(cx, settings, "Theme: Dark");
    click_label(cx, settings, "Light");
    assert!(!is_dark(cx));
}

#[gpui_kit::test]
fn an_open_diff_is_recolored_when_the_theme_changes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.open_diff("NOTES.md".into(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).diff_is_dark(), Some(true)));
    cx.update(|cx| change_appearance(Appearance::Light, cx));
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).diff_is_dark(), Some(false)));
}
