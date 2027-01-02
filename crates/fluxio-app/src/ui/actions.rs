use gpui_kit::component::input::{Copy, Paste, SelectAll};
use gpui_kit::{Action, App, Menu, MenuItem, actions};
use rust_i18n::t;

use super::commands::RepoCommand;
use super::conflict_margins::Gesture;
use super::shortcuts::shortcut;
use crate::command_line::{Installed, command_line};
use crate::settings::SkinName;
use crate::updates::updates;

actions!(
    fluxio,
    [
        SelectNext,
        SelectPrevious,
        ExtendDown,
        ExtendUp,
        MoveCommitUp,
        MoveCommitDown,
        ScrollLeft,
        ScrollRight,
        NextFile,
        PreviousFile,
        FoldFolder,
        ToggleDiffWrap,
        ToggleWholeFile,
        FindNext,
        FindPrevious,
        UnfoldFolder,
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
        CheckForUpdates,
        InstallCommand,
        NextConflict,
        PreviousConflict,
        TakeLeft,
        TakeRight,
        TakeBoth,
        MergeSimple,
        ShowOriginal,
        SaveConflict,
        SaveFile,
        CommitAndPush,
        UndoLast,
        RedoLast,
        ShowReflog,
        ShowFolders,
        ShowCommitGraph,
        ShowHooks,
        ShowFlow,
        ShowTemplate,
        OpenPatch,
        ToggleTerminal,
        ShowJournal,
        TogglePalette,
        ShowShortcuts,
        ToggleMenu
    ]
);

/// Shows the tab at this position, from 0; `LAST_TAB` is the last one.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct SelectTab(pub usize);

/// Does to the repository on screen what a button does, or says why it cannot.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct RunCommand(pub RepoCommand);

/// Does to a block of the conflict editor what its menu says.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct ChangeBlock(pub Gesture);

/// Shows and saves a theme.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = fluxio, no_json)]
pub struct ChooseTheme(pub SkinName);

/// Position meant by ⌘9, as in web browsers.
pub const LAST_TAB: usize = usize::MAX;

/// Keys of each tab: the digit, then what its key types on an AZERTY keyboard, on a Mac and on a PC.
const TAB_KEYS: [(&str, &str, &str, usize); 9] = [
    ("secondary-1", "secondary-&", "secondary-&", 0),
    ("secondary-2", "secondary-é", "secondary-é", 1),
    ("secondary-3", "secondary-\"", "secondary-\"", 2),
    ("secondary-4", "secondary-'", "secondary-'", 3),
    ("secondary-5", "secondary-(", "secondary-(", 4),
    // The key of a PC types `-`, which zooms out.
    ("secondary-6", "secondary-§", "secondary-6", 5),
    ("secondary-7", "secondary-è", "secondary-è", 6),
    ("secondary-8", "secondary-!", "secondary-_", 7),
    ("secondary-9", "secondary-ç", "secondary-ç", LAST_TAB),
];

/// What can be asked of the repository by its keys: nothing here can lose work.
const COMMAND_KEYS: [(&str, RepoCommand); 7] = [
    ("secondary-shift-f", RepoCommand::Fetch),
    ("secondary-shift-l", RepoCommand::Pull),
    ("secondary-shift-k", RepoCommand::Push),
    ("secondary-shift-b", RepoCommand::NewBranch),
    ("secondary-shift-s", RepoCommand::Stash),
    ("secondary-shift-a", RepoCommand::StageAll),
    ("secondary-shift-m", RepoCommand::Message),
];

/// Key context of the focused commit list; letter keys only apply there, never in text inputs.
pub const COMMIT_LIST: &str = "CommitList";
/// Key context of a repository window.
pub const REPO_VIEW: &str = "RepoView";
/// Key context of the conflict editor; its keys are free in the text field.
pub const CONFLICT_EDITOR: &str = "ConflictEditor";

/// Key context of a file being edited.
pub const FILE_EDITOR: &str = "FileEditor";
/// Key context of the message of the next commit.
pub const COMMIT_FORM: &str = "CommitForm";
/// Key context of the diff and the blame, whose text can be selected.
pub const CODE_VIEW: &str = "CodeView";

/// Key context of the terminal: what the shell takes never comes here.
pub const TERMINAL: &str = "Terminal";

/// Key context of a window over the workspace.
pub const DIALOG: &str = "Dialog";

