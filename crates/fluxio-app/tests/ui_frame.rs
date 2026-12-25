mod common;

use std::path::Path;
use std::time::Duration;

use common::{SYSTEMS, as_if_on, git, make_demo, open_test_window, resize, without_title_bar};
use fluxio_app::settings::Settings;
use fluxio_app::ui::actions::{bind_keys, install_menus};
use fluxio_app::ui::settings_window::open_settings;
use fluxio_app::ui::shell::{first_bounds, window_options};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::base::test_support::texts;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, OperatingSystem, TestAppContext,
    WindowBounds, px, size,
};

/// The systems without a bar for the menus.
const WITHOUT_BAR: [OperatingSystem; 2] = [OperatingSystem::Linux, OperatingSystem::Windows];

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// The window of the app on this system, with nothing open.
fn launch(cx: &mut TestAppContext, os: OperatingSystem) -> Fixture {
    as_if_on(cx, os);
    let dir = tempfile::tempdir().unwrap();
    cx.update(bind_keys);
    cx.update(install_menus);
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    Fixture {
        dir,
        handle,
        workspace,
    }
}

/// The same window on the demo repository.
fn launch_on_demo(cx: &mut TestAppContext, os: OperatingSystem) -> Fixture {
    let fixture = launch(cx, os);
    let demo = make_demo(fixture.dir.path());
    fixture.open(cx, &demo);
    fixture
}

impl Fixture {
    fn open(&self, cx: &mut TestAppContext, repo: &Path) {
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| workspace.open_recent(repo, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &[&str]) {
        for key in keys {
            cx.update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                window.press(key, cx);
            })
            .unwrap();
            cx.run_until_parked();
            // A pause between two keys, so that each selected commit is read.
            cx.executor().advance_clock(Duration::from_millis(200));
            cx.run_until_parked();
        }
    }

    /// Moves the pointer over an entry of the menus, then clicks there if asked.
    fn point_at(&self, cx: &mut TestAppContext, entry: &str, and_click: bool) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            if and_click {
                window.pointer_down(centre, MouseButton::Left, cx);
                window.pointer_up(centre, MouseButton::Left, cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn is_menu_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label("Quit Fluxio").is_some()
        })
        .unwrap()
    }

    fn is_enabled(&self, cx: &mut TestAppContext, entry: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find_by_label(entry).disabled() != Some(true)
        })
        .unwrap()
    }

    /// Message of the selected commit.
    fn selected(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let message = window.try_find("detail-message")?;
            message.label().map(str::to_owned)
        })
        .unwrap()
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
    }
}

#[gpui_kit::test]
fn one_button_holds_the_menus_where_the_system_has_no_bar(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        let fixture = launch_on_demo(cx, os);
        let has_button = os != OperatingSystem::Mac;
        assert_eq!(fixture.shows(cx, "app-menu"), has_button, "{os:?}");
        fixture.press(cx, &["f10"]);
        assert_eq!(fixture.is_menu_open(cx), has_button, "{os:?}");
    }
}

#[gpui_kit::test]
fn an_entry_of_a_menu_is_chosen_with_the_mouse(cx: &mut TestAppContext) {
    for os in WITHOUT_BAR {
        let fixture = launch_on_demo(cx, os);
        assert!(!fixture.settings().columns.author);
        fixture.click(cx, "app-menu");
        fixture.point_at(cx, "View", false);
        fixture.point_at(cx, "Author Column", true);
        assert!(fixture.settings().columns.author, "{os:?}");
        assert!(!fixture.is_menu_open(cx), "{os:?}");
    }
}

#[gpui_kit::test]
fn an_entry_of_a_menu_acts_on_the_repository_with_the_keyboard(cx: &mut TestAppContext) {
    for os in WITHOUT_BAR {
        let fixture = launch_on_demo(cx, os);
        // File, View, Repository: the entry without anything to undo is passed over.
        fixture.press(cx, &["f10", "down", "down", "down", "right"]);
        fixture.press(cx, &["down", "enter"]);
        assert!(fixture.shows(cx, "reflog-close"), "{os:?}");
    }
}

#[gpui_kit::test]
fn the_menus_close_and_give_the_keyboard_back(cx: &mut TestAppContext) {
    for os in WITHOUT_BAR {
        let fixture = launch_on_demo(cx, os);
        for close in ["escape", "f10", "the button"] {
            fixture.click(cx, "app-menu");
            assert!(fixture.is_menu_open(cx), "{os:?} {close}");
            match close {
                "the button" => fixture.click(cx, "app-menu"),
                key => fixture.press(cx, &[key]),
            }
            assert!(!fixture.is_menu_open(cx), "{os:?} {close}");
            let before = fixture.selected(cx);
            fixture.press(cx, &["down"]);
            assert_ne!(fixture.selected(cx), before, "{os:?} {close}");
        }
    }
}

