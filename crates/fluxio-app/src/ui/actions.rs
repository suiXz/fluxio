use gpui_kit::{App, KeyBinding, Menu, MenuItem, actions};

actions!(
    fluxio,
    [
        SelectNext,
        SelectPrevious,
        OpenRepo,
        ToggleRefsPanel,
        FocusRefsFilter,
        Search,
        CloseOverlay,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Quit,
        CloseWindow,
        ToggleAuthorColumn,
        ToggleDateColumn,
        ToggleShaColumn
    ]
);

/// Key context of the focused commit list; letter keys only apply there, never in text inputs.
pub const COMMIT_LIST: &str = "CommitList";
/// Key context of a repository window.
pub const REPO_VIEW: &str = "RepoView";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some(COMMIT_LIST)),
        KeyBinding::new("j", SelectNext, Some(COMMIT_LIST)),
        KeyBinding::new("up", SelectPrevious, Some(COMMIT_LIST)),
        KeyBinding::new("k", SelectPrevious, Some(COMMIT_LIST)),
        KeyBinding::new("cmd-o", OpenRepo, None),
        KeyBinding::new("cmd-j", ToggleRefsPanel, Some(REPO_VIEW)),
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
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
}

/// Application menus: Fluxio (quit), Fichier (open, close) and Présentation (zoom, columns).
pub fn install_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
    cx.set_menus([
        Menu::new("Fluxio").items([MenuItem::action("Quitter Fluxio", Quit)]),
        Menu::new("Fichier").items([
            MenuItem::action("Ouvrir un dépôt…", OpenRepo),
            MenuItem::action("Fermer la fenêtre", CloseWindow),
        ]),
        Menu::new("Présentation").items([
            MenuItem::action("Zoom avant", ZoomIn),
            MenuItem::action("Zoom arrière", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Taille réelle (100 %)", ZoomReset),
            MenuItem::separator(),
            MenuItem::action("Colonne Auteur", ToggleAuthorColumn),
            MenuItem::action("Colonne Date", ToggleDateColumn),
            MenuItem::action("Colonne SHA", ToggleShaColumn),
        ]),
    ]);
}
