use gpui_kit::component::input::{Copy, SelectAll};
use gpui_kit::{Action, App, KeyBinding, Menu, MenuItem, actions};
use rust_i18n::t;

use crate::command_line::{Installed, command_line};
use crate::settings::SkinName;

actions!(
    fluxio,
    [
        SelectNext,
        SelectPrevious,
        ExtendDown,
        ExtendUp,
        OpenRepo,
        CloneRepo,
        NewRepo,
        ToggleRefsPanel,
        FocusRefsFilter,
        Search,
        CloseOverlay,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Quit,
        CloseWindow,
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        ToggleAuthorColumn,
        ToggleDateColumn,
        ToggleShaColumn,
        OpenSettings,
        OpenAbout,
        InstallCommand,
        NextConflict,
        PreviousConflict,
        TakeLeft,
        TakeRight,
        TakeBoth,
        SaveConflict,
        UndoLast,
        ShowReflog,
        TogglePalette
    ]
);

/// Shows the tab at this position, from 0; `LAST_TAB` is the last one.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct SelectTab(pub usize);

/// Shows and saves a theme.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct ChooseTheme(pub SkinName);

/// Position meant by ⌘9, as in web browsers.
pub const LAST_TAB: usize = usize::MAX;

/// Keys of each tab: the digit, then what its key types on an AZERTY keyboard.
const TAB_KEYS: [(&str, &str, usize); 9] = [
    ("cmd-1", "cmd-&", 0),
    ("cmd-2", "cmd-é", 1),
    ("cmd-3", "cmd-\"", 2),
    ("cmd-4", "cmd-'", 3),
    ("cmd-5", "cmd-(", 4),
    ("cmd-6", "cmd-§", 5),
    ("cmd-7", "cmd-è", 6),
    ("cmd-8", "cmd-!", 7),
    ("cmd-9", "cmd-ç", LAST_TAB),
];

/// Key context of the focused commit list; letter keys only apply there, never in text inputs.
pub const COMMIT_LIST: &str = "CommitList";
/// Key context of a repository window.
pub const REPO_VIEW: &str = "RepoView";
/// Key context of the conflict editor; its keys are free in the text field.
pub const CONFLICT_EDITOR: &str = "ConflictEditor";
/// Key context of the diff and the blame, whose text can be selected.
pub const CODE_VIEW: &str = "CodeView";

/// Key context of a window over the workspace.
pub const DIALOG: &str = "Dialog";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some(COMMIT_LIST)),
        KeyBinding::new("j", SelectNext, Some(COMMIT_LIST)),
        KeyBinding::new("up", SelectPrevious, Some(COMMIT_LIST)),
        KeyBinding::new("k", SelectPrevious, Some(COMMIT_LIST)),
        KeyBinding::new("shift-down", ExtendDown, Some(COMMIT_LIST)),
        KeyBinding::new("shift-up", ExtendUp, Some(COMMIT_LIST)),
        KeyBinding::new("shift-down", ExtendDown, Some(REPO_VIEW)),
        KeyBinding::new("shift-up", ExtendUp, Some(REPO_VIEW)),
        KeyBinding::new("cmd-o", OpenRepo, None),
        KeyBinding::new("cmd-shift-o", CloneRepo, None),
        KeyBinding::new("cmd-n", NewRepo, None),
        KeyBinding::new("escape", CloseOverlay, Some(DIALOG)),
        KeyBinding::new("cmd-p", TogglePalette, None),
        KeyBinding::new("cmd-j", ToggleRefsPanel, Some(REPO_VIEW)),
        KeyBinding::new("cmd-y", ShowReflog, Some(REPO_VIEW)),
        KeyBinding::new("cmd-alt-f", FocusRefsFilter, Some(REPO_VIEW)),
        KeyBinding::new("cmd-f", Search, Some(REPO_VIEW)),
        KeyBinding::new("escape", CloseOverlay, Some(REPO_VIEW)),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        // On an AZERTY keyboard the 0 key types "à".
        KeyBinding::new("cmd-à", ZoomReset, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("alt-down", NextConflict, Some(CONFLICT_EDITOR)),
        KeyBinding::new("alt-up", PreviousConflict, Some(CONFLICT_EDITOR)),
        KeyBinding::new("alt-cmd-left", TakeLeft, Some(CONFLICT_EDITOR)),
        KeyBinding::new("alt-cmd-right", TakeRight, Some(CONFLICT_EDITOR)),
        KeyBinding::new("alt-cmd-b", TakeBoth, Some(CONFLICT_EDITOR)),
        KeyBinding::new("cmd-s", SaveConflict, Some(CONFLICT_EDITOR)),
        KeyBinding::new("cmd-c", Copy, Some(CODE_VIEW)),
        KeyBinding::new("cmd-a", SelectAll, Some(CODE_VIEW)),
    ]);
    for (digit, azerty, tab) in TAB_KEYS {
        cx.bind_keys([
            KeyBinding::new(digit, SelectTab(tab), None),
            KeyBinding::new(azerty, SelectTab(tab), None),
        ]);
    }
}

