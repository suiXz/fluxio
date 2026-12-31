mod common;

use std::collections::HashMap;
use std::path::PathBuf;

use common::{SYSTEMS, as_if_on, git, open_demo, open_test_window, with_git};
use fluxio_app::settings::Language;
use fluxio_app::ui::actions::{
    CloneRepo, SelectTab, ShowHooks, TakeLeft, TogglePalette, ZoomIn, bind_keys,
};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::shortcut_list::shortcut_columns;
use fluxio_app::ui::shortcuts::{written, written_for};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Action, AnyWindowHandle, AppContext, ElementId, Entity, OperatingSystem, TestAppContext,
};

#[gpui_kit::test]
fn keys_do_one_thing_each_and_leave_those_of_the_system(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        cx.update(bind_keys);
        cx.update(|cx| {
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let mut known: HashMap<String, &dyn Action> = HashMap::new();
            for binding in keymap.bindings() {
                let keys = binding.keystrokes()[0].inner();
                let place = binding.predicate().map(|place| place.to_string());
                let what = format!("{} {}", keys.unparse(os), place.unwrap_or_default());
                let before = known.insert(what.clone(), binding.action());
                let same = before.is_none_or(|before| before.partial_eq(binding.action()));
                assert!(same, "{what} does two things on {os:?}");
                // The Windows key, or Super, belongs to the desktop.
                let command = keys.modifiers.platform;
                assert!(!command || os == OperatingSystem::Mac, "{what} on {os:?}");
            }
            assert!(known.len() > 40, "{} shortcuts", known.len());
        });
    }
}

#[gpui_kit::test]
fn keys_are_written_as_the_system_does(cx: &mut TestAppContext) {
    let shown = SYSTEMS.map(|os| {
        as_if_on(cx, os);
        cx.update(bind_keys);
        cx.update(|cx| {
            let actions: [&dyn Action; 4] = [&CloneRepo, &TogglePalette, &ZoomIn, &TakeLeft];
            let mut shown = actions
                .map(|action| written_for(action, cx).unwrap())
                .to_vec();
            shown.extend(["secondary-enter", "alt-up", "ctrl-tab"].map(|keys| written(keys, cx)));
            assert_eq!(written_for(&ShowHooks, cx), None);
            shown
        })
    });
    let elsewhere = [
        "Ctrl+Shift+O",
        "Ctrl+P",
        "Ctrl+=",
        "Alt+←",
        "Ctrl+↵",
        "Alt+↑",
        "Ctrl+Tab",
    ];
    let mac = ["⇧⌘O", "⌘P", "⌘=", "⌥⌘←", "⌘↵", "⌥↑", "⌃Tab"];
    assert_eq!(shown[0], mac);
    assert_eq!(shown[1], elsewhere);
    assert_eq!(shown[2], elsewhere);
}

#[gpui_kit::test]
fn the_first_screen_gives_the_keys_that_work(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for os in SYSTEMS {
        as_if_on(cx, os);
        cx.update(bind_keys);
        let settings = dir.path().join(format!("{os:?}"));
        let (handle, workspace) = open_test_window(cx, |window, cx| {
            cx.new(|cx| Workspace::new(settings, window, cx))
        });
        let (keys, press, other) = match os {
            OperatingSystem::Mac => ("⇧⌘O", "cmd-p", "ctrl-p"),
            _ => ("Ctrl+Shift+O", "ctrl-p", "cmd-p"),
        };
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let clone = window.find("clone-repo");
            let label = format!("Clone a repository…  {keys}");
            assert_eq!(clone.label(), Some(label.as_str()));
            window.press(other, cx);
            assert!(workspace.read(cx).palette().is_none(), "{other} on {os:?}");
            window.press(press, cx);
            assert!(workspace.read(cx).palette().is_some(), "{press} on {os:?}");
        })
        .unwrap();
    }
}

/// The shortcuts of the application itself, without those of the kit.
fn is_ours(action: &dyn Action) -> bool {
    action.name().starts_with("fluxio::")
}

