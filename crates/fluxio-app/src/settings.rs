use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluxio_git::actions::{MergeMode, PullMode};
use gpui_kit::{App, Global};

use crate::host::{self, System};
use crate::keeping::Place;
use crate::model::column_widths::ColumnWidths;
use crate::model::focus::GraphFocus;
use crate::model::skin::{GALET, LAGON, RECIF, Skin};
use crate::profiles::{Profile, ProfileId};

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
    /// Repositories kept above the recent ones, in the order the user chose.
    pub favorites: Vec<PathBuf>,
    pub zoom: f32,
    pub columns: Columns,
    pub column_widths: ColumnWidths,
    /// Height of the terminal; `None` until the user changes it.
    pub terminal_height: Option<f32>,
    pub language: Language,
    pub appearance: Appearance,
    pub theme: SkinName,
    pub diff_layout: DiffLayout,
    /// Long lines of a diff go on below, instead of being cut.
    pub diff_wrap: bool,
    /// A diff shows the whole file, not only what is around the changes.
    pub diff_whole_file: bool,
    pub file_layout: FileLayout,
    /// Applications files and folders are opened with; `None` until the user picks one.
    pub editor: Option<String>,
    pub terminal: Option<String>,
    /// Applications that show diffs and conflicts, by the name git gives them: empty for none,
    /// `None` until the user picks one.
    pub diff_tool: Option<String>,
    pub merge_tool: Option<String>,
    /// A file can be written in place of its diff.
    pub edits_files: bool,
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
    /// Repositories where a pull by rebase takes the local merges apart without asking.
    pub flat_pulls: BTreeSet<PathBuf>,
    /// How each repository merges from the graph, as given by `MergeMode::code`, when not the default.
    pub merge_modes: BTreeMap<PathBuf, String>,
    /// In each repository, the branches pushed to one of another name, such as "origin/main".
    pub push_destinations: BTreeMap<PathBuf, BTreeMap<String, String>>,
    /// Full name of the branch kept in the first column of each graph.
    pub pinned_branches: BTreeMap<PathBuf, String>,
    /// The graphs reduced to the current branch and its base, and the bases chosen.
    pub graph_focus: BTreeMap<PathBuf, GraphFocus>,
    /// The branch under the pointer does not dim the other ones.
    pub hover_dims_nothing: bool,
    /// Repositories where a new tag is pushed at once.
    pub tag_pushes: BTreeSet<PathBuf>,
    /// A new worktree does not open in a tab.
    pub worktrees_stay_closed: bool,
    /// How much of the desktop shows through the frame, in percent; `None` as the theme wants.
    pub transparency: Option<u8>,
    /// What is kept in the vault of the system, never the secrets themselves.
    pub kept_logins: Vec<Place>,
    /// The last choice for what the user types: kept, or not.
    pub keeps_logins: bool,
    /// Submodules follow the parent after a checkout, a pull, a merge or a rebase.
    pub update_submodules_automatically: bool,
    /// The remote branches that are gone from the server stay in the lists.
    pub keeps_gone_branches: bool,
    /// How often the repository on screen is fetched by itself.
    pub auto_fetch: AutoFetch,
    /// Repositories where it never is.
    pub auto_fetch_off: BTreeSet<PathBuf>,
    /// The user knows that Fluxio can do it.
    pub auto_fetch_told: bool,
    /// Repositories, by the folder of git that their worktrees share, whose user has said whether
    /// they want a commit-graph.
    pub commit_graph_told: BTreeSet<PathBuf>,
    /// The scripts of the hooks that each repository brings, as they were last told of.
    pub known_hooks: BTreeMap<PathBuf, BTreeMap<String, String>>,
    /// The profile that is what git has everywhere: only its label and its folders are used.
    pub default_profile: Profile,
    /// The other ones.
    pub profiles: Vec<Profile>,
    /// The profile each repository took; the default one when it was kept on purpose.
    pub repo_profiles: BTreeMap<PathBuf, ProfileId>,
    /// Repositories that commit with another profile than the one of their folder, on purpose.
    pub profile_confirmed: BTreeSet<PathBuf>,
    pub updates: UpdateMode,
    /// When a version was last looked for, in seconds since 1970.
    pub update_checked: Option<i64>,
    /// The version the user does not want to hear about.
    pub update_skipped: Option<String>,
    /// The version that ran last.
    pub last_version: Option<String>,
    /// What a newer Fluxio added, kept as it is for the day it is used again.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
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
            favorites: Vec::new(),
            zoom: 1.0,
            columns: Columns::default(),
            column_widths: ColumnWidths::default(),
            terminal_height: None,
            language: Language::default(),
            appearance: Appearance::default(),
            theme: SkinName::default(),
            diff_layout: DiffLayout::default(),
            diff_wrap: false,
            diff_whole_file: false,
            file_layout: FileLayout::default(),
            editor: None,
            terminal: None,
            diff_tool: None,
            merge_tool: None,
            edits_files: true,
            git: None,
            welcomed: false,
            session: Session::default(),
            clone_folder: None,
            hidden_refs: BTreeMap::new(),
            drafts: BTreeMap::new(),
            pull_modes: BTreeMap::new(),
            flat_pulls: BTreeSet::new(),
            merge_modes: BTreeMap::new(),
            push_destinations: BTreeMap::new(),
            pinned_branches: BTreeMap::new(),
            graph_focus: BTreeMap::new(),
            hover_dims_nothing: false,
            tag_pushes: BTreeSet::new(),
            worktrees_stay_closed: false,
            transparency: None,
            kept_logins: Vec::new(),
            keeps_logins: true,
            known_hooks: BTreeMap::new(),
            update_submodules_automatically: false,
            keeps_gone_branches: false,
            auto_fetch: AutoFetch::default(),
            auto_fetch_off: BTreeSet::new(),
            auto_fetch_told: false,
            commit_graph_told: BTreeSet::new(),
            default_profile: Profile::default(),
            profiles: Vec::new(),
            repo_profiles: BTreeMap::new(),
            profile_confirmed: BTreeSet::new(),
            updates: UpdateMode::default(),
            update_checked: None,
            update_skipped: None,
            last_version: None,
            other: serde_json::Map::new(),
        }
    }
}

