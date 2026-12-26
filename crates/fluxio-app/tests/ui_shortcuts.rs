mod common;

use std::collections::HashMap;

use common::{SYSTEMS, as_if_on, open_test_window};
use fluxio_app::ui::actions::{CloneRepo, ShowHooks, TakeLeft, TogglePalette, ZoomIn, bind_keys};
use fluxio_app::ui::shortcuts::{written, written_for};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Action, AppContext, OperatingSystem, TestAppContext};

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
        "Ctrl+TAB",
    ];
    let mac = ["⇧⌘O", "⌘P", "⌘=", "⌥⌘←", "⌘↵", "⌥↑", "⌃TAB"];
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