#[gpui_kit::test]
fn the_list_names_every_shortcut_in_both_languages(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        cx.update(bind_keys);
        for language in Language::ALL {
            rust_i18n::set_locale(language.code());
            cx.update(|cx| {
                let columns = shortcut_columns(cx);
                let groups = columns.iter().flatten();
                let rows: Vec<_> = groups.flat_map(|group| &group.rows).collect();
                assert!(rows.iter().all(|row| !row.name.contains("shortcuts.")));
                let keymap = cx.key_bindings();
                let keymap = keymap.borrow();
                for binding in keymap.bindings().filter(|b| is_ours(b.action())) {
                    // The digits are listed from the first to the last.
                    if binding.action().as_any().is::<SelectTab>() {
                        continue;
                    }
                    let keys = written_for(binding.action(), cx).unwrap();
                    let listed = rows
                        .iter()
                        .any(|row| row.keys.split("  ").any(|k| k == keys));
                    assert!(listed, "{} ({keys}) on {os:?}", binding.action().name());
                }
            });
        }
    }
    rust_i18n::set_locale("en");
}

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    cx.update(bind_keys);
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        let keys = match cx.update(|cx| cx.platform_info().is_mac()) {
            true => keys.replace("main", "cmd"),
            false => keys.replace("main", "ctrl"),
        };
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(&keys, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id)?;
            Some(found.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    /// How many messages have this title.
    fn says(&self, cx: &mut TestAppContext, text: &str) -> usize {
        let titles = (0..5usize).filter_map(|id| self.label(cx, ("notification-title", id)));
        titles.filter(|title| title.contains(text)).count()
    }
}

#[gpui_kit::test]
fn the_keys_do_what_the_buttons_do(cx: &mut TestAppContext) {
    let fixture = open(cx);
    std::fs::write(fixture.demo.join("fresh.txt"), "new\n").unwrap();
    fixture.view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();

    fixture.press(cx, "main-shift-a");
    let staged = git(&fixture.demo, &["diff", "--cached", "--name-only"]);
    assert!(staged.contains("fresh.txt"), "{staged}");

    fixture.press(cx, "main-shift-b");
    let title = fixture.label(cx, "prompt-title");
    assert!(title.is_some());
    // Behind a question they wait.
    fixture.press(cx, "main-shift-s");
    assert_eq!(fixture.label(cx, "prompt-title"), title);
    fixture.press(cx, "escape");

    fixture.press(cx, "main-shift-f");
    assert_eq!(fixture.says(cx, "Fetch"), 1);

    fixture.press(cx, "main-shift-m");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("x", cx);
    })
    .unwrap();
    let typed = fixture
        .view
        .read_with(cx, |view, cx| view.commit_draft(cx).title);
    assert_eq!(typed, "x");
}

#[gpui_kit::test]
fn keys_that_can_do_nothing_say_why_once(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["remote", "remove", "origin"]);
    git(&fixture.demo, &["remote"]);
    fixture.view.update(cx, |view, cx| view.reload(cx));
    cx.run_until_parked();
    fixture.press(cx, "main-shift-f");
    fixture.press(cx, "main-shift-f");
    assert_eq!(fixture.says(cx, "not possible now"), 1);
}

#[gpui_kit::test]
fn the_list_opens_filters_and_closes(cx: &mut TestAppContext) {
    cx.update(bind_keys);
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings");
    let (handle, _workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let main = match cx.update(|cx| cx.platform_info().is_mac()) {
        true => "cmd",
        false => "ctrl",
    };
    let shown = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App, id: &'static str| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    };
    let push = "shortcut-Repository-Push";
    let quit = "shortcut-Everywhere-Quit Fluxio";
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press(&format!("{main}-/"), cx);
        assert!(shown(window, cx, push) && shown(window, cx, quit));
        for key in ["p", "u", "s", "h"] {
            window.press(key, cx);
        }
        assert!(shown(window, cx, push) && !shown(window, cx, quit));
        for _ in 0..4 {
            window.press("backspace", cx);
        }
        for key in ["s", "h", "i", "f", "t", "space", "k"] {
            window.press(key, cx);
        }
        assert!(shown(window, cx, push) && !shown(window, cx, quit));
        window.press("escape", cx);
    })
    .unwrap();
    for is_shown in [false, true, false] {
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            assert_eq!(shown(window, cx, "shortcuts"), is_shown);
            window.press(&format!("{main}-/"), cx);
        })
        .unwrap();
    }
}