#[gpui_kit::test]
fn an_entry_with_nothing_to_act_on_is_grey(cx: &mut TestAppContext) {
    for os in WITHOUT_BAR {
        let fixture = launch(cx, os);
        fixture.click(cx, "app-menu");
        fixture.point_at(cx, "Repository", false);
        assert!(!fixture.is_enabled(cx, "Reflog"), "{os:?}");
        fixture.point_at(cx, "File", false);
        assert!(fixture.is_enabled(cx, "New Tab"), "{os:?}");
    }
}

/// Fluxio writes them its own way, as in the rest of the app: the kit would add them as it spells them.
#[gpui_kit::test]
fn the_keys_of_an_entry_are_not_written_twice(cx: &mut TestAppContext) {
    for os in WITHOUT_BAR {
        let fixture = launch(cx, os);
        fixture.click(cx, "app-menu");
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let written_by_the_kit = texts(window);
            let written_by_the_kit = written_by_the_kit.iter().map(|text| text.text());
            assert_eq!(written_by_the_kit.collect::<Vec<_>>(), [""; 0], "{os:?}");
        })
        .unwrap();
    }
}

/// The desktops of Linux put the windows of an application together, under its icon.
#[gpui_kit::test]
fn a_window_tells_which_application_it_is_of(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        let options = cx.update(|cx| window_options("Settings", cx));
        assert_eq!(options.app_id.as_deref(), Some("io.github.suixz.fluxio"));
        let icon = options.icon.map(|icon| icon.dimensions());
        let is_linux = os == OperatingSystem::Linux;
        assert_eq!(icon, is_linux.then_some((256, 256)), "{os:?}");
    }
}

#[gpui_kit::test]
fn a_window_shows_its_title_where_the_system_does_not(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        let main = launch(cx, os).handle;
        cx.update(open_settings);
        cx.run_until_parked();
        let windows = cx.update(|cx| cx.windows());
        let settings = windows.into_iter().find(|window| *window != main).unwrap();
        let title = |cx: &mut TestAppContext| {
            cx.update_window(settings, |_, window, cx| {
                window.render_frame(cx);
                let title = window.try_find("window-title")?;
                title.label().map(str::to_owned)
            })
            .unwrap()
        };
        let drawn = title(cx);
        without_title_bar(cx, settings);
        let drawn_alone = title(cx);
        let expected = Some("Settings".to_owned());
        match os {
            OperatingSystem::Mac => assert_eq!((drawn, drawn_alone), (None, None)),
            OperatingSystem::Linux => assert_eq!((drawn, drawn_alone), (None, expected)),
            _ => assert_eq!(drawn, expected),
        }
        for window in [settings, main] {
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn many_tabs_stay_in_the_window_beside_its_buttons(cx: &mut TestAppContext) {
    const WIDTH: f32 = 900.0;
    let host = cx.update(|cx| cx.platform_info().os);
    for os in SYSTEMS {
        let fixture = launch(cx, os);
        for i in 0..8 {
            let repo = fixture.dir.path().join(format!("a-rather-long-name-{i}"));
            std::fs::create_dir(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            fixture.open(cx, &repo);
        }
        without_title_bar(cx, fixture.handle);
        resize(cx, fixture.handle, WIDTH, 700.);
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let tabs = window.find("tab-bar").bounds();
            let left = match os {
                // The buttons of the system.
                OperatingSystem::Mac => px(84.),
                _ => window.find("app-menu").bounds().right(),
            };
            // These buttons are the ones of the computer that runs the test: a Mac has its own.
            let (right, last) = match host {
                OperatingSystem::Mac => (px(WIDTH), px(WIDTH)),
                _ => (
                    window.find("minimize").bounds().left(),
                    window.find("close").bounds().right(),
                ),
            };
            assert!(tabs.left() >= left, "{os:?} {tabs:?} {left:?}");
            assert!(tabs.right() <= right, "{os:?} {tabs:?} {right:?}");
            assert!(last <= px(WIDTH), "{os:?} {last:?}");
        })
        .unwrap();
    }
}

/// On Windows, the system does it: the button is only drawn.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn the_close_button_closes_the_window(cx: &mut TestAppContext) {
    let fixture = launch(cx, OperatingSystem::Linux);
    without_title_bar(cx, fixture.handle);
    fixture.click(cx, "close");
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn the_first_window_fits_in_the_screen(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        let screen = cx.update(|cx| cx.primary_display().unwrap().visible_bounds());
        let bounds = cx.update(|cx| first_bounds(cx));
        // macOS brings a window back inside its screen by itself.
        let Some(WindowBounds::Windowed(bounds)) = bounds else {
            assert_eq!(os, OperatingSystem::Mac);
            continue;
        };
        assert_eq!(bounds.center(), screen.center(), "{os:?}");
        let most = size(screen.size.width * 0.9, screen.size.height * 0.9);
        assert!(bounds.size.width <= most.width && bounds.size.height <= most.height);
    }
}
