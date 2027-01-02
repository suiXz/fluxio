use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fluxio_git::{GixRepository, OpenError, RepositoryWatcher};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AnyView, AnyWindowHandle, App, Context, DispatchPhase, Entity, EntityId, Global,
    PathPromptOptions, ScrollEvent, Subscription, Task, WeakEntity, Window, WindowOptions, canvas,
    div, prelude::*, px,
};
use rust_i18n::t;

use super::BASE_REM;
use super::actions::{
    CloseTab, CloseWindow, LAST_TAB, NewTab, NextTab, OpenRepo, PreviousTab, Quit, SelectTab,
    ZoomIn, ZoomOut, ZoomReset,
};
use super::app_menu::{self, OpenMenu};
use super::clone_view::CloneView;
use super::command_palette::OpenPalette;
use super::commands::CommandId;
use super::repo_view::{RepoEvent, RepoView};
use super::setup::SetupView;
use super::tab_bar::{self, RepoTab};
use super::{shell, update_pill, welcome};
use crate::i18n::{explain_open_error, sync_placeholder};
use crate::settings::{Session, Settings, WheelZoom, change_settings, settings_dir};
use crate::updates::updates;

/// Opens a window on the tabs of the last session, or only on `repo` when given.
pub fn open_workspace_window(
    settings_dir: PathBuf,
    repo: Option<PathBuf>,
    cx: &mut App,
) -> Task<gpui_kit::Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let options = WindowOptions {
        window_bounds: shell::first_bounds(cx),
        window_min_size: Some(shell::MIN_WINDOW),
        ..shell::window_options("Fluxio", cx)
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        shell::clear_background(window, cx);
        cx.new(|cx| {
            let mut workspace = Workspace::new(settings_dir, window, cx);
            match &repo {
                Some(path) => workspace.open_recent(path, window, cx),
                None => workspace.restore(window, cx),
            }
            workspace.start_setup(window, cx);
            workspace
        })
    })
}

/// Open Repository from a window that is not a workspace (Settings): the folder opens in a new window.
pub fn prompt_open_in_new_window(cx: &mut App) {
    let settings_dir = settings_dir(cx);
    let chosen = cx.prompt_for_paths(folder_prompt());
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = cx
            .update(|cx| open_workspace_window(settings_dir, Some(path), cx))
            .await;
    })
    .detach();
}

fn folder_prompt() -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t!("dialog.open").into_owned().into()),
    }
}

/// Why a repository did not open, for the welcome screen.
pub(super) struct OpenFailure {
    pub text: String,
    /// The folder is there, but holds no repository: one can be made.
    pub plain_folder: Option<PathBuf>,
}

impl OpenFailure {
    fn new(error: &OpenError) -> Self {
        let plain_folder = match error {
            OpenError::NotARepository(path) if path.is_dir() => Some(path.clone()),
            _ => None,
        };
        Self {
            text: explain_open_error(error),
            plain_folder,
        }
    }
}

/// Root of a window: its open repositories, one per tab, or the welcome screen.
pub struct Workspace {
    pub(super) settings_dir: PathBuf,
    pub(super) settings: Settings,
    pub(super) welcome_filter: Entity<InputState>,
    pub(super) error: Option<OpenFailure>,
    wheel: WheelZoom,
    pub(super) tabs: Vec<RepoTab>,
    /// The window shown over everything, and what listens to it.
    pub(super) dialog: Option<(AnyView, Subscription)>,
    /// The command palette, while it is open.
    pub(super) palette: Option<OpenPalette>,
    /// The menus of the application, while their button shows them.
    pub(super) menu: Option<OpenMenu>,
    /// The last choices made in it, for each repository.
    pub(super) recent_commands: HashMap<PathBuf, Vec<CommandId>>,
    /// Tab shown, or shown again when the welcome screen closes.
    pub(super) active: usize,
    /// The welcome screen is shown, over the tabs if there are any.
    welcome: bool,
    /// The steps of the first launch, shown instead of everything else.
    pub(super) setup: Option<(Entity<SetupView>, Subscription)>,
    pub(super) window: AnyWindowHandle,
    /// The tabs of this window are found again at the next launch.
    keeps_session: bool,
    _subscriptions: Vec<Subscription>,
}

