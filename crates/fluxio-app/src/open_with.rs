//! Opens a file of the repository in an editor, its folder in a terminal or in the file manager.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{App, AppContext, Global, OperatingSystem, PathPromptOptions, SharedString};
use rust_i18n::t;

use crate::settings::{Settings, settings_dir};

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

/// An application of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalApp {
    /// What Settings keeps: the name of a known application, the path of another one.
    pub key: String,
    pub name: String,
    path: PathBuf,
}

impl ExternalApp {
    /// An application picked by the user, if it is still there.
    fn at(path: &Path) -> Option<Self> {
        let is_app = path.is_absolute() && path.extension()? == "app" && path.is_dir();
        is_app.then_some(Self {
            key: path.to_str()?.to_owned(),
            name: path.file_stem()?.to_str()?.to_owned(),
            path: path.to_path_buf(),
        })
    }

    pub fn open(&self, target: &Path, cx: &mut App) {
        let open = open_with(cx).open;
        open(&self.path, target, cx);
    }
}

/// Known applications found on this computer.
fn known_apps(kind: AppKind, cx: &App) -> Vec<ExternalApp> {
    let folders = open_with(cx).folders;
    kind.known()
        .iter()
        .filter_map(|&name| {
            let path = folders
                .iter()
                .map(|folder| folder.join(format!("{name}.app")))
                .find(|path| path.is_dir())?;
            Some(ExternalApp {
                key: name.to_owned(),
                name: name.to_owned(),
                path,
            })
        })
        .collect()
}

/// The application chosen in Settings, or the first known one when it is not installed.
pub fn current_app(kind: AppKind, cx: &App) -> Option<ExternalApp> {
    let mut settings = Settings::load(&settings_dir(cx));
    let chosen = kind.chosen(&mut settings).take().unwrap_or_default();
    let mut known = known_apps(kind, cx);
    let index = known
        .iter()
        .position(|app| app.key == chosen || app.path == Path::new(&chosen));
    match index {
        Some(index) => Some(known.swap_remove(index)),
        None => ExternalApp::at(Path::new(&chosen)).or_else(|| known.into_iter().next()),
    }
}

/// The known applications, and the current one when it is another.
pub fn app_choices(kind: AppKind, cx: &App) -> Vec<ExternalApp> {
    let mut apps = known_apps(kind, cx);
    apps.extend(current_app(kind, cx).filter(|current| !apps.contains(current)));
    apps
}

/// Saves the application to use from now on, given by its key.
pub fn change_app(kind: AppKind, key: &str, cx: &mut App) {
    let dir = settings_dir(cx);
    let mut settings = Settings::load(&dir);
    *kind.chosen(&mut settings) = Some(key.to_owned());
    let _ = settings.save(&dir);
    cx.refresh_windows();
}

/// Asks for any application of this computer; anything else is ignored.
pub fn pick_app(kind: AppKind, cx: &mut App) {
    // macOS shows an application as a file.
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t!("settings.apps.choose").into_owned().into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        if let Some(app) = paths.first().and_then(|path| ExternalApp::at(path)) {
            cx.update(|cx| change_app(kind, &app.key, cx));
        }
    })
    .detach();
}

/// Shows a folder, given in full.
type Reveal = Rc<dyn Fn(&Path, &mut App)>;

/// Shows a folder in the file manager; replaced in tests.
#[derive(Clone)]
pub struct FileManager(pub Reveal);

impl Global for FileManager {}

/// Shows a folder where it is, in the file manager of the system.
pub fn reveal(folder: &Path, cx: &mut App) {
    match cx.try_global::<FileManager>().cloned() {
        Some(FileManager(show)) => show(folder, cx),
        None => cx.reveal_path(folder),
    }
}

/// What the entry of a menu that reveals a folder says: the file manager has a name.
pub fn reveal_entry(cx: &App) -> SharedString {
    let entry = match cx.platform_info().os {
        OperatingSystem::Mac => t!("reveal.mac"),
        OperatingSystem::Windows => t!("reveal.windows"),
        _ => t!("reveal.linux"),
    };
    entry.into_owned().into()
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
