mod common;

use std::path::PathBuf;

use common::{as_if_on, open_demo, resize, wait_for, with_plain_shell};
use fluxio_app::settings::Settings;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::terminal_view::TerminalView;
use fluxio_terminal::Screen;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, ClipboardItem, ElementId, Entity, OperatingSystem,
    ScrollDelta, TestAppContext, point, px,
};

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

const SLEEP: &str = if cfg!(windows) {
    "ping -n 30 127.0.0.1"
} else {
    "sleep 30"
};

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_plain_shell);
    Fixture {
        dir,
        demo,
        handle,
        view,
    }
}

/// Opened by its button, once the shell is ready.
fn open_terminal(cx: &mut TestAppContext) -> Fixture {
    let fixture = open(cx);
    fixture.click(cx, "terminal-toggle");
    fixture.wait_row(cx, "$");
    fixture
}

fn terminal(view: &Entity<RepoView>, cx: &App) -> Option<Entity<TerminalView>> {
    view.read(cx).shown_terminal().cloned()
}

fn screen(view: &Entity<RepoView>, cx: &App) -> Option<Screen> {
    Some(terminal(view, cx)?.read(cx).terminal()?.screen())
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(keys, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn typed(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn run(&self, cx: &mut TestAppContext, line: &str) {
        self.typed(cx, line);
        self.press(cx, "enter");
    }

    fn wait(&self, cx: &mut TestAppContext, is_there: impl Fn(&App) -> bool) {
        wait_for(cx, self.handle, is_there);
    }

    /// Waits for a row of the terminal with only this text.
    fn wait_row(&self, cx: &mut TestAppContext, row: &str) {
        self.wait(cx, |cx| {
            let screen = screen(&self.view, cx);
            screen.is_some_and(|screen| screen.text().iter().any(|text| text == row))
        });
    }

    fn there(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(ElementId::from(id)).is_some()
        })
        .unwrap()
    }

    fn height(&self, cx: &mut TestAppContext) -> f32 {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find("terminal-panel").bounds().size.height / px(1.0)
        })
        .unwrap()
    }
}

#[gpui_kit::test]
fn the_shell_starts_at_the_first_click_only(cx: &mut TestAppContext) {
    let fixture = open(cx);
    assert!(!fixture.there(cx, "terminal-panel"));
    assert!(!fixture.view.read_with(cx, RepoView::runs_a_command));
    fixture.click(cx, "terminal-toggle");
    assert!(fixture.there(cx, "terminal-panel"));
    fixture.wait_row(cx, "$");
}

#[gpui_kit::test]
fn a_command_runs_in_the_folder_of_the_repository(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    std::fs::write(fixture.demo.join("here.txt"), "found it\n").unwrap();
    let show = if cfg!(windows) { "type" } else { "cat" };
    fixture.run(cx, &format!("{show} here.txt"));
    fixture.wait_row(cx, "found it");
}

#[gpui_kit::test]
fn the_shortcut_opens_it_then_brings_the_keyboard_then_closes_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.click(cx, "commit-list");
    fixture.press(cx, "ctrl-`");
    fixture.wait_row(cx, "$");
    fixture.click(cx, "commit-list");
    fixture.press(cx, "ctrl-`");
    fixture.typed(cx, "echo typed");
    fixture.wait_row(cx, "$ echo typed");
    fixture.press(cx, "ctrl-`");
    assert!(!fixture.there(cx, "terminal-panel"));
    // The list has the keyboard again.
    let selected = |cx: &mut TestAppContext| fixture.view.read_with(cx, |v, _| v.selected_row());
    let before = selected(cx);
    fixture.press(cx, "down");
    assert_ne!(selected(cx), before);
}

#[gpui_kit::test]
fn a_command_goes_on_while_the_panel_is_closed(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    fixture.run(cx, SLEEP);
    fixture.wait(cx, |cx| fixture.view.read(cx).runs_a_command(cx));
    fixture.click(cx, "terminal-close");
    assert!(!fixture.there(cx, "terminal-panel"));
    assert!(fixture.view.read_with(cx, RepoView::runs_a_command));
    fixture.click(cx, "terminal-toggle");
    fixture.press(cx, "ctrl-c");
    fixture.wait(cx, |cx| !fixture.view.read(cx).runs_a_command(cx));
}

#[gpui_kit::test]
fn leaving_the_shell_closes_the_panel(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    fixture.run(cx, "exit");
    fixture.wait(cx, |cx| terminal(&fixture.view, cx).is_none());
    // The next one is a new shell.
    fixture.click(cx, "terminal-toggle");
    fixture.wait_row(cx, "$");
}

/// Outside of a Mac, the shortcuts of Fluxio are often the ones of the shell.
#[gpui_kit::test]
fn the_shell_has_its_shortcuts_before_fluxio(cx: &mut TestAppContext) {
    as_if_on(cx, OperatingSystem::Linux);
    let fixture = open_terminal(cx);
    for keys in ["ctrl-j", "ctrl-f", "ctrl-y", "ctrl-p", "escape", "shift-up"] {
        fixture.press(cx, keys);
    }
    assert!(fixture.there(cx, "refs-panel"));
    assert!(!fixture.there(cx, "search-bar"));
    assert!(
        !fixture
            .view
            .read_with(cx, |view, _| view.reflog().is_some())
    );
    assert!(fixture.there(cx, "terminal-panel"));
}

