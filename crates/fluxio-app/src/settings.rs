use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluxio_git::actions::{MergeMode, PullMode};

use crate::model::column_widths::ColumnWidths;
use crate::model::skin::{GALET, LAGON, RECIF, Skin};

const FILE: &str = "settings.json";
const MAX_RECENT: usize = 15;
const ZOOM_STEP: f32 = 0.1;
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 2.0;
/// Wheel distance, in pixels, for one zoom step.
const WHEEL_STEP: f32 = 40.0;

/// User preferences kept between launches; a field missing from the file takes its default.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent: Vec<PathBuf>,
    pub zoom: f32,
    pub columns: Columns,
    pub column_widths: ColumnWidths,
    #[serde(deserialize_with = "lenient_language")]
    pub language: Language,
    #[serde(deserialize_with = "lenient_appearance")]
    pub appearance: Appearance,
    #[serde(deserialize_with = "lenient_theme")]
    pub theme: SkinName,
    #[serde(deserialize_with = "lenient_diff_layout")]
    pub diff_layout: DiffLayout,
    /// Applications files and folders are opened with; `None` until the user picks one.
    pub editor: Option<String>,
    pub terminal: Option<String>,
    /// Program that acts on repositories; `None` until the user picks one.
    pub git: Option<PathBuf>,
    /// The first launch screen was shown and left.
    pub welcomed: bool,
    pub session: Session,
    /// Where the last repository was cloned.
    pub clone_folder: Option<PathBuf>,
    /// Refs hidden from the graph of each repository, as given by `RepoSnapshot::hidden_keys`.
    pub hidden_refs: BTreeMap<PathBuf, BTreeSet<String>>,
    /// Commit message being written in each repository.
    pub drafts: BTreeMap<PathBuf, Draft>,
    /// How each repository pulls, as given by `PullMode::code`, when it is not the default.
    pub pull_modes: BTreeMap<PathBuf, String>,
    /// How each repository merges from the graph, as given by `MergeMode::code`, when not the default.
    pub merge_modes: BTreeMap<PathBuf, String>,
    /// Repositories where a new tag is pushed at once.
    pub tag_pushes: BTreeSet<PathBuf>,
    /// A new worktree does not open in a tab.
    pub worktrees_stay_closed: bool,
    /// How much of the desktop shows through the frame, in percent; `None` as the theme wants.
    pub transparency: Option<u8>,
    /// Submodules follow the parent after a checkout, a pull, a merge or a rebase.
    pub update_submodules_automatically: bool,
}

/// A commit message that is not committed yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Draft {
    pub title: String,
    pub body: String,
}

/// Repositories open in tabs, to find them again at the next launch.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<PathBuf>,
    /// Position of the tab shown.
    pub active: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            zoom: 1.0,
            columns: Columns::default(),
            column_widths: ColumnWidths::default(),
            language: Language::default(),
            appearance: Appearance::default(),
            theme: SkinName::default(),
            diff_layout: DiffLayout::default(),
            editor: None,
            terminal: None,
            git: None,
            welcomed: false,
            session: Session::default(),
            clone_folder: None,
            hidden_refs: BTreeMap::new(),
            drafts: BTreeMap::new(),
            pull_modes: BTreeMap::new(),
            merge_modes: BTreeMap::new(),
            tag_pushes: BTreeSet::new(),
            worktrees_stay_closed: false,
            transparency: None,
            update_submodules_automatically: false,
        }
    }
}

/// Interface language; English unless the user picks another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Fr,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::En, Language::Fr];

    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Fr => "fr",
        }
    }

    pub fn from_code(code: &str) -> Option<Language> {
        Language::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// The language's name written in that language.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Fr => "Français",
        }
    }
}

/// Light or dark colors; follows macOS unless the user picks one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn code(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn from_code(code: &str) -> Option<Appearance> {
        Appearance::ALL
            .into_iter()
            .find(|appearance| appearance.code() == code)
    }
}

/// The look of Fluxio, in light and in dark; its name is the same in every language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinName {
    #[default]
    Lagon,
    Galet,
    Recif,
}

impl SkinName {
    pub const ALL: [SkinName; 3] = [SkinName::Lagon, SkinName::Galet, SkinName::Recif];

    pub fn code(self) -> &'static str {
        match self {
            SkinName::Lagon => "lagon",
            SkinName::Galet => "galet",
            SkinName::Recif => "recif",
        }
    }

    pub fn from_code(code: &str) -> Option<SkinName> {
        SkinName::ALL.into_iter().find(|name| name.code() == code)
    }

    pub fn skin(self) -> &'static Skin {
        match self {
            SkinName::Lagon => &LAGON,
            SkinName::Galet => &GALET,
            SkinName::Recif => &RECIF,
        }
    }
}

/// An unknown or malformed theme gives Lagon without losing the other settings.
fn lenient_theme<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<SkinName, D::Error> {
    let value: serde_json::Value = serde::Deserialize::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(SkinName::from_code)
        .unwrap_or_default())
}

/// An unknown or malformed appearance follows the system without losing the other settings.
fn lenient_appearance<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Appearance, D::Error> {
    let value: serde_json::Value = serde::Deserialize::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(Appearance::from_code)
        .unwrap_or_default())
}

/// An unknown or malformed language gives English without losing the other settings.
fn lenient_language<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Language, D::Error> {
    let value: serde_json::Value = serde::Deserialize::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(Language::from_code)
        .unwrap_or_default())
}

