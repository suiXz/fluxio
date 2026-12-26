//! Opens a file of the repository in an editor, its folder in a terminal or in the file manager.

use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use fluxio_git::external_tools::{Tool, ToolKind};
use gpui_kit::{App, Global, OperatingSystem, PathPromptOptions, SharedString};
use rust_i18n::t;

use crate::host::apps::{self, AppPlaces, ExternalApp, Launch};
use crate::host::{System, home, tools};
use crate::settings::{Settings, change_settings, settings_dir};

pub use crate::host::apps::AppKind;

/// The application of this kind kept in the settings.
fn chosen(kind: AppKind, settings: &mut Settings) -> &mut Option<String> {
    match kind {
        AppKind::Editor => &mut settings.editor,
        AppKind::Terminal => &mut settings.terminal,
    }
}

/// The applications of this computer, and how they are started. A test only has the ones it makes.
#[derive(Clone)]
pub struct OpenWith {
    places: AppPlaces,
    start: Rc<dyn Fn(Launch)>,
    found: Rc<RefCell<Option<Found>>>,
}

/// What the last search found, good until an application comes or goes.
struct Found {
    language: String,
    changed: Vec<Option<SystemTime>>,
    editors: Vec<ExternalApp>,
    terminals: Vec<ExternalApp>,
}

impl Global for OpenWith {}

impl OpenWith {
    pub fn new(places: AppPlaces, start: impl Fn(Launch) + 'static) -> Self {
        Self {
            places,
            start: Rc::new(start),
            found: Rc::default(),
        }
    }

    /// The applications installed for the user of this computer.
    pub fn here() -> Self {
        let variable = |name: &str| std::env::var_os(name);
        let places = AppPlaces::usual(System::HERE, &home().unwrap_or_default(), variable);
        Self::new(places, apps::start)
    }

    fn known(&self, kind: AppKind) -> Vec<ExternalApp> {
        let language = rust_i18n::locale().to_string();
        let changed = self.places.changed();
        let mut found = self.found.borrow_mut();
        let last = found.take();
        let last = last.filter(|last| last.language == language && last.changed == changed);
        let last = found.insert(last.unwrap_or_else(|| Found {
            editors: self.places.find(AppKind::Editor, &language),
            terminals: self.places.find(AppKind::Terminal, &language),
            language,
            changed,
        }));
        match kind {
            AppKind::Editor => last.editors.clone(),
            AppKind::Terminal => last.terminals.clone(),
        }
    }
}

/// Known applications found on this computer.
fn known_apps(kind: AppKind, cx: &App) -> Vec<ExternalApp> {
    let open_with = cx.try_global::<OpenWith>();
    open_with.map_or_else(Vec::new, |open_with| open_with.known(kind))
}

/// The tools for diffs or conflicts found on this computer.
pub(crate) fn known_tools(kind: ToolKind, cx: &App) -> Vec<Tool> {
    let open_with = cx.try_global::<OpenWith>();
    open_with.map_or_else(Vec::new, |open_with| tools::find(&open_with.places, kind))
}

/// An application picked by the user, if it is still there.
fn picked_app(kind: AppKind, path: &Path, cx: &App) -> Option<ExternalApp> {
    cx.try_global::<OpenWith>()?.places.picked(kind, path)
}

impl ExternalApp {
    /// Opens a file or a folder, given in full.
    pub fn open(&self, target: &Path, cx: &App) {
        if let Some(open_with) = cx.try_global::<OpenWith>() {
            (open_with.start)(self.launch(target));
        }
    }
}

/// The application chosen in Settings, or the first known one when it is not installed.
pub fn current_app(kind: AppKind, cx: &App) -> Option<ExternalApp> {
    let mut settings = Settings::load(&settings_dir(cx));
    let kept = chosen(kind, &mut settings).take().unwrap_or_default();
    let mut known = known_apps(kind, cx);
    match known.iter().position(|app| app.is(&kept)) {
        Some(index) => Some(known.swap_remove(index)),
        None => picked_app(kind, Path::new(&kept), cx).or_else(|| known.into_iter().next()),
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
    let (dir, app) = (settings_dir(cx), Some(key.to_owned()));
    change_settings(&dir, |settings| *chosen(kind, settings) = app, cx);
    cx.refresh_windows();
}

/// Asks for any application of this computer; anything else is ignored.
pub fn pick_app(kind: AppKind, cx: &mut App) {
    // An application is a file everywhere: macOS shows its folder as one.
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
        cx.update(|cx| {
            let app = paths.first().and_then(|path| picked_app(kind, path, cx));
            if let Some(app) = app {
                change_app(kind, &app.key, cx);
            }
        });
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