/// What is being closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    /// The tab of this repository.
    Tab(PathBuf),
    Window,
    App,
    /// The app, which opens again at once in its new version.
    Restart,
}

/// Every window with tabs, as each may have something to lose when the app quits.
#[derive(Default)]
pub(super) struct OpenWorkspaces(Vec<WeakEntity<Workspace>>);

impl Global for OpenWorkspaces {}

impl OpenWorkspaces {
    pub(super) fn all(&mut self) -> Vec<WeakEntity<Workspace>> {
        self.0.retain(|workspace| workspace.upgrade().is_some());
        self.0.clone()
    }
}

/// The name of a repository where git is working, if there is one.
pub(super) fn git_at_work(cx: &mut App) -> Option<String> {
    let open = cx.default_global::<OpenWorkspaces>().all();
    let open = open.iter().filter_map(WeakEntity::upgrade);
    open.into_iter().find_map(|workspace| {
        let workspace = workspace.read(cx);
        let is_busy = |tab: &RepoTab| {
            let view = tab.view.as_ref();
            view.is_some_and(|view| view.read(cx).is_acting())
        };
        let index = workspace.tabs.iter().position(is_busy)?;
        workspace.tab_names().into_iter().nth(index)
    })
}

/// Whether this repository is in a window that shows something else.
pub(super) fn is_out_of_sight(view: EntityId, cx: &mut App) -> bool {
    let open = cx.default_global::<OpenWorkspaces>().all();
    let mut open = open.iter().filter_map(WeakEntity::upgrade);
    open.any(|workspace| {
        let workspace = workspace.read(cx);
        let is_it = |shown: &Entity<RepoView>| shown.entity_id() == view;
        let is_here = |tab: &RepoTab| tab.view.as_ref().is_some_and(is_it);
        let is_shown = workspace.active_repo().is_some_and(is_it) && workspace.setup.is_none();
        workspace.tabs.iter().any(is_here) && !is_shown
    })
}

/// Quits, unless a window has something to lose: it comes forward and asks.
pub(super) fn quit(cx: &mut App) {
    leave(Closing::App, cx);
}

/// Quits the same way, then opens the new version.
pub(super) fn restart(cx: &mut App) {
    leave(Closing::Restart, cx);
}

fn leave(closing: Closing, cx: &mut App) {
    let all = cx.default_global::<OpenWorkspaces>().all();
    let may_quit = all.into_iter().all(|workspace| {
        let handle = workspace.read_with(cx, |workspace, _| workspace.window);
        let asked = handle.and_then(|handle| {
            handle.update(cx, |_, window, cx| {
                let may_close = workspace.update(cx, |workspace, cx| {
                    workspace.may_close(closing.clone(), window, cx)
                });
                if let Ok(false) = may_close {
                    window.activate_window();
                }
                may_close.unwrap_or(true)
            })
        });
        // The window is closed already.
        asked.unwrap_or(true)
    });
    if may_quit {
        if let (Closing::Restart, Some(updates)) = (closing, updates(cx)) {
            updates.update(cx, |updates, _| updates.reopen_after());
        }
        cx.quit();
    }
}

/// Repositories opened while this is set are not watched: their changes show on the next read.
pub struct Unwatched;

impl Global for Unwatched {}

