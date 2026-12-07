//! Opens a file of the repository in an editor, or its folder in a terminal.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{App, AppContext, Global};

use crate::settings::{Settings, SettingsDir, config_dir};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKind {
    Editor,
    Terminal,
}

impl AppKind {
    /// Known applications; the first one installed is used until the user picks one.
    fn known(self) -> &'static [&'static str] {
        match self {
            AppKind::Editor => &[
                "PhpStorm",
                "WebStorm",
                "IntelliJ IDEA",
                "PyCharm",
                "GoLand",
                "RustRover",
                "CLion",
                "RubyMine",
                "Zed",
                "Cursor",
                "Visual Studio Code",
                "Sublime Text",
                "Nova",
                "BBEdit",
                "TextEdit",
            ],
            AppKind::Terminal => &["iTerm", "Ghostty", "Warp", "Terminal"],
        }
    }

    fn chosen(self, settings: &mut Settings) -> &mut Option<String> {
        match self {
            AppKind::Editor => &mut settings.editor,
            AppKind::Terminal => &mut settings.terminal,
        }
    }
}

/// Opens a path with an application, both given in full.
type Open = Rc<dyn Fn(&Path, &Path, &mut App)>;

/// Where applications are installed and how they are launched; replaced in tests.
#[derive(Clone)]
pub struct OpenWith {
    pub folders: Vec<PathBuf>,
    pub open: Open,
}

impl Global for OpenWith {}

impl Default for OpenWith {
    fn default() -> Self {
        let mut folders = Vec::new();
        if cfg!(target_os = "macos") {
            folders.push(PathBuf::from("/Applications"));
            folders.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join("Applications")));
            folders.push("/System/Applications".into());
            folders.push("/System/Applications/Utilities".into());
        }
        Self {
            folders,
            open: Rc::new(launch),
        }
    }
}

/// Always names the application: macOS alone could run a script instead of showing it.
fn launch(app: &Path, target: &Path, cx: &mut App) {
    let mut command = std::process::Command::new("/usr/bin/open");
    command.arg("-a").arg(app).arg(target);
    cx.background_spawn(async move {
        let _ = command.status();
    })
    .detach();
}

fn open_with(cx: &App) -> OpenWith {
    cx.try_global::<OpenWith>().cloned().unwrap_or_default()
}

fn settings_dir(cx: &App) -> PathBuf {
    cx.try_global::<SettingsDir>()
        .map_or_else(config_dir, |dir| dir.0.clone())
}

/// An application of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalApp {
    pub name: &'static str,
    path: PathBuf,
}

impl ExternalApp {
    pub fn open(&self, target: &Path, cx: &mut App) {
        let open = open_with(cx).open;
        open(&self.path, target, cx);
    }
}

pub fn installed_apps(kind: AppKind, cx: &App) -> Vec<ExternalApp> {
    let folders = open_with(cx).folders;
    kind.known()
        .iter()
        .filter_map(|name| {
            let path = folders
                .iter()
                .map(|folder| folder.join(format!("{name}.app")))
                .find(|path| path.is_dir())?;
            Some(ExternalApp { name, path })
        })
        .collect()
}

/// The application chosen in Settings, or the first known one when it is not installed.
pub fn current_app(kind: AppKind, cx: &App) -> Option<ExternalApp> {
    let mut settings = Settings::load(&settings_dir(cx));
    let chosen = kind.chosen(&mut settings).take();
    let mut apps = installed_apps(kind, cx);
    let index = apps
        .iter()
        .position(|app| Some(app.name) == chosen.as_deref())
        .unwrap_or(0);
    (index < apps.len()).then(|| apps.swap_remove(index))
}

/// Saves the application to use from now on.
pub fn change_app(kind: AppKind, name: &str, cx: &mut App) {
    let dir = settings_dir(cx);
    let mut settings = Settings::load(&dir);
    *kind.chosen(&mut settings) = Some(name.to_owned());
    let _ = settings.save(&dir);
    cx.refresh_windows();
}

/// Whether a path read from git stays inside the repository.
fn stays_inside(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// The file on disk for a path of the repository, if it is still there.
pub fn working_file(root: &Path, path: &str) -> Option<PathBuf> {
    let file = root.join(path);
    (stays_inside(Path::new(path)) && file.is_file()).then_some(file)
}

/// Closest folder of the file that still exists, up to the root of the repository.
pub fn containing_folder(root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if !stays_inside(path) {
        return root.to_path_buf();
    }
    path.ancestors()
        .skip(1)
        .map(|folder| root.join(folder))
        .find(|folder| folder.is_dir())
        .map_or_else(
            || root.to_path_buf(),
            |folder| folder.components().collect(),
        )
}
