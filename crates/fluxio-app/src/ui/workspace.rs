use std::path::{Path, PathBuf};
use std::sync::Arc;

use fluxio_git::{GixRepository, OpenError, RepositoryWatcher};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Context, DispatchPhase, Entity, PathPromptOptions,
    ScrollEvent, Subscription, TitlebarOptions, Window, WindowOptions, canvas, div, prelude::*, px,
};
use rust_i18n::t;

/// Text size at 100 % zoom.
const BASE_REM: f32 = 16.0;

use super::actions::{CloseWindow, OpenRepo, ZoomIn, ZoomOut, ZoomReset};
use super::repo_view::RepoView;
use super::welcome;
use crate::i18n::sync_placeholder;
use crate::settings::{Settings, SettingsDir, WheelZoom, config_dir};

/// Opens a window on the welcome screen, or on `repo` when given.
pub fn open_workspace_window(
    settings_dir: PathBuf,
    repo: Option<PathBuf>,
    cx: &mut App,
) -> gpui_kit::Result<AnyWindowHandle> {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Fluxio".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut workspace = Workspace::new(settings_dir, window, cx);
            if let Some(path) = &repo {
                workspace.open_recent(path, window, cx);
            }
            workspace
        })
    })?;
    Ok(handle)
}

/// Open Repository from a window that is not a workspace (Settings): the folder opens in a new window.
pub fn prompt_open_in_new_window(cx: &mut App) {
    let settings_dir = cx
        .try_global::<SettingsDir>()
        .map_or_else(config_dir, |dir| dir.0.clone());
    let chosen = cx.prompt_for_paths(folder_prompt());
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = cx.update(|cx| open_workspace_window(settings_dir, Some(path), cx));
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

/// Root of a window: the welcome screen, or one open repository.
pub struct Workspace {
    pub(super) settings_dir: PathBuf,
    pub(super) settings: Settings,
    pub(super) welcome_filter: Entity<InputState>,
    pub(super) error: Option<String>,
    wheel: WheelZoom,
    screen: Screen,
    _subscriptions: Vec<Subscription>,
}

enum Screen {
    Welcome,
    Repo(Entity<RepoView>),
}

impl Workspace {
    pub fn new(settings_dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("Fluxio");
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
            screen: Screen::Welcome,
            _subscriptions: vec![
                filter_changes,
                cx.observe_window_appearance(window, |_, _, cx| super::theme::follow_system(cx)),
            ],
        }
    }

    /// Replaces the welcome screen by the repository at `path` and remembers it.
    pub fn open_repo(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), OpenError> {
        let repo = Arc::new(GixRepository::open(path)?);
        let path = repo.root();
        self.settings = Settings::load(&self.settings_dir);
        self.settings.remember(&path);
        let _ = self.settings.save(&self.settings_dir);

        let (changes, feed) = futures::channel::mpsc::unbounded();
        let watcher = RepositoryWatcher::start(&repo, move || {
            let _ = changes.unbounded_send(());
        })
        .ok();
        let settings_dir = self.settings_dir.clone();
        let view = cx.new(|cx| RepoView::new(repo, path, &settings_dir, window, cx));
        view.update(cx, |view, cx| view.watch_changes(feed, watcher, cx));
        self.screen = Screen::Repo(view);
        self.error = None;
        cx.notify();
        Ok(())
    }

    /// Opens a recent repository, showing the error on the welcome screen if it fails.
    pub fn open_recent(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.open_repo(path, window, cx) {
            self.error = Some(err.to_string());
            cx.notify();
        }
    }

    pub fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.settings = Settings::load(&self.settings_dir);
        self.settings.forget(path);
        let _ = self.settings.save(&self.settings_dir);
        cx.notify();
    }

    /// Asks for a folder, then opens it here (welcome screen) or in a new window.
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
                workspace.open_chosen(path, window, cx)
            });
        })
        .detach();
    }

    fn open_chosen(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Welcome) {
            self.open_recent(&path, window, cx);
            return;
        }
        if let Err(err) = open_workspace_window(self.settings_dir.clone(), Some(path), cx) {
            self.error = Some(err.to_string());
        }
    }

    pub fn zoom(&self) -> f32 {
        self.settings.zoom
    }

    /// Applies a zoom change and saves it; the settings are reloaded first so another window's
    /// recent list is not overwritten.
    fn change_zoom(&mut self, change: fn(&mut Settings), cx: &mut Context<Self>) {
        let zoom = self.settings.zoom;
        self.settings = Settings::load(&self.settings_dir);
        self.settings.zoom = zoom;
        change(&mut self.settings);
        let _ = self.settings.save(&self.settings_dir);
        cx.notify();
    }

    /// ⌘ + scroll wheel: up zooms in, down zooms out.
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

    fn on_close_window(&mut self, _: &CloseWindow, window: &mut Window, _: &mut Context<Self>) {
        window.remove_window();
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
        // Captured before any scrollable child, so ⌘ + wheel zooms instead of scrolling.
        let wheel_zoom = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.modifiers.platform {
                        let delta_y: f32 = event.delta.pixel_delta(px(20.)).y.into();
                        let _ = this.update(cx, |workspace, cx| workspace.wheel_zoom(delta_y, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let content: AnyElement = match &self.screen {
            Screen::Welcome => welcome::render(self, window, cx),
            Screen::Repo(view) => view.clone().into_any_element(),
        };
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::on_open_repo))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_close_window))
            .relative()
            .child(content)
            .child(wheel_zoom)
    }
}