impl Workspace {
    pub fn new(settings_dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("Fluxio");
        let this = cx.entity().downgrade();
        cx.default_global::<OpenWorkspaces>().0.push(this.clone());
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |workspace, cx| workspace.may_close_window(window, cx))
                .unwrap_or(true)
        });
        let welcome_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("welcome.filter_placeholder")));
        welcome_filter.update(cx, |input, cx| input.focus(window, cx));
        let filter_changes = cx.subscribe(&welcome_filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            settings: Settings::load(&settings_dir),
            settings_dir,
            welcome_filter,
            error: None,
            wheel: WheelZoom::default(),
            tabs: Vec::new(),
            dialog: None,
            palette: None,
            menu: None,
            recent_commands: HashMap::new(),
            active: 0,
            welcome: true,
            setup: None,
            window: window.window_handle(),
            keeps_session: false,
            _subscriptions: vec![
                filter_changes,
                cx.observe_window_appearance(window, |_, _, cx| super::theme::follow_system(cx)),
            ],
        }
    }

    /// Brings back the tabs of the last session, and keeps them for the next one from now on.
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keeps_session = true;
        let Session { tabs, active } = self.settings.session.clone();
        let shown = tabs.get(active).cloned();
        self.tabs = tabs
            .into_iter()
            .filter(|path| path.is_dir())
            .map(|path| RepoTab {
                path,
                view: None,
                clone: None,
            })
            .collect();
        let active = self
            .tabs
            .iter()
            .position(|tab| Some(&tab.path) == shown.as_ref());
        self.show_tab(active.unwrap_or(0), window, cx);
    }

    /// Changes the settings, and keeps them as they are now.
    pub(super) fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut App) {
        self.settings = change_settings(&self.settings_dir, change, cx);
    }

    pub(super) fn save_session(&mut self, cx: &mut App) {
        if !self.keeps_session {
            return;
        }
        // A clone is not taken up again: its tab is not kept.
        let kept = |tab: &&RepoTab| tab.clone.is_none();
        let before = self.tabs.iter().take(self.active);
        let session = Session {
            active: before.filter(kept).count(),
            tabs: self
                .tabs
                .iter()
                .filter(kept)
                .map(|tab| tab.path.clone())
                .collect(),
        };
        self.change_settings(|settings| settings.session = session, cx);
    }

    /// Number of tabs whose repository has been read.
    pub fn loaded_tabs(&self) -> usize {
        self.tabs.iter().filter(|tab| tab.view.is_some()).count()
    }

    /// Shows the repository at `path` in its tab, new unless it is already open, and remembers it.
    pub fn open_repo(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), OpenError> {
        let repo = GixRepository::open(path)?;
        let path = repo.root();
        self.change_settings(|settings| settings.remember(&path), cx);
        self.error = None;
        if let Some(open) = self.tabs.iter().position(|tab| tab.path == path) {
            self.show_tab(open, window, cx);
            return Ok(());
        }

        let view = Some(self.load_repo(repo, window, cx));
        self.tabs.push(RepoTab {
            path,
            view,
            clone: None,
        });
        self.show_tab(self.tabs.len() - 1, window, cx);
        Ok(())
    }

    /// Starts reading a repository and watching its changes.
    pub(super) fn load_repo(
        &self,
        repo: GixRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<RepoView> {
        let path = repo.root();
        let repo = Arc::new(repo);
        let (changes, feed) = futures::channel::mpsc::unbounded();
        let watcher = (!cx.has_global::<Unwatched>())
            .then(|| {
                RepositoryWatcher::start(&repo, move |change| {
                    let _ = changes.unbounded_send(change);
                })
                .ok()
            })
            .flatten();
        let settings_dir = self.settings_dir.clone();
        let view = cx.new(|cx| RepoView::new(repo, path, &settings_dir, window, cx));
        view.update(cx, |view, cx| view.watch_changes(feed, watcher, cx));
        cx.subscribe_in(
            &view,
            window,
            |workspace, _, event: &RepoEvent, window, cx| match event {
                RepoEvent::OpenRepo(path) => workspace.open_recent(path, window, cx),
                RepoEvent::CloseRepo(path) => workspace.close_repo(path, window, cx),
                RepoEvent::Asks => workspace.on_ask_changed(window, cx),
            },
        )
        .detach();
        view
    }

    /// Opens a repository in a tab, showing the error on the welcome screen if it fails.
    pub fn open_recent(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.open_repo(path, window, cx) {
            self.show_welcome(window, cx);
            self.error = Some(OpenFailure::new(&err));
        }
    }

    /// Repository on screen, if any.
    pub fn active_repo(&self) -> Option<&Entity<RepoView>> {
        self.tabs[self.shown_tab()?].view.as_ref()
    }

    /// Clone on screen, if any.
    pub fn active_clone(&self) -> Option<&Entity<CloneView>> {
        self.tabs[self.shown_tab()?].clone.as_ref()
    }

    /// Position of the tab on screen; `None` on the welcome screen.
    pub fn shown_tab(&self) -> Option<usize> {
        (!self.welcome).then_some(self.active)
    }

    pub(super) fn tab_names(&self) -> Vec<String> {
        let paths: Vec<&Path> = self.tabs.iter().map(|tab| tab.path.as_path()).collect();
        tab_bar::tab_names(&paths)
    }

    /// Names of the tabs, with how far the clones are.
    pub(super) fn tab_titles(&self, cx: &App) -> Vec<String> {
        let names = self.tab_names().into_iter().zip(&self.tabs);
        names
            .map(|(name, tab)| match &tab.clone {
                Some(clone) => clone.read(cx).tab_name(),
                None => name,
            })
            .collect()
    }

    pub(super) fn tab_path(&self, index: usize) -> &Path {
        &self.tabs[index].path
    }

    /// Moves the tab of `path` to `index`, or last when there are fewer tabs; the one shown stays.
    pub(super) fn move_tab(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
        let Some(from) = self.tabs.iter().position(|tab| tab.path == path) else {
            return;
        };
        let active = self.tabs[self.active].path.clone();
        let tab = self.tabs.remove(from);
        self.tabs.insert(index.min(self.tabs.len()), tab);
        self.active = self
            .tabs
            .iter()
            .position(|tab| tab.path == active)
            .unwrap_or(0);
        self.save_session(cx);
        cx.notify();
    }

    pub fn show_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if let Some(clone) = tab.clone.clone() {
            self.active = index;
            self.welcome = false;
            self.save_session(cx);
            clone.update(cx, |clone, cx| clone.take_keyboard(window, cx));
            window.set_window_title(&format!("Fluxio — {}", self.tab_names()[index]));
            cx.notify();
            return;
        }
        let view = match &tab.view {
            Some(view) => view.clone(),
            None => match GixRepository::open(&tab.path) {
                Ok(repo) => self.load_repo(repo, window, cx),
                Err(err) => {
                    self.remove_tab(index, cx);
                    self.show_welcome(window, cx);
                    self.error = Some(OpenFailure::new(&err));
                    return;
                }
            },
        };
        view.update(cx, |view, cx| view.activate(window, cx));
        self.tabs[index].view = Some(view);
        self.active = index;
        self.welcome = false;
        self.save_session(cx);
        window.set_window_title(&format!("Fluxio — {}", self.tab_names()[index]));
        cx.notify();
    }

    /// Gives the keyboard to what is on screen.
    pub(super) fn take_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.active_repo(), self.active_clone()) {
            (Some(view), _) => view.update(cx, |view, cx| view.activate(window, cx)),
            (None, Some(clone)) => clone.update(cx, |clone, cx| clone.take_keyboard(window, cx)),
            (None, None) => self
                .welcome_filter
                .update(cx, |input, cx| input.focus(window, cx)),
        }
    }

    /// Whether the tab waits for an answer to git.
    pub(super) fn is_asking(&self, index: usize, cx: &App) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        tab.view.as_ref().is_some_and(|v| v.read(cx).is_asking())
            || tab.clone.as_ref().is_some_and(|c| c.read(cx).is_asking())
    }

    /// Git asks something in one of the tabs, or does not any more.
    pub(super) fn on_ask_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer_first(window, cx);
        cx.notify();
    }

    /// Gives the keyboard to what git asks, if it is on screen and nothing covers it.
    pub(super) fn answer_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        let is_covered = self.setup.is_some()
            || self.dialog.is_some()
            || self.palette.is_some()
            || self.menu.is_some();
        if is_covered {
            return;
        }
        if let Some(view) = self.active_repo() {
            view.update(cx, |view, cx| view.answer_first(window, cx));
        } else if let Some(clone) = self.active_clone() {
            clone.update(cx, |clone, cx| clone.answer_first(window, cx));
        }
    }

    /// Shows the recent repositories, as a blank tab when others are open.
    pub fn show_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.welcome = true;
        self.error = None;
        self.settings = Settings::load(&self.settings_dir);
        self.welcome_filter.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        window.set_window_title("Fluxio");
        cx.notify();
    }

    /// Closes the tab of the repository at `path`, if one shows it.
    pub fn close_repo(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let same = |tab: &Path| match (tab.canonicalize(), path.canonicalize()) {
            (Ok(tab), Ok(path)) => tab == path,
            _ => tab == path,
        };
        if let Some(index) = self.tabs.iter().position(|tab| same(&tab.path)) {
            self.close_tab(index, window, cx);
        }
    }

    /// Closes a repository; the last one closes the window, unless the welcome screen is shown.
    pub fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let closing = Closing::Tab(self.tabs[index].path.clone());
        if !self.may_close_tab(index, closing, window, cx) {
            return;
        }
        if self.tabs.len() == 1 && !self.welcome {
            // The window may still be drawn once, on the welcome screen.
            self.welcome = true;
            self.remove_tab(index, cx);
            window.remove_window();
            return;
        }
        self.remove_tab(index, cx);
        if self.welcome {
            cx.notify();
        } else {
            self.show_tab(self.active, window, cx);
        }
    }

    pub(super) fn remove_tab(&mut self, index: usize, cx: &mut App) {
        self.tabs.remove(index);
        if index < self.active || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.save_session(cx);
    }

    /// Closes what is on screen: a repository, or the welcome screen.
    pub(super) fn close_shown_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shown_tab() {
            Some(index) => self.close_tab(index, window, cx),
            None if self.tabs.is_empty() => window.remove_window(),
            None => self.show_tab(self.active, window, cx),
        }
    }

    /// Shows the tab `step` places further, going round.
    fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len() as isize;
        if count > 0 {
            let index = (self.active as isize + step).rem_euclid(count);
            self.show_tab(index as usize, window, cx);
        }
    }

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show_welcome(window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_shown_tab(window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(1, window, cx);
    }

    fn on_previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(-1, window, cx);
    }

    fn on_select_tab(&mut self, tab: &SelectTab, window: &mut Window, cx: &mut Context<Self>) {
        let index = match tab.0 {
            LAST_TAB => self.tabs.len().saturating_sub(1),
            index => index,
        };
        self.show_tab(index, window, cx);
    }

    pub fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.change_settings(|settings| settings.forget(path), cx);
        cx.notify();
    }

    /// Asks for a folder, then opens it in a tab.
    pub fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(folder_prompt());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |workspace, window, cx| {
                workspace.open_recent(&path, window, cx)
            });
        })
        .detach();
    }

    pub fn zoom(&self) -> f32 {
        self.settings.zoom
    }

    /// Changes the zoom of this window and saves it.
    fn change_zoom(&mut self, change: fn(&mut Settings), cx: &mut Context<Self>) {
        let zoom = self.settings.zoom;
        let change = |settings: &mut Settings| {
            settings.zoom = zoom;
            change(settings);
        };
        self.change_settings(change, cx);
        cx.notify();
    }

    /// ⌘, or Ctrl, + scroll wheel: up zooms in, down zooms out.
    pub fn wheel_zoom(&mut self, delta_y: f32, cx: &mut Context<Self>) {
        let steps = self.wheel.feed(delta_y);
        let change = if steps > 0 {
            Settings::zoom_in
        } else {
            Settings::zoom_out
        };
        for _ in 0..steps.unsigned_abs() {
            self.change_zoom(change, cx);
        }
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.change_zoom(Settings::zoom_in, cx);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.change_zoom(Settings::zoom_out, cx);
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.change_zoom(Settings::zoom_reset, cx);
    }

    fn on_open_repo(&mut self, _: &OpenRepo, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_open(window, cx);
    }

    fn on_close_window(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        self.close(Closing::Window, window, cx);
    }

    fn on_quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.close(Closing::App, window, cx);
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(BASE_REM * self.settings.zoom));
        sync_placeholder(
            &self.welcome_filter,
            "welcome.filter_placeholder",
            window,
            cx,
        );
        let this = cx.entity().downgrade();
        // Captured before any scrollable child, so that ⌘ or Ctrl + wheel zooms instead of scrolling.
        let wheel_zoom = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.modifiers.secondary(cx) {
                        let delta_y: f32 = event.delta.pixel_delta(px(20.)).y.into();
                        let _ = this.update(cx, |workspace, cx| workspace.wheel_zoom(delta_y, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let content: AnyElement = match (&self.setup, self.active_repo(), self.active_clone()) {
            (Some((setup, _)), ..) => setup.clone().into_any_element(),
            (_, Some(view), _) => view.clone().into_any_element(),
            (_, None, Some(clone)) => clone.clone().into_any_element(),
            (_, None, None) => welcome::render(self, window, cx),
        };
        // A repository tells it itself, under its toolbar.
        let unsaved = match self.setup.is_none() && self.active_repo().is_some() {
            true => None,
            false => shell::unsaved_settings(cx),
        };
        let has_tabs = !self.tabs.is_empty() && self.setup.is_none();
        let tabs = has_tabs.then(|| tab_bar::render(self, cx));
        let header = shell::header(cx);
        let (fill, ink) = match has_tabs {
            true => (header.fill, header.ink),
            false => (None, cx.theme().foreground),
        };
        let pill = self
            .setup
            .is_none()
            .then(|| update_pill::pill(cx))
            .flatten();
        let message = self
            .setup
            .is_none()
            .then(|| update_pill::message(cx))
            .flatten();
        let tabs = match (tabs, pill) {
            (tabs, None) => tabs,
            (tabs, Some(pill)) => {
                let tabs = div().flex_1().min_w_0().children(tabs);
                let row = div().size_full().flex().items_center();
                Some(row.child(tabs).child(pill).into_any_element())
            }
        };
        let strip = match (shell::is_mac(cx), tabs) {
            (true, None) => shell::bare_strip(window, cx),
            (true, Some(tabs)) => Some(shell::top_strip(tabs, ink, window, cx)),
            (false, tabs) => {
                let content = div().size_full().flex().items_center();
                let content = content.child(app_menu::button(self, has_tabs, cx));
                let content = content.child(div().flex_1().min_w_0().children(tabs));
                Some(shell::top_strip(content, ink, window, cx))
            }
        };
        let strip = strip.map(|strip| {
            let strip = div().flex_none().w_full().child(strip);
            strip.when_some(fill, |strip, fill| strip.bg(fill))
        });
        div()
            .size_full()
            .bg(shell::color(cx))
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::on_open_repo))
            .on_action(cx.listener(Self::on_clone_repo))
            .on_action(cx.listener(Self::on_new_repo))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_select_tab))
            .on_action(cx.listener(Self::on_toggle_palette))
            .on_action(cx.listener(Self::on_show_shortcuts))
            .on_action(cx.listener(Self::on_toggle_menu))
            .relative()
            .flex()
            .flex_col()
            .children(strip)
            .children(unsaved)
            .child(div().flex_1().min_h_0().w_full().child(content))
            .children(message)
            .children(self.dialog.as_ref().map(|(dialog, _)| dialog.clone()))
            .children(self.palette.as_ref().map(|open| open.view.clone()))
            .child(wheel_zoom)
    }
}