/// What Fluxio does by itself about its next version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    /// Looks once a day, receives what it finds, and asks to restart.
    #[default]
    Automatic,
    /// Looks once a day, and tells.
    Tell,
    /// Never connects by itself.
    Manual,
}

impl UpdateMode {
    pub const ALL: [UpdateMode; 3] = [UpdateMode::Automatic, UpdateMode::Tell, UpdateMode::Manual];
}

/// How often Fluxio fetches by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AutoFetch {
    #[default]
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "5 min")]
    Five,
    #[serde(rename = "10 min")]
    Ten,
    #[serde(rename = "30 min")]
    Thirty,
    #[serde(rename = "60 min")]
    Hour,
}

impl AutoFetch {
    pub const ALL: [AutoFetch; 5] = [
        AutoFetch::Off,
        AutoFetch::Five,
        AutoFetch::Ten,
        AutoFetch::Thirty,
        AutoFetch::Hour,
    ];
    /// What the first launch suggests.
    pub const PROPOSED: AutoFetch = AutoFetch::Ten;

    pub fn minutes(self) -> Option<i64> {
        match self {
            AutoFetch::Off => None,
            AutoFetch::Five => Some(5),
            AutoFetch::Ten => Some(10),
            AutoFetch::Thirty => Some(30),
            AutoFetch::Hour => Some(60),
        }
    }
}

/// Interface language; English unless the user picks another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

    /// Whether a day can also be typed as `24/12/2026`; `2026-12-24` works in every language.
    pub fn day_first(self) -> bool {
        match self {
            Language::En => false,
            Language::Fr => true,
        }
    }
}

/// Light or dark colors; follows macOS unless the user picks one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
}

/// The look of Fluxio, in light and in dark; its name is the same in every language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

    pub fn skin(self) -> &'static Skin {
        match self {
            SkinName::Lagon => &LAGON,
            SkinName::Galet => &GALET,
            SkinName::Recif => &RECIF,
        }
    }
}

/// How a file diff is laid out: one column, or old and new side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffLayout {
    #[default]
    Unified,
    Split,
}