pub fn bind_keys(cx: &mut App) {
    let mac = cx.platform_info().is_mac();
    // Elsewhere the desktop often takes Ctrl and Alt with an arrow.
    let (left, right, both, simple, original) = match mac {
        true => (
            "alt-cmd-left",
            "alt-cmd-right",
            "alt-cmd-b",
            "alt-cmd-r",
            "alt-cmd-o",
        ),
        false => ("alt-left", "alt-right", "alt-b", "alt-r", "alt-o"),
    };
    cx.bind_keys([
        shortcut("down", SelectNext, Some(COMMIT_LIST), cx),
        shortcut("j", SelectNext, Some(COMMIT_LIST), cx),
        shortcut("up", SelectPrevious, Some(COMMIT_LIST), cx),
        shortcut("k", SelectPrevious, Some(COMMIT_LIST), cx),
        shortcut("shift-down", ExtendDown, Some(COMMIT_LIST), cx),
        shortcut("shift-up", ExtendUp, Some(COMMIT_LIST), cx),
        shortcut("alt-up", MoveCommitUp, Some(COMMIT_LIST), cx),
        shortcut("alt-down", MoveCommitDown, Some(COMMIT_LIST), cx),
        shortcut("shift-left", ScrollLeft, Some(COMMIT_LIST), cx),
        shortcut("shift-right", ScrollRight, Some(COMMIT_LIST), cx),
        shortcut("shift-down", ExtendDown, Some(REPO_VIEW), cx),
        shortcut("shift-up", ExtendUp, Some(REPO_VIEW), cx),
        shortcut("secondary-o", OpenRepo, None, cx),
        shortcut("secondary-shift-o", CloneRepo, None, cx),
        shortcut("secondary-n", NewRepo, None, cx),
        shortcut("escape", CloseOverlay, Some(DIALOG), cx),
        shortcut("secondary-p", TogglePalette, None, cx),
        shortcut("secondary-/", ShowShortcuts, None, cx),
        // Where "/" needs Shift; its key types ":" on an AZERTY keyboard.
        shortcut("secondary-shift-/", ShowShortcuts, None, cx),
        shortcut("secondary-:", ShowShortcuts, None, cx),
        // A text being edited has its own, closer to it.
        shortcut("secondary-z", UndoLast, Some(REPO_VIEW), cx),
        shortcut("secondary-shift-z", RedoLast, Some(REPO_VIEW), cx),
        shortcut("secondary-j", ToggleRefsPanel, Some(REPO_VIEW), cx),
        shortcut("secondary-y", ShowReflog, Some(REPO_VIEW), cx),
        shortcut("secondary-alt-f", FocusRefsFilter, Some(REPO_VIEW), cx),
        shortcut("secondary-f", Search, Some(REPO_VIEW), cx),
        shortcut("escape", CloseOverlay, Some(REPO_VIEW), cx),
        shortcut("secondary-=", ZoomIn, None, cx),
        shortcut("secondary-+", ZoomIn, None, cx),
        shortcut("secondary--", ZoomOut, None, cx),
        shortcut("secondary-0", ZoomReset, None, cx),
        // On an AZERTY keyboard the 0 key types "à".
        shortcut("secondary-à", ZoomReset, None, cx),
        shortcut("secondary-q", Quit, None, cx),
        shortcut("secondary-w", CloseTab, None, cx),
        shortcut("secondary-shift-w", CloseWindow, None, cx),
        shortcut("secondary-t", NewTab, None, cx),
        shortcut("ctrl-tab", NextTab, None, cx),
        shortcut("ctrl-shift-tab", PreviousTab, None, cx),
        shortcut("secondary-,", OpenSettings, None, cx),
        shortcut("alt-down", NextConflict, Some(CONFLICT_EDITOR), cx),
        shortcut("alt-up", PreviousConflict, Some(CONFLICT_EDITOR), cx),
        shortcut(left, TakeLeft, Some(CONFLICT_EDITOR), cx),
        shortcut(right, TakeRight, Some(CONFLICT_EDITOR), cx),
        shortcut(both, TakeBoth, Some(CONFLICT_EDITOR), cx),
        shortcut(simple, MergeSimple, Some(CONFLICT_EDITOR), cx),
        shortcut(original, ShowOriginal, Some(CONFLICT_EDITOR), cx),
        shortcut("secondary-s", SaveConflict, Some(CONFLICT_EDITOR), cx),
        shortcut("secondary-s", SaveFile, Some(FILE_EDITOR), cx),
        shortcut(
            "secondary-shift-enter",
            CommitAndPush,
            Some(COMMIT_FORM),
            cx,
        ),
        shortcut("down", NextFile, Some(CODE_VIEW), cx),
        shortcut("up", PreviousFile, Some(CODE_VIEW), cx),
        shortcut("alt-z", ToggleDiffWrap, Some(CODE_VIEW), cx),
        shortcut("alt-f", ToggleWholeFile, Some(CODE_VIEW), cx),
        shortcut("secondary-g", FindNext, Some(CODE_VIEW), cx),
        shortcut("secondary-shift-g", FindPrevious, Some(CODE_VIEW), cx),
        shortcut("left", FoldFolder, Some(CODE_VIEW), cx),
        shortcut("right", UnfoldFolder, Some(CODE_VIEW), cx),
        shortcut("left", FoldFolder, Some(COMMIT_LIST), cx),
        shortcut("right", UnfoldFolder, Some(COMMIT_LIST), cx),
        shortcut("secondary-c", Copy, Some(CODE_VIEW), cx),
        shortcut("secondary-a", SelectAll, Some(CODE_VIEW), cx),
        shortcut("ctrl-`", ToggleTerminal, Some(REPO_VIEW), cx),
    ]);
    cx.bind_keys(
        COMMAND_KEYS
            .map(|(keys, command)| shortcut(keys, RunCommand(command), Some(REPO_VIEW), cx)),
    );
    // Elsewhere Ctrl with a letter is for the shell.
    let (copy, paste, all) = match mac {
        true => ("cmd-c", "cmd-v", "cmd-a"),
        false => ("ctrl-shift-c", "ctrl-shift-v", "ctrl-shift-a"),
    };
    cx.bind_keys([
        shortcut(copy, Copy, Some(TERMINAL), cx),
        shortcut(paste, Paste, Some(TERMINAL), cx),
        shortcut(all, SelectAll, Some(TERMINAL), cx),
    ]);
    if !mac {
        cx.bind_keys([
            shortcut("f10", ToggleMenu, None, cx),
            // The same key on an AZERTY keyboard, where "`" needs AltGr.
            shortcut("ctrl-²", ToggleTerminal, Some(REPO_VIEW), cx),
        ]);
    }
    for (digit, on_mac, on_pc, tab) in TAB_KEYS {
        let azerty = if mac { on_mac } else { on_pc };
        cx.bind_keys([digit, azerty].map(|keys| shortcut(keys, SelectTab(tab), None, cx)));
    }
}

