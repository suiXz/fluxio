mod common;

use common::{menu_items, open_demo};
use fluxio_app::ui::about_window::{bundled_licenses, open_about};
use fluxio_app::ui::actions::{OpenAbout, install_menus, register_app_actions};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};

const REPOSITORY: &str = "https://github.com/suiXz/fluxio";

fn windows(cx: &mut TestAppContext) -> Vec<AnyWindowHandle> {
    cx.update(|cx| cx.windows())
}

fn open(cx: &mut TestAppContext) -> (tempfile::TempDir, AnyWindowHandle) {
    let (dir, _demo, main, _view) = open_demo(cx);
    cx.update(register_app_actions);
    cx.update(|cx| cx.dispatch_action(&OpenAbout));
    cx.run_until_parked();
    let about = windows(cx)
        .into_iter()
        .find(|window| *window != main)
        .expect("about window");
    (dir, about)
}

fn click(cx: &mut TestAppContext, about: AnyWindowHandle, id: &'static str) {
    cx.update_window(about, |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_fluxio_menu_starts_with_about(cx: &mut TestAppContext) {
    cx.update(|cx| {
        install_menus(cx);
        assert_eq!(menu_items(cx, "Fluxio")[0], "About Fluxio");
    });
}

#[gpui_kit::test]
fn there_is_one_about_window_and_cmd_w_closes_it(cx: &mut TestAppContext) {
    let (_dir, about) = open(cx);
    cx.update(open_about);
    assert_eq!(windows(cx).len(), 2);
    cx.update_window(about, |_, window, cx| window.press("secondary-w", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(windows(cx).len(), 1);
}

#[gpui_kit::test]
fn the_window_shows_the_logo(cx: &mut TestAppContext) {
    let (_dir, about) = open(cx);
    cx.update_window(about, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("logo").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_version_is_copied_with_the_system(cx: &mut TestAppContext) {
    let (_dir, about) = open(cx);
    click(cx, about, "about-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let expected = format!(
        "Fluxio {} ({}, {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    assert_eq!(copied, Some(expected));
}

#[gpui_kit::test]
fn the_links_open_in_the_browser(cx: &mut TestAppContext) {
    let (_dir, about) = open(cx);
    for (id, address) in [
        ("about-versions", format!("{REPOSITORY}/releases")),
        ("about-source", REPOSITORY.to_string()),
        ("about-licenses", format!("{REPOSITORY}#license")),
    ] {
        click(cx, about, id);
        assert_eq!(cx.opened_url(), Some(address));
    }
}

#[test]
fn the_licenses_that_come_with_the_program_are_preferred() {
    for (program, licenses) in [
        (
            "Fluxio.app/Contents/MacOS/fluxio",
            "Fluxio.app/Contents/Resources/licenses.txt",
        ),
        ("usr/bin/fluxio", "usr/share/licenses/fluxio/licenses.txt"),
        ("Fluxio/fluxio.exe", "Fluxio/licenses.txt"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let [program, licenses] = [program, licenses].map(|file| dir.path().join(file));
        assert_eq!(bundled_licenses(&program), None);
        std::fs::create_dir_all(licenses.parent().unwrap()).unwrap();
        std::fs::write(&licenses, "MIT").unwrap();
        assert_eq!(bundled_licenses(&program), Some(licenses));
    }
}
