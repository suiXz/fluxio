mod common;

use std::path::Path;

use common::{SYSTEMS, as_if_on, open_demo};
use fluxio_app::settings::{Appearance, Settings};
use fluxio_app::ui::actions::register_app_actions;
use fluxio_app::ui::theme::{change_appearance, code_font, has_usual_font};
use gpui_kit::component::ActiveTheme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, OperatingSystem, TestAppContext};

fn is_dark(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.theme().is_dark())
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
    cx.update_window(handle, |_, window, cx| window.press("secondary-,", cx))
        .unwrap();
    cx.run_until_parked();
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");
    click(cx, settings, ("settings-page", 1usize));
    click(
        cx,
        settings,
        ("settings-appearance", Appearance::Light as usize),
    );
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

#[gpui_kit::test]
fn code_has_a_font_that_the_system_owns(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for os in SYSTEMS {
        as_if_on(cx, os);
        // Elsewhere than on a Mac, a font with letters of changing width would take its place.
        let on_mac = cx.read(|cx| code_font(cx) == "Monaco");
        assert_eq!(on_mac, os == OperatingSystem::Mac, "{os:?}");
    }
}

#[test]
fn a_linux_without_the_usual_fonts_is_noticed() {
    let has_usual = |fonts: &[&str]| {
        let fonts: Vec<String> = fonts.iter().map(|font| font.to_string()).collect();
        has_usual_font(&fonts)
    };
    assert!(has_usual(&["Liberation Mono", "Noto Sans"]));
    assert!(!has_usual(&["Liberation Mono", "Liberation Sans"]));
    assert!(!has_usual(&[]));
}

#[test]
fn no_view_names_a_font() {
    let views = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    let files = std::fs::read_dir(views).unwrap();
    let files = files.map(|entry| entry.unwrap().path());
    for path in files.filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(".font_family(\""), "{path:?}");
    }
}
