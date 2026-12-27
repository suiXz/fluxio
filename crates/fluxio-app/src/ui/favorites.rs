//! The favorite repositories: where they are opened, added, removed and put in order.

use std::path::{Path, PathBuf};

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Context, Window};
use rust_i18n::t;

use super::commands::{Command, CommandId, names};
use super::notifications::home_path;
use super::tab_bar::tab_names;
use super::workspace::Workspace;
use crate::settings::Settings;

/// Something done with a repository as a favorite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FavoriteCommand {
    Open(PathBuf),
    Add(PathBuf),
    Remove(PathBuf),
}

/// What the command palette knows of the favorites.
#[derive(Default)]
pub struct Favorites {
    paths: Vec<PathBuf>,
    /// The repository on screen.
    here: Option<PathBuf>,
}

impl Favorites {
    /// The ones to go to: all but the one on screen.
    pub fn to_open(&self) -> Vec<Command> {
        let paths: Vec<&Path> = self.paths.iter().map(PathBuf::as_path).collect();
        let named = tab_names(&paths).into_iter().zip(&self.paths);
        let others = named.filter(|(_, path)| Some(*path) != self.here.as_ref());
        others
            .map(|(name, path)| Command {
                id: CommandId::Favorite(FavoriteCommand::Open(path.clone())),
                other_name: name.clone(),
                label: name,
                note: Some(folder_of(path)),
                reason: (!path.is_dir()).then(|| t!("welcome.missing").into_owned()),
            })
            .collect()
    }

    /// What can be done with the repository on screen.
    pub fn to_change(&self) -> Option<Command> {
        let here = self.here.clone()?;
        let is_favorite = self.paths.contains(&here);
        let (label, other_name) = names(|language| {
            match is_favorite {
                true => t!("favorite.remove", locale = language),
                false => t!("favorite.add", locale = language),
            }
            .into_owned()
        });
        Some(Command {
            id: CommandId::Favorite(change_of(here, is_favorite)),
            label,
            other_name,
            note: None,
            reason: None,
        })
    }
}

fn change_of(repo: PathBuf, is_favorite: bool) -> FavoriteCommand {
    match is_favorite {
        true => FavoriteCommand::Remove(repo),
        false => FavoriteCommand::Add(repo),
    }
}

/// The folder a repository is in, as it is shown.
pub(super) fn folder_of(repo: &Path) -> String {
    home_path(repo.parent().unwrap_or(repo))
}

/// The menu of a tab, read when it opens: another window may have changed the favorites.
pub(super) fn tab_menu(
    workspace: &Workspace,
    index: usize,
    cx: &Context<Workspace>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
    let path = workspace.tab_path(index).to_path_buf();
    // A clone is not a repository yet.
    let is_clone = workspace.tabs[index].clone.is_some();
    let (this, settings_dir) = (cx.entity().downgrade(), workspace.settings_dir.clone());
    move |menu, _, _| {
        let is_favorite = Settings::load(&settings_dir).is_favorite(&path);
        let change = change_of(path.clone(), is_favorite);
        let label = match is_favorite {
            true => t!("favorite.remove"),
            false => t!("favorite.add"),
        };
        let (changing, closing, closed) = (this.clone(), this.clone(), path.clone());
        menu.item(
            PopupMenuItem::new(label.into_owned())
                .disabled(is_clone)
                .on_click(move |_, window, cx| {
                    let _ = changing.update(cx, |w, cx| w.run_favorite(&change, window, cx));
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new(t!("tabs.close").into_owned()).on_click(move |_, window, cx| {
                let _ = closing.update(cx, |w, cx| w.close_repo(&closed, window, cx));
            }),
        )
    }
}

impl Workspace {
    /// The favorites as they are now, for the command palette.
    pub(super) fn read_favorites(&self) -> Favorites {
        let here = self.shown_tab().map(|index| &self.tabs[index]);
        let here = here.filter(|tab| tab.clone.is_none());
        Favorites {
            paths: Settings::load(&self.settings_dir).favorites,
            here: here.map(|tab| tab.path.clone()),
        }
    }

    pub(super) fn run_favorite(
        &mut self,
        command: &FavoriteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            FavoriteCommand::Open(path) => self.open_recent(path, window, cx),
            FavoriteCommand::Add(path) => {
                self.change_settings(|settings| settings.add_favorite(path), cx);
            }
            FavoriteCommand::Remove(path) => {
                self.change_settings(|settings| settings.remove_favorite(path), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn move_favorite(&mut self, repo: &Path, index: usize, cx: &mut Context<Self>) {
        self.change_settings(|settings| settings.move_favorite(repo, index), cx);
        cx.notify();
    }
}