/// Handlers that hold for the whole application; registered once, at launch.
pub fn register_app_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx: &mut App| cx.defer(super::workspace::quit));
    cx.on_action(|_: &OpenSettings, cx: &mut App| super::settings_window::open_settings(cx));
    cx.on_action(|theme: &ChooseTheme, cx: &mut App| super::theme::change_skin(theme.0, cx));
    cx.on_action(|_: &OpenAbout, cx: &mut App| super::about_window::open_about(cx));
    cx.on_action(|_: &CheckForUpdates, cx: &mut App| {
        cx.defer(super::update_card::check_for_updates)
    });
    cx.on_action(|_: &InstallCommand, cx: &mut App| super::command_window::open_command(cx));
    // Reached only when no workspace window handled it (the Settings window is in front).
    cx.on_action(|_: &OpenRepo, cx: &mut App| super::workspace::prompt_open_in_new_window(cx));
}

/// Application menus in the current language: Fluxio, File, View, Repository and Help; called again on a language change.
pub fn install_menus(cx: &mut App) {
    let ready = updates(cx).and_then(|updates| updates.read(cx).ready());
    let update = match ready {
        Some(version) => t!("update.menu_ready", version = version),
        None => t!("update.menu"),
    };
    let mut app = vec![
        MenuItem::action(t!("about.title"), OpenAbout),
        MenuItem::action(update, CheckForUpdates),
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
            MenuItem::action(t!("terminal.menu"), ToggleTerminal),
            MenuItem::separator(),
            MenuItem::action(t!("menu.view.author_column"), ToggleAuthorColumn),
            MenuItem::action(t!("menu.view.date_column"), ToggleDateColumn),
            MenuItem::action(t!("menu.view.sha_column"), ToggleShaColumn),
        ]),
        Menu::new(t!("menu.repo.title")).items([
            MenuItem::action(t!("menu.repo.undo"), UndoLast),
            MenuItem::action(t!("menu.repo.redo"), RedoLast),
            MenuItem::separator(),
            MenuItem::action(t!("reflog.menu"), ShowReflog),
            MenuItem::action(t!("journal.title"), ShowJournal),
            MenuItem::action(t!("hook.window.menu"), ShowHooks),
            MenuItem::action(t!("flow.prepare.menu"), ShowFlow),
            MenuItem::action(t!("template.menu"), ShowTemplate),
            MenuItem::action(t!("folders.menu"), ShowFolders),
            MenuItem::action(t!("commit_graph.menu"), ShowCommitGraph),
            MenuItem::separator(),
            MenuItem::action(t!("patch.apply.menu"), OpenPatch),
        ]),
        Menu::new(t!("menu.help.title"))
            .items([MenuItem::action(t!("shortcuts.title"), ShowShortcuts)]),
    ]);
}