/// How a file diff is laid out: one column, or old and new side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffLayout {
    #[default]
    Unified,
    Split,
}

impl DiffLayout {
    pub fn from_code(code: &str) -> Option<DiffLayout> {
        match code {
            "unified" => Some(DiffLayout::Unified),
            "split" => Some(DiffLayout::Split),
            _ => None,
        }
    }
}

/// An unknown or malformed layout gives the unified diff without losing the other settings.
fn lenient_diff_layout<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<DiffLayout, D::Error> {
    let value: serde_json::Value = serde::Deserialize::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(DiffLayout::from_code)
        .unwrap_or_default())
}

/// Optional columns of the commit list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Author,
    Date,
    Sha,
}

/// Which optional columns are shown; branch, graph and message always are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Columns {
    pub author: bool,
    pub date: bool,
    pub sha: bool,
}

impl Columns {
    pub fn shows(&self, column: Column) -> bool {
        match column {
            Column::Author => self.author,
            Column::Date => self.date,
            Column::Sha => self.sha,
        }
    }

    pub fn toggle(&mut self, column: Column) {
        let shown = match column {
            Column::Author => &mut self.author,
            Column::Date => &mut self.date,
            Column::Sha => &mut self.sha,
        };
        *shown = !*shown;
    }
}

impl Settings {
    /// A missing or unreadable file gives the defaults.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes a temporary file then renames it, so a crash never leaves half a file.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let temp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, dir.join(FILE))
    }

    pub fn remember(&mut self, repo: &Path) {
        self.recent.retain(|path| path != repo);
        self.recent.insert(0, repo.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    pub fn forget(&mut self, repo: &Path) {
        self.recent.retain(|path| path != repo);
        self.hidden_refs.remove(repo);
        self.drafts.remove(repo);
        self.pull_modes.remove(repo);
        self.merge_modes.remove(repo);
        self.tag_pushes.remove(repo);
    }

    /// Whether a new tag of `repo` is pushed at once; not at first.
    pub fn pushes_new_tags(&self, repo: &Path) -> bool {
        self.tag_pushes.contains(repo)
    }

    pub fn set_pushes_new_tags(&mut self, repo: &Path, push: bool) {
        match push {
            true => self.tag_pushes.insert(repo.to_path_buf()),
            false => self.tag_pushes.remove(repo),
        };
    }

    /// An unknown value pulls as at first.
    pub fn pull_mode(&self, repo: &Path) -> PullMode {
        let code = self.pull_modes.get(repo);
        code.and_then(|code| PullMode::from_code(code))
            .unwrap_or_default()
    }

    pub fn set_pull_mode(&mut self, repo: &Path, mode: PullMode) {
        if mode == PullMode::default() {
            self.pull_modes.remove(repo);
        } else {
            self.pull_modes
                .insert(repo.to_path_buf(), mode.code().to_owned());
        }
    }

    /// An unknown value merges as at first.
    pub fn merge_mode(&self, repo: &Path) -> MergeMode {
        let code = self.merge_modes.get(repo);
        code.and_then(|code| MergeMode::from_code(code))
            .unwrap_or_default()
    }

    pub fn set_merge_mode(&mut self, repo: &Path, mode: MergeMode) {
        if mode == MergeMode::default() {
            self.merge_modes.remove(repo);
        } else {
            self.merge_modes
                .insert(repo.to_path_buf(), mode.code().to_owned());
        }
    }

    /// Replaces the commit message being written in `repo`.
    pub fn keep_draft(&mut self, repo: &Path, draft: Draft) {
        if draft == Draft::default() {
            self.drafts.remove(repo);
        } else {
            self.drafts.insert(repo.to_path_buf(), draft);
        }
    }

    /// Replaces the refs hidden from the graph of `repo`.
    pub fn hide_refs(&mut self, repo: &Path, hidden: BTreeSet<String>) {
        if hidden.is_empty() {
            self.hidden_refs.remove(repo);
        } else {
            self.hidden_refs.insert(repo.to_path_buf(), hidden);
        }
    }

    pub fn zoom_in(&mut self) {
        self.set_zoom(self.zoom + ZOOM_STEP);
    }

    pub fn zoom_out(&mut self) {
        self.set_zoom(self.zoom - ZOOM_STEP);
    }

    pub fn zoom_reset(&mut self) {
        self.zoom = 1.0;
    }

    fn set_zoom(&mut self, zoom: f32) {
        self.zoom = ((zoom * 10.0).round() / 10.0).clamp(ZOOM_MIN, ZOOM_MAX);
    }
}

/// Folder of `settings.json`, shared by the app-wide commands.
pub struct SettingsDir(pub PathBuf);

impl gpui_kit::Global for SettingsDir {}

pub fn settings_dir(cx: &gpui_kit::App) -> PathBuf {
    cx.try_global::<SettingsDir>()
        .map_or_else(config_dir, |dir| dir.0.clone())
}

/// Where Fluxio keeps its settings.
pub fn config_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/Fluxio");
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("fluxio")
}

/// Turns ⌘ + scroll-wheel distance into zoom steps (positive: zoom in).
#[derive(Debug, Default)]
pub struct WheelZoom {
    pending: f32,
}

impl WheelZoom {
    pub fn feed(&mut self, delta_y: f32) -> i32 {
        self.pending += delta_y;
        let steps = (self.pending / WHEEL_STEP).trunc();
        self.pending -= steps * WHEEL_STEP;
        steps as i32
    }
}
