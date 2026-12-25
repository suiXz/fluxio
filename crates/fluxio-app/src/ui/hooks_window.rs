//! The window that shows the hooks of a repository, to read them, change them and turn them off.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use fluxio_core::{Hook, HookPlace, HookSet, HookSource, RepositoryReader};
use fluxio_git::hook_run::HookRun;
use fluxio_git::hooks;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::{App, Context, Entity, EventEmitter, FocusHandle, Subscription, Window, prelude::*};
use rust_i18n::t;

use super::actions::ShowHooks;
use super::repo_view::RepoView;
use crate::git_choice::ready_git;

/// The first git that reads hooks in its settings.
const READS_SETTINGS: (u32, u32) = (2, 54);

/// How each hook last ended since the repository was opened, by its name.
pub(super) type HookRuns = HashMap<String, HookRun>;

/// The window over a repository.
pub(super) struct OpenHooks {
    window: Entity<HooksWindow>,
    _closed: Subscription,
}

impl OpenHooks {
    pub fn window(&self) -> Entity<HooksWindow> {
        self.window.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.window.read(cx).focus.clone().focus(window, cx);
    }

    pub fn close(&self, cx: &mut App) {
        self.window.update(cx, |window, cx| window.close(cx));
    }
}

impl RepoView {
    pub(super) fn on_show_hooks(
        &mut self,
        _: &ShowHooks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_hooks(None, window, cx);
    }

    /// Opens the window of the hooks, on the one called `name` if there is one.
    pub(super) fn show_hooks(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hooks.is_some() {
            return;
        }
        let (reader, root) = (self.reader.clone(), self.path().to_path_buf());
        let runs = self.hook_runs.clone();
        let page = cx.new(|cx| HooksWindow::new(reader, root, runs, name, window, cx));
        let closed = cx.subscribe_in(&page, window, |view, _, _: &Closed, window, cx| {
            view.hooks = None;
            view.focus_center(window, cx);
            cx.notify();
        });
        self.hooks = Some(OpenHooks {
            window: page,
            _closed: closed,
        });
        cx.notify();
    }

    /// Another program may have changed them.
    pub(super) fn read_hooks(&self, cx: &mut Context<Self>) {
        if let Some(open) = &self.hooks {
            open.window.update(cx, |window, cx| window.read(cx));
        }
    }

    pub(super) fn remember_hooks(&mut self, runs: Vec<HookRun>, cx: &mut Context<Self>) {
        let named = runs.into_iter().map(|run| (run.name.clone(), run));
        self.hook_runs.extend(named);
        if let Some(open) = &self.hooks {
            let runs = self.hook_runs.clone();
            open.window
                .update(cx, |window, cx| window.set_runs(runs, cx));
        }
    }
}

/// The window wants to go.
pub(super) struct Closed;

/// Tells a hook from the others: git may run several at the same moment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    name: String,
    /// For one of the settings of git.
    section: Option<String>,
}

