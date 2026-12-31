mod common;

use std::path::Path;

use common::{SYSTEMS, as_if_on, menu_items, open_demo};
use fluxio_app::host::desktop_menu::DesktopMenu;
use fluxio_app::settings::{Settings, SkinName};
use fluxio_app::ui::actions::{install_menus, register_app_actions};
use fluxio_app::ui::settings_window::open_settings;
use fluxio_app::ui::theme::{apply_transparency, frame_opacity, skin, transparency};
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, MouseButton, OperatingSystem, TestAppContext, point, px,
};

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
    press(cx, handle, "secondary-,");
    assert_eq!(window_count(cx), 2);
    press(cx, handle, "secondary-,");
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_asked_for_twice_at_once_open_one_window(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, _view) = open_demo(cx);
    cx.update(|cx| {
        open_settings(cx);
        open_settings(cx);
    });
    cx.run_until_parked();
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_command_inside_settings_keeps_one_window(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    press(cx, handle, "secondary-,");
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    press(cx, settings, "secondary-,");
    assert_eq!(window_count(cx), 2);
}

#[gpui_kit::test]
fn settings_window_closes_with_cmd_w(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    press(cx, handle, "secondary-,");
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    press(cx, settings, "secondary-w");
    assert_eq!(window_count(cx), 1);
    press(cx, handle, "secondary-,");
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
    let demo = fluxio_testkit::real_path(&common::make_demo(dir.path()));
    let settings_dir = dir.path().join("settings");
    let global_dir = fluxio_app::settings::SettingsDir(settings_dir.clone());
    cx.update(|cx| {
        common::set_up(cx);
        fluxio_app::ui::theme::apply_dark(cx);
        cx.set_global(global_dir);
        fluxio_app::ui::actions::bind_keys(cx);
        register_app_actions(cx);
        fluxio_app::ui::settings_window::open_settings(cx);
    });
    cx.run_until_parked();
    let settings = cx.update(|cx| cx.windows())[0];
    press(cx, settings, "secondary-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![demo.clone()]));
    cx.run_until_parked();
    assert_eq!(window_count(cx), 2);
    assert_eq!(
        fluxio_app::settings::Settings::load(&settings_dir).recent,
        vec![demo]
    );
}

/// Opens the settings beside the window `main`.
fn settings_of(cx: &mut TestAppContext, main: AnyWindowHandle) -> AnyWindowHandle {
    cx.update(open_settings);
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    windows.into_iter().find(|window| *window != main).unwrap()
}

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn label(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Option<String> {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let element = window.try_find(id)?;
        Some(element.label().unwrap_or_default().to_owned())
    })
    .unwrap()
}

fn saved(dir: &Path) -> Settings {
    Settings::load(&dir.join("settings"))
}