/// How the changed files are laid out: one list, or their folders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileLayout {
    #[default]
    List,
    Tree,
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
        self.flat_pulls.remove(repo);
        self.merge_modes.remove(repo);
        self.push_destinations.remove(repo);
        self.pinned_branches.remove(repo);
        self.graph_focus.remove(repo);
        self.tag_pushes.remove(repo);
        self.auto_fetch_off.remove(repo);
        self.commit_graph_told.remove(&repo.join(".git"));
        self.repo_profiles.remove(repo);
        self.profile_confirmed.remove(repo);
    }

    /// Keeps this branch in the first column of the graph of `repo`, or none.
    pub fn pin_branch(&mut self, repo: &Path, branch: Option<String>) {
        match branch {
            Some(branch) => self.pinned_branches.insert(repo.to_path_buf(), branch),
            None => self.pinned_branches.remove(repo),
        };
    }

    /// Keeps how the graph of `repo` is reduced.
    pub fn focus_graph(&mut self, repo: &Path, focus: GraphFocus) {
        if focus == GraphFocus::default() {
            self.graph_focus.remove(repo);
        } else {
            self.graph_focus.insert(repo.to_path_buf(), focus);
        }
    }

    pub fn is_favorite(&self, repo: &Path) -> bool {
        self.favorites.iter().any(|path| path == repo)
    }

    /// Adds `repo` after the other favorites.
    pub fn add_favorite(&mut self, repo: &Path) {
        if !self.is_favorite(repo) {
            self.favorites.push(repo.to_path_buf());
        }
    }

    /// Puts `repo` back among the recent repositories, even when it had left them.
    pub fn remove_favorite(&mut self, repo: &Path) {
        if !self.is_favorite(repo) {
            return;
        }
        self.favorites.retain(|path| path != repo);
        if !self.recent.iter().any(|path| path == repo) {
            self.remember(repo);
        }
    }

    /// Moves a favorite to `index`, or last when there are fewer of them.
    pub fn move_favorite(&mut self, repo: &Path, index: usize) {
        let Some(from) = self.favorites.iter().position(|path| path == repo) else {
            return;
        };
        let path = self.favorites.remove(from);
        self.favorites.insert(index.min(self.favorites.len()), path);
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

    /// Whether a pull by rebase takes the local merges of `repo` apart without asking.
    pub fn pulls_flat(&self, repo: &Path) -> bool {
        self.flat_pulls.contains(repo)
    }

    pub fn set_pulls_flat(&mut self, repo: &Path, flat: bool) {
        match flat {
            true => self.flat_pulls.insert(repo.to_path_buf()),
            false => self.flat_pulls.remove(repo),
        };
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

    /// The branch of another name the user chose to push `branch` to.
    pub fn push_destination(&self, repo: &Path, branch: &str) -> Option<&str> {
        let chosen = self.push_destinations.get(repo)?.get(branch)?;
        Some(chosen.as_str())
    }

    pub fn set_push_destination(&mut self, repo: &Path, branch: &str, name: Option<String>) {
        let chosen = self.push_destinations.entry(repo.to_path_buf());
        let chosen = chosen.or_default();
        match name {
            Some(name) => chosen.insert(branch.to_owned(), name),
            None => chosen.remove(branch),
        };
        if chosen.is_empty() {
            self.push_destinations.remove(repo);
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

impl Global for SettingsDir {}

pub fn settings_dir(cx: &App) -> PathBuf {
    cx.try_global::<SettingsDir>()
        .map_or_else(config_dir, |dir| dir.0.clone())
}

/// Whether files are edited here, for the screens that ask at each frame.
struct EditsFiles(bool);

impl Global for EditsFiles {}

pub fn edits_files(cx: &App) -> bool {
    cx.try_global::<EditsFiles>().is_none_or(|edits| edits.0)
}

pub fn set_edits_files(edits: bool, cx: &mut App) {
    cx.set_global(EditsFiles(edits));
}

/// Why the last change could not be saved; `None` as soon as one is.
struct SaveFailure(Option<String>);

impl Global for SaveFailure {}

pub fn save_failure(cx: &App) -> Option<&str> {
    cx.try_global::<SaveFailure>()?.0.as_deref()
}

/// Changes the settings kept in `dir`, read again first: another window may have changed them.
/// The change is returned even when it cannot be saved, which every window then tells.
pub fn change_settings(dir: &Path, change: impl FnOnce(&mut Settings), cx: &mut App) -> Settings {
    let before = Settings::load(dir);
    let mut settings = before.clone();
    change(&mut settings);
    if settings == before {
        return settings;
    }
    let failure = settings.save(dir).err().map(|err| err.to_string());
    if failure.as_deref() != save_failure(cx) {
        cx.set_global(SaveFailure(failure));
        cx.refresh_windows();
    }
    settings
}

/// Where Fluxio keeps its settings.
pub fn config_dir() -> PathBuf {
    let home = host::home().unwrap_or_default();
    System::HERE.config_dir(&home, |name| std::env::var_os(name))
}

/// Turns scroll-wheel distance into zoom steps (positive: zoom in).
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