impl Key {
    pub fn of(hook: &Hook) -> Self {
        let section = match &hook.source {
            HookSource::Settings { section, .. } => Some(section.clone()),
            _ => None,
        };
        Self {
            name: hook.name.clone(),
            section,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Hook(Key),
    /// The ones of Git LFS.
    LargeFiles,
}

/// A script on screen, which keeps what was typed while another one is shown.
pub(super) struct Script {
    pub editor: Entity<EditorState>,
    /// The text once it was read or saved.
    known: String,
    _changes: Subscription,
}

impl Script {
    pub fn is_changed(&self, cx: &App) -> bool {
        self.editor.read(cx).value().as_ref() as &str != self.known
    }
}

pub(super) struct HooksWindow {
    reader: Arc<dyn RepositoryReader>,
    pub(super) root: PathBuf,
    /// `None` until they were read.
    pub(super) set: Option<HookSet>,
    pub(super) shown: Option<Shown>,
    pub(super) scripts: HashMap<Key, Script>,
    pub(super) runs: HookRuns,
    /// The last one deleted, to put it back.
    pub(super) removed: Option<Hook>,
    pub(super) failure: Option<String>,
    /// Asks what becomes of the scripts that are not saved.
    pub(super) is_leaving: bool,
    pub(super) focus: FocusHandle,
}

impl EventEmitter<Closed> for HooksWindow {}

impl HooksWindow {
    /// Shows one hook first when `name` is given.
    pub fn new(
        reader: Arc<dyn RepositoryReader>,
        root: PathBuf,
        runs: HookRuns,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut page = Self {
            reader,
            root,
            set: None,
            shown: name.map(|name| {
                Shown::Hook(Key {
                    name,
                    section: None,
                })
            }),
            scripts: HashMap::new(),
            runs,
            removed: None,
            failure: None,
            is_leaving: false,
            focus,
        };
        page.read(cx);
        page
    }

    pub fn set_runs(&mut self, runs: HookRuns, cx: &mut Context<Self>) {
        self.runs = runs;
        cx.notify();
    }

    /// Reads the hooks again: another program may have changed them.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let (git, reader) = (ready_git(cx), self.reader.clone());
        cx.spawn(async move |this, cx| {
            let set = cx.background_spawn(async move { reader.hooks() }).await;
            // The hooks of the settings are nothing for an older git, or for none.
            let reads_settings = git.await.is_some_and(|(git, _)| {
                let (major, minor) = READS_SETTINGS;
                git.is_since(major, minor)
            });
            let _ = this.update(cx, |page, cx| page.take(set, reads_settings, cx));
        })
        .detach();
    }

    fn take(&mut self, mut set: HookSet, reads_settings: bool, cx: &mut Context<Self>) {
        let is_read =
            |hook: &Hook| reads_settings || !matches!(hook.source, HookSource::Settings { .. });
        set.hooks.retain(is_read);
        let is_there = |key: &Key| set.hooks.iter().any(|hook| Key::of(hook) == *key);
        // A script that is gone is forgotten, unless something was typed in it.
        self.scripts
            .retain(|key, script| is_there(key) || script.is_changed(cx));
        let is_shown = match &self.shown {
            Some(Shown::Hook(key)) => is_there(key),
            Some(Shown::LargeFiles) => !set.of_lfs.is_empty(),
            None => false,
        };
        if !is_shown {
            let first = set.hooks.first().map(|hook| Shown::Hook(Key::of(hook)));
            let lfs = || (!set.of_lfs.is_empty()).then_some(Shown::LargeFiles);
            self.shown = first.or_else(lfs);
        }
        self.set = Some(set);
        cx.notify();
    }

    pub(super) fn hook(&self) -> Option<&Hook> {
        let Some(Shown::Hook(key)) = &self.shown else {
            return None;
        };
        let hooks = &self.set.as_ref()?.hooks;
        hooks.iter().find(|hook| Key::of(hook) == *key)
    }

    /// Whether the files are the ones of this repository alone.
    pub(super) fn is_own(&self) -> bool {
        self.set
            .as_ref()
            .is_some_and(|set| set.place == HookPlace::Own)
    }

    pub(super) fn can_change(&self, hook: &Hook) -> bool {
        let is_away = self
            .set
            .as_ref()
            .is_none_or(|set| set.place == HookPlace::Elsewhere);
        !is_away && hook.can_be_changed()
    }

    /// Those of a shared folder would be cut for the whole team.
    pub(super) fn can_cut(&self, hook: &Hook) -> bool {
        match hook.source {
            HookSource::Settings { .. } => true,
            _ => self.is_own() && hook.can_be_cut(),
        }
    }

    /// Makes the editor of the shown hook, or gives it what is now in the file.
    pub(super) fn follow_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hook) = self.hook() else {
            return;
        };
        let (key, text) = (Key::of(hook), hook.script.clone().unwrap_or_default());
        // Git runs a script the same way without the line ends of Windows, or better.
        let text = text.replace("\r\n", "\n");
        match self.scripts.get_mut(&key) {
            Some(script) if script.known == text => {}
            Some(script) => {
                if !script.is_changed(cx) {
                    let text = text.clone();
                    script
                        .editor
                        .update(cx, |editor, cx| editor.set_value(text, window, cx));
                }
                script.known = text;
            }
            None => {
                let editor = cx.new(|cx| {
                    let mut editor = EditorState::new(window, cx).language("bash");
                    editor.set_value(text.clone(), window, cx);
                    editor
                });
                let changes = cx.subscribe(&editor, |_, _, _: &InputEvent, cx| cx.notify());
                let script = Script {
                    editor,
                    known: text,
                    _changes: changes,
                };
                self.scripts.insert(key, script);
            }
        }
    }

    pub(super) fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = Some(shown);
        self.failure = None;
        cx.notify();
    }

    /// Changes files, then reads them again.
    fn change(
        &mut self,
        change: impl FnOnce() -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.failure = None;
        let change = cx.background_spawn(async move { change() });
        cx.spawn(async move |this, cx| {
            let result = change.await;
            let _ = this.update(cx, |page, cx| {
                page.failure = result
                    .err()
                    .map(|err| t!("hook.window.failed", error = err).into_owned());
                page.read(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(hook) = self.hook().cloned() else {
            return;
        };
        let HookSource::Settings { section, .. } = &hook.source else {
            return self.change(move || hooks::turn(&hook, on).map(drop), cx);
        };
        let (section, root, git) = (section.clone(), self.root.clone(), ready_git(cx));
        cx.spawn(async move |this, cx| {
            let Some((git, env)) = git.await else { return };
            let turn = move || hooks::turn_setting(&git.path, &env, &root, &section, on);
            let _ = this.update(cx, |page, cx| page.change(turn, cx));
        })
        .detach();
    }

    /// Writes the shown script. Whether git may run it stays as it is.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(hook) = self.hook() else { return };
        let Some(script) = self.scripts.get(&Key::of(hook)) else {
            return;
        };
        let (file, text) = (
            hook.file.clone(),
            script.editor.read(cx).value().to_string(),
        );
        self.change(move || std::fs::write(file, text), cx);
    }

    pub(super) fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hook) = self.hook().cloned() else {
            return;
        };
        self.scripts.remove(&Key::of(&hook));
        self.removed = Some(hook.clone());
        self.focus.focus(window, cx);
        self.change(move || hooks::remove(&hook), cx);
    }

    pub(super) fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some(hook) = self.removed.take() else {
            return;
        };
        self.shown = Some(Shown::Hook(Key::of(&hook)));
        self.change(move || hooks::put_back(&hook), cx);
    }

    /// Whether closing would lose something.
    fn has_unsaved(&self, cx: &App) -> bool {
        self.scripts.values().any(|script| script.is_changed(cx))
    }

    /// Goes at once when nothing would be lost.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_leaving {
            self.is_leaving = false;
        } else if !self.has_unsaved(cx) {
            cx.emit(Closed);
        } else {
            self.is_leaving = true;
        }
        cx.notify();
    }
}
