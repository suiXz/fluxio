//! The git program that acts on repositories: those found on this computer, and the chosen one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fluxio_git::programs::{self, GitLfs, GitProgram, GitPrograms, TerminalEnv, is_bundled};
use gpui_kit::{App, AppContext, Global, PathPromptOptions, Task};
use rust_i18n::t;

use crate::settings::{Settings, change_settings, settings_dir};
use crate::tool_choice::read_tools;

type Find = Arc<dyn Fn(Option<&Path>) -> GitPrograms + Send + Sync>;
type Check = Arc<dyn Fn(&Path) -> Option<GitProgram> + Send + Sync>;

/// How git programs are looked for; replaced in tests.
#[derive(Clone)]
pub struct GitSearch {
    pub find: Find,
    pub check: Check,
}

impl Global for GitSearch {}

impl Default for GitSearch {
    fn default() -> Self {
        Self {
            find: Arc::new(programs::find_all),
            check: Arc::new(programs::check_program),
        }
    }
}

/// What the last search found.
#[derive(Clone, Default)]
pub struct KnownGits {
    /// `None` until a first search has ended.
    found: Option<GitPrograms>,
    searching: bool,
    /// File picked by the user that is not git.
    pub refused: Option<PathBuf>,
}

impl Global for KnownGits {}

impl KnownGits {
    /// `None` while the first search is running.
    pub fn programs(&self) -> Option<&[GitProgram]> {
        self.found.as_ref().map(|found| found.programs.as_slice())
    }

    /// Whether no git is installed: Fluxio uses the one it comes with.
    pub fn only_bundled(&self) -> bool {
        let programs = self.programs().unwrap_or_default();
        !programs.is_empty() && programs.iter().all(|program| is_bundled(&program.path))
    }

    pub fn lfs(&self) -> Option<&GitLfs> {
        self.found.as_ref()?.lfs.as_ref()
    }

    /// What programs are given, once a search has ended.
    pub(crate) fn env(&self) -> Option<TerminalEnv> {
        self.found.as_ref().map(|found| found.env.clone())
    }

    /// Whether a search has ended without any Git LFS.
    pub fn lacks_lfs(&self) -> bool {
        self.found.as_ref().is_some_and(|found| found.lfs.is_none())
    }

    pub fn is_terminal(&self, program: &GitProgram) -> bool {
        let found = self.found.as_ref();
        found.is_some_and(|found| found.terminal.as_ref() == Some(&program.path))
    }
}

pub fn known_gits(cx: &App) -> KnownGits {
    cx.try_global::<KnownGits>().cloned().unwrap_or_default()
}

fn update(cx: &mut App, change: impl FnOnce(&mut KnownGits)) {
    change(cx.default_global::<KnownGits>());
    cx.refresh_windows();
}

/// Looks for git in the background, unless it was already done.
pub fn find_gits(cx: &mut App) {
    if known_gits(cx).found.is_none() {
        search_again(cx);
    }
}

/// Looks for git in the background, one search at a time.
pub fn search_again(cx: &mut App) {
    if known_gits(cx).searching {
        return;
    }
    update(cx, |known| known.searching = true);
    let search = cx.try_global::<GitSearch>().cloned().unwrap_or_default();
    let picked = Settings::load(&settings_dir(cx)).git;
    let task = cx.background_spawn(async move { (search.find)(picked.as_deref()) });
    cx.spawn(async move |cx| {
        let found = task.await;
        cx.update(|cx| {
            update(cx, |known| {
                known.searching = false;
                known.found = Some(found);
            });
            read_tools(cx);
        });
    })
    .detach();
}

/// Whether the terminal looks for programs in this folder; `None` until it is known.
pub fn terminal_finds(folder: &Path, cx: &App) -> Option<bool> {
    let path = known_gits(cx).found?.env.path?;
    Some(std::env::split_paths(&path).any(|place| place == folder))
}

/// The git chosen by the user, or the first one found when it is gone.
pub fn current_git(cx: &App) -> Option<GitProgram> {
    let chosen = Settings::load(&settings_dir(cx)).git;
    let known = known_gits(cx);
    let programs = known.programs()?;
    let bundled = chosen.as_deref().is_some_and(is_bundled);
    let current = programs
        .iter()
        // The app may have moved since its git was chosen.
        .find(|p| Some(&p.path) == chosen.as_ref() || bundled && is_bundled(&p.path));
    current.or(programs.first()).cloned()
}

/// The git to run and the environment to give it, after a first search if there was none.
pub fn ready_git(cx: &mut App) -> Task<Option<(GitProgram, TerminalEnv)>> {
    let ready = |cx: &App| {
        let mut env = known_gits(cx).found?.env;
        env.prunes = !Settings::load(&settings_dir(cx)).keeps_gone_branches;
        Some((current_git(cx)?, env))
    };
    if known_gits(cx).found.is_some() {
        return Task::ready(ready(cx));
    }
    let search = cx.try_global::<GitSearch>().cloned().unwrap_or_default();
    let picked = Settings::load(&settings_dir(cx)).git;
    let task = cx.background_spawn(async move { (search.find)(picked.as_deref()) });
    cx.spawn(async move |cx| {
        let found = task.await;
        cx.update(|cx| {
            update(cx, |known| known.found = Some(found));
            read_tools(cx);
            ready(cx)
        })
    })
}

/// Saves the git to use from now on.
pub fn change_git(path: &Path, cx: &mut App) {
    let git = Some(path.to_path_buf());
    change_settings(&settings_dir(cx), |settings| settings.git = git, cx);
    update(cx, |known| known.refused = None);
}

/// Asks for a git program; any other file is refused.
pub fn pick_git(cx: &mut App) {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t!("settings.apps.choose").into_owned().into()),
    });
    let search = cx.try_global::<GitSearch>().cloned().unwrap_or_default();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let checked = path.clone();
        let program = cx.background_spawn(async move { (search.check)(&checked) });
        let program = program.await;
        cx.update(|cx| match program {
            Some(program) => {
                let path = program.path.clone();
                update(cx, |known| {
                    let programs = &mut known.found.get_or_insert_default().programs;
                    if !programs.contains(&program) {
                        programs.push(program);
                    }
                });
                change_git(&path, cx);
            }
            None => update(cx, |known| known.refused = Some(path)),
        });
    })
    .detach();
}