#[gpui_kit::test]
fn text_is_picked_copied_and_pasted(cx: &mut TestAppContext) {
    as_if_on(cx, OperatingSystem::Linux);
    let fixture = open_terminal(cx);
    fixture.run(cx, "echo picked");
    fixture.wait_row(cx, "picked");
    cx.update_window(fixture.handle, |_, window, cx| {
        let row = screen(&fixture.view, cx).unwrap().text();
        let row = row.iter().position(|row| row == "picked").unwrap();
        let inside = point(px(20.), px(2. + 18. * row as f32 + 9.));
        let options = gpui_kit::test::ClickOptions::new().with_count(2);
        window.click_with_options("terminal", options.with_offset(inside), cx);
    })
    .unwrap();
    fixture.press(cx, "ctrl-shift-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("picked"));
    cx.write_to_clipboard(ClipboardItem::new_string("echo pasted".into()));
    fixture.press(cx, "ctrl-shift-v");
    fixture.wait_row(cx, "$ echo pasted");
}

#[gpui_kit::test]
fn the_wheel_goes_back_in_the_history(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    let lines: String = (1..=100).map(|line| format!("line {line}\n")).collect();
    std::fs::write(fixture.demo.join("lines.txt"), lines).unwrap();
    let show = if cfg!(windows) { "type" } else { "cat" };
    fixture.run(cx, &format!("{show} lines.txt"));
    fixture.wait_row(cx, "line 100");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.scroll("terminal", ScrollDelta::Lines(point(0., 30.)), cx);
    })
    .unwrap();
    fixture.wait(cx, |cx| screen(&fixture.view, cx).unwrap().scrolled == 30);
}

#[gpui_kit::test]
fn the_height_of_the_panel_is_remembered(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    assert_eq!(fixture.height(cx), 270.0);
    cx.update_window(fixture.handle, |_, window, cx| {
        let edge = window.find("terminal-edge").bounds().center();
        window.drag(edge, edge - point(px(0.), px(60.)), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(fixture.height(cx), 330.0);
    let settings = Settings::load(&fixture.dir.path().join("settings"));
    assert_eq!(settings.terminal_height, Some(330.0));
    let rows = |cx: &mut TestAppContext| cx.update(|cx| screen(&fixture.view, cx)).unwrap().rows;
    let before = rows(cx).len();
    // A small window keeps some room for the graph.
    resize(cx, fixture.handle, 1200., 400.);
    assert!(fixture.height(cx) < 300.0);
    assert!(rows(cx).len() < before);
}

/// The names of the tabs, and which one is shown.
fn tabs(fixture: &Fixture, cx: &mut TestAppContext) -> Vec<(String, bool)> {
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let tab = |index: usize| window.try_find(ElementId::from(("terminal-tab", index)));
        let tabs = (0..).map_while(tab);
        tabs.map(|tab| {
            let name = tab.label().unwrap_or_default().to_owned();
            (name, tab.selected() == Some(true))
        })
        .collect()
    })
    .unwrap()
}

fn name() -> &'static str {
    if cfg!(windows) { "cmd" } else { "sh" }
}

#[gpui_kit::test]
fn a_repository_has_several_terminals(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    let (first, second, third) = (name(), format!("{} 2", name()), format!("{} 3", name()));
    assert_eq!(tabs(&fixture, cx), [(first.to_owned(), true)]);
    // The only one is closed with the panel.
    assert!(!fixture.there(cx, "terminal-end"));
    fixture.typed(cx, "one");
    fixture.wait_row(cx, "$ one");

    fixture.click(cx, "terminal-new");
    fixture.wait_row(cx, "$");
    fixture.typed(cx, "two");
    fixture.wait_row(cx, "$ two");
    let both = [(first.to_owned(), false), (second.clone(), true)];
    assert_eq!(tabs(&fixture, cx), both);
    fixture.click(cx, ("terminal-tab", 0usize));
    fixture.wait_row(cx, "$ one");

    // A number is free again once its terminal is gone.
    fixture.click(cx, "terminal-new");
    fixture.wait_row(cx, "$");
    fixture.click(cx, ("terminal-tab", 1usize));
    fixture.click(cx, "terminal-end");
    let left = [(first.to_owned(), false), (third, true)];
    assert_eq!(tabs(&fixture, cx), left);
    fixture.click(cx, "terminal-new");
    assert_eq!(tabs(&fixture, cx)[2], (second, true));
}

#[gpui_kit::test]
fn leaving_one_shell_shows_another(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    fixture.typed(cx, "one");
    fixture.click(cx, "terminal-new");
    fixture.wait_row(cx, "$");
    fixture.run(cx, "exit");
    fixture.wait_row(cx, "$ one");
    // The keyboard goes with it.
    fixture.typed(cx, " more");
    fixture.wait_row(cx, "$ one more");
}

#[gpui_kit::test]
fn a_terminal_that_runs_a_command_asks_before_ending(cx: &mut TestAppContext) {
    let fixture = open_terminal(cx);
    fixture.click(cx, "terminal-new");
    fixture.wait_row(cx, "$");
    fixture.run(cx, SLEEP);
    fixture.wait(cx, |cx| fixture.view.read(cx).runs_a_command(cx));
    // It counts too when another one is shown.
    fixture.click(cx, ("terminal-tab", 0usize));
    assert!(fixture.view.read_with(cx, RepoView::runs_a_command));
    fixture.click(cx, ("terminal-tab", 1usize));

    fixture.click(cx, "terminal-end");
    fixture.click(cx, "prompt-cancel");
    assert_eq!(tabs(&fixture, cx).len(), 2);
    fixture.click(cx, "terminal-end");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(tabs(&fixture, cx), [(name().to_owned(), true)]);
    assert!(!fixture.view.read_with(cx, RepoView::runs_a_command));
}