/// Handlers that hold for the whole application; registered once, at launch.
pub fn register_app_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
    cx.on_action(|_: &OpenSettings, cx: &mut App| super::settings_window::open_settings(cx));
    cx.on_action(|theme: &ChooseTheme, cx: &mut App| super::theme::change_skin(theme.0, cx));
    cx.on_action(|_: &OpenAbout, cx: &mut App| super::about_window::open_about(cx));
    cx.on_action(|_: &InstallCommand, cx: &mut App| super::command_window::open_command(cx));
    // Reached only when no workspace window handled it (the Settings window is in front).
    cx.on_action(|_: &OpenRepo, cx: &mut App| super::workspace::prompt_open_in_new_window(cx));
}

/// Application menus in the current language: Fluxio, File and View; called again on a language change.
pub fn install_menus(cx: &mut App) {
    let mut app = vec![
        MenuItem::action(t!("about.title"), OpenAbout),
        MenuItem::separator(),
        MenuItem::action(t!("menu.app.settings"), OpenSettings),
    ];
    // Absent outside of an app, as with `cargo run`.
    app.extend(command_line(cx).map(|command| {
        let name = match command.installed() {
            Installed::ThisApp => t!("command.menu.remove"),
            _ => t!("command.menu.install"),
        };
        MenuItem::action(name, InstallCommand)
    }));
    app.extend([
        MenuItem::separator(),
        MenuItem::action(t!("menu.app.quit"), Quit),
    ]);
    cx.set_menus([
        Menu::new("Fluxio").items(app),
        Menu::new(t!("menu.file.title")).items([
            MenuItem::action(t!("menu.file.new_tab"), NewTab),
            MenuItem::action(t!("menu.file.open_repo"), OpenRepo),
            MenuItem::action(t!("menu.file.clone_repo"), CloneRepo),
            MenuItem::action(t!("menu.file.new_repo"), NewRepo),
            MenuItem::separator(),
            MenuItem::action(t!("menu.file.close_tab"), CloseTab),
            MenuItem::action(t!("menu.file.close_window"), CloseWindow),
        ]),
        Menu::new(t!("menu.view.title")).items([
            MenuItem::action(t!("palette.menu"), TogglePalette),
            MenuItem::separator(),
            MenuItem::action(t!("menu.view.zoom_in"), ZoomIn),
            MenuItem::action(t!("menu.view.zoom_out"), ZoomOut),
            MenuItem::separator(),
            MenuItem::action(t!("menu.view.actual_size"), ZoomReset),
            MenuItem::separator(),
            MenuItem::action(t!("menu.view.author_column"), ToggleAuthorColumn),
            MenuItem::action(t!("menu.view.date_column"), ToggleDateColumn),
            MenuItem::action(t!("menu.view.sha_column"), ToggleShaColumn),
        ]),
        Menu::new(t!("menu.repo.title")).items([
            MenuItem::action(t!("menu.repo.undo"), UndoLast),
            MenuItem::separator(),
            MenuItem::action(t!("reflog.menu"), ShowReflog),
        ]),
    ]);
}
