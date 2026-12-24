mod common;

use common::{menu_items, open_demo};
use fluxio_app::ui::actions::{install_menus, register_app_actions};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};

fn window_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| cx.windows().len())
}

fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, keys: &str) {
    cx.update_window(handle, |_, window, cx| window.press(keys, cx))
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_command_opens_one_window(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    assert_eq!(window_count(cx), 1);
    press(cx, handle, "cmd-,");
    assert_eq!(window_count(cx), 2);
    press(cx, handle, "cmd-,");
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_command_inside_settings_keeps_one_window(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    press(cx, handle, "cmd-,");
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    press(cx, settings, "cmd-,");
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_window_closes_with_cmd_w(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    press(cx, handle, "cmd-,");
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    press(cx, settings, "cmd-w");
    assert_eq!(window_count(cx), 1);
    press(cx, handle, "cmd-,");
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_menu_entry_exists(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_menus(cx);
        assert!(menu_items(cx, "Fluxio").contains(&"Settings…".to_string()));
    });
}

#[gpui_kit::test]
fn open_repository_works_from_the_settings_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = common::make_demo(dir.path()).canonicalize().unwrap();
    let settings_dir = dir.path().join("settings");
    let global_dir = fluxio_app::settings::SettingsDir(settings_dir.clone());
    cx.update(|cx| {
        gpui_kit::init(cx);
        common::without_git(cx);
        fluxio_app::ui::theme::apply_dark(cx);
        cx.set_global(global_dir);
        fluxio_app::ui::actions::bind_keys(cx);
        register_app_actions(cx);
        fluxio_app::ui::settings_window::open_settings(cx);
    });
    cx.run_until_parked();
    let settings = cx.update(|cx| cx.windows())[0];
    press(cx, settings, "cmd-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![demo.clone()]));
    cx.run_until_parked();
    assert_eq!(window_count(cx), 2);
    assert_eq!(
        fluxio_app::settings::Settings::load(&settings_dir).recent,
        vec![demo]
    );
}