#[gpui_kit::test]
fn settings_are_sorted_and_open_on_the_page_seen_last(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    let settings = settings_of(cx, handle);
    let page = |i: usize| ("settings-page", i);
    assert_eq!(label(cx, settings, page(0)).as_deref(), Some("General ✓"));
    assert!(label(cx, settings, ("settings-language", 0usize)).is_some());
    assert_eq!(label(cx, settings, "settings-git"), None);

    click(cx, settings, page(2));
    assert_eq!(label(cx, settings, page(2)).as_deref(), Some("Git ✓"));
    assert!(label(cx, settings, "settings-git").is_some());
    assert_eq!(label(cx, settings, ("settings-language", 0usize)), None);

    cx.update_window(settings, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let settings = settings_of(cx, handle);
    assert!(label(cx, settings, "settings-git").is_some());
}

#[gpui_kit::test]
fn the_choices_about_git_are_saved(cx: &mut TestAppContext) {
    let (dir, _demo, handle, _view) = open_demo(cx);
    let settings = settings_of(cx, handle);
    click(cx, settings, ("settings-page", 2usize));
    let submodules = label(cx, settings, "settings-submodules");
    assert_eq!(submodules.as_deref(), Some("off"));
    let worktree = label(cx, settings, "settings-worktree");
    assert_eq!(worktree.as_deref(), Some("on"));

    let prune = label(cx, settings, "settings-prune");
    assert_eq!(prune.as_deref(), Some("on"));
    click(cx, settings, "settings-prune");
    click(cx, settings, "settings-submodules");
    click(cx, settings, "settings-worktree");
    let off = label(cx, settings, ("auto-fetch", 0usize));
    assert_eq!(off.as_deref(), Some("Off ✓"));
    click(cx, settings, ("auto-fetch", 4usize));
    let kept = saved(dir.path());
    assert_eq!(kept.auto_fetch.minutes(), Some(60));
    assert!(kept.auto_fetch_told);
    assert!(kept.keeps_gone_branches);
    assert!(kept.update_submodules_automatically);
    assert!(kept.worktrees_stay_closed);
    let submodules = label(cx, settings, "settings-submodules");
    assert_eq!(submodules.as_deref(), Some("on"));
}

#[gpui_kit::test]
fn the_transparency_follows_the_slider_and_is_saved_once_released(cx: &mut TestAppContext) {
    as_if_on(cx, OperatingSystem::Mac);
    let (dir, _demo, handle, _view) = open_demo(cx);
    let settings = settings_of(cx, handle);
    click(cx, settings, ("settings-page", 1usize));
    let value = |cx: &mut TestAppContext| label(cx, settings, "settings-transparency-value");
    assert_eq!(value(cx).as_deref(), Some("28 %"));

    // Pressed near the right end, then dragged past the left one.
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        let track = window.find("settings-transparency").bounds();
        let right = point(track.right() - px(1.), track.center().y);
        window.pointer_move(right, None, cx);
        window.pointer_down(right, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(value(cx).as_deref(), Some("35 %"));
    assert_eq!(saved(dir.path()).transparency, None, "still held");
    cx.update_window(settings, |_, window, cx| {
        let track = window.find("settings-transparency").bounds();
        let right = point(track.right() - px(1.), track.center().y);
        window.pointer_up(right, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(saved(dir.path()).transparency, Some(35));
}

#[gpui_kit::test]
fn the_transparency_is_offered_only_where_the_desktop_shows(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        let (_dir, _demo, handle, _view) = open_demo(cx);
        let settings = settings_of(cx, handle);
        click(cx, settings, ("settings-page", 1usize));
        assert!(label(cx, settings, ("settings-appearance", 0usize)).is_some());
        let transparency = label(cx, settings, "settings-transparency");
        assert_eq!(transparency.is_some(), os == OperatingSystem::Mac, "{os:?}");
        for window in [settings, handle] {
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_transparency_out_of_bounds_is_brought_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        assert_eq!(transparency(cx), 28);
        apply_transparency(Some(90), cx);
        assert_eq!(transparency(cx), 35);
        apply_transparency(Some(0), cx);
        assert_eq!(frame_opacity(cx), 1.0);
        apply_transparency(None, cx);
        assert_eq!(transparency(cx), 28);
    });
}

#[gpui_kit::test]
fn a_theme_is_chosen_by_its_picture(cx: &mut TestAppContext) {
    as_if_on(cx, OperatingSystem::Mac);
    let (dir, _demo, handle, _view) = open_demo(cx);
    let settings = settings_of(cx, handle);
    click(cx, settings, ("settings-page", 1usize));
    let theme = |name: SkinName| ("theme", name as usize);
    for name in SkinName::ALL {
        click(cx, settings, theme(name));
        assert_eq!(saved(dir.path()).theme, name);
        cx.update(|cx| assert_eq!(skin(cx), name.skin()));
        for other in SkinName::ALL {
            let mark = if other == name { " ✓" } else { "" };
            let expected = format!("{}{mark}", other.skin().name);
            assert_eq!(label(cx, settings, theme(other)), Some(expected));
        }
        // The desktop only shows through a translucent theme.
        let transparency = label(cx, settings, "settings-transparency");
        assert_eq!(transparency.is_some(), name.skin().is_translucent());
    }
}

#[gpui_kit::test]
fn an_app_image_enters_the_menu_of_the_desktop_and_leaves_it(cx: &mut TestAppContext) {
    let (dir, _demo, main, _view) = open_demo(cx);
    let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), &dir.path().join("data"));
    cx.update(|cx| cx.set_global(menu.clone()));
    let settings = settings_of(cx, main);
    for (name, is_there) in [("Add", true), ("Remove", false), ("Add", true)] {
        assert_eq!(label(cx, settings, "settings-menu").as_deref(), Some(name));
        click(cx, settings, "settings-menu");
        assert_eq!(menu.is_installed(), is_there);
    }
}

#[gpui_kit::test]
fn a_menu_that_cannot_change_says_why(cx: &mut TestAppContext) {
    let (dir, _demo, main, _view) = open_demo(cx);
    let data = dir.path().join("data");
    // A file has the place of the folder.
    std::fs::write(&data, "").unwrap();
    let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), &data);
    cx.update(|cx| cx.set_global(menu.clone()));
    let settings = settings_of(cx, main);
    let reason = |cx: &mut TestAppContext| label(cx, settings, "settings-menu-failed");
    assert_eq!(reason(cx), None);
    click(cx, settings, "settings-menu");
    assert!(reason(cx).is_some_and(|reason| !reason.is_empty()));
    // It is about this page only.
    click(cx, settings, ("settings-page", 1usize));
    assert_eq!(reason(cx), None);
    click(cx, settings, ("settings-page", 0usize));
    std::fs::remove_file(&data).unwrap();
    click(cx, settings, "settings-menu");
    assert_eq!(reason(cx), None);
    assert!(menu.is_installed());
}

#[gpui_kit::test]
fn a_fluxio_that_is_not_an_app_image_says_nothing_of_the_menu(cx: &mut TestAppContext) {
    let (_dir, _demo, main, _view) = open_demo(cx);
    let settings = settings_of(cx, main);
    assert!(label(cx, settings, "settings-setup").is_some());
    for id in ["settings-menu", "settings-command"] {
        assert_eq!(label(cx, settings, id), None);
    }
}
