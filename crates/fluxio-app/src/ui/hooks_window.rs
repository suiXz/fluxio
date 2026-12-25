//! The window that shows the hooks of a repository, to read them, change them and turn them off.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fluxio_core::{HOOK_NAMES, Hook, HookPlace, HookSet, HookSource, RepositoryReader};
use fluxio_git::actions::GitFailure;
use fluxio_git::ask::{News, Work};
use fluxio_git::hook_run::{HookRun, RunningHook};
use fluxio_git::hooks::{self, Room};
use fluxio_git::try_hook::{self, Trial};
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::{
    App, AsyncApp, Context, Entity, EventEmitter, FocusHandle, Subscription, Task, WeakEntity,
    Window, prelude::*,
};
use rust_i18n::t;

use super::actions::ShowHooks;
use super::repo_view::RepoView;
use crate::git_choice::ready_git;
use crate::model::hook_templates::{Project, Template};

/// The first git that reads hooks in its settings.
const READS_SETTINGS: (u32, u32) = (2, 54);

/// The usual moments; the others are shown on demand.
pub(super) const USUAL: usize = 5;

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
    /// A hook that is not there yet.
    New,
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

/// A hook being written.
pub(super) struct NewHook {
    pub name: &'static str,
    pub template: Template,
    /// Whether the moments that are not the usual ones are shown.
    pub shows_others: bool,
    pub project: Project,
    /// What stands at this moment already.
    pub room: Room,
    pub editor: Entity<EditorState>,
    /// The script before the user changes it.
    given: String,
}

/// A hook being tried, or that has just been.
pub(super) enum Try {
    Runs {
        /// Told of once it takes long.
        hook: Option<RunningHook>,
        cancelled: Arc<AtomicBool>,
    },
    Well(Duration),
    Failed(GitFailure),
}

pub(super) struct HooksWindow {
    reader: Arc<dyn RepositoryReader>,
    pub(super) root: PathBuf,
    /// `None` until they were read.
    pub(super) set: Option<HookSet>,
    pub(super) shown: Option<Shown>,
    pub(super) scripts: HashMap<Key, Script>,
    pub(super) runs: HookRuns,
    pub(super) new_hook: Option<NewHook>,
    pub(super) tried: Option<Try>,
    /// Whether git can run a hook alone.
    pub(super) can_try: bool,
    /// The hook that was just added.
    pub(super) added: Option<Key>,
    /// The last one deleted, to put it back.
    pub(super) removed: Option<Hook>,
    pub(super) failure: Option<String>,
    /// Asks what becomes of the scripts that are not saved.
    pub(super) is_leaving: bool,
    pub(super) focus: FocusHandle,
    _trying: Option<Task<()>>,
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
            new_hook: None,
            tried: None,
            can_try: true,
            added: None,
            removed: None,
            failure: None,
            is_leaving: false,
            focus,
            _trying: None,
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
            let git = git.await;
            let is_since = |(major, minor)| {
                git.as_ref()
                    .is_some_and(|(git, _)| git.is_since(major, minor))
            };
            let (reads_settings, can_try) = (is_since(READS_SETTINGS), is_since(try_hook::SINCE));
            let _ = this.update(cx, |page, cx| {
                page.can_try = can_try;
                page.take(set, reads_settings, cx)
            });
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
            Some(Shown::New) => self.new_hook.is_some(),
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
        self.added = None;
        self.stop_trying();
        cx.notify();
    }

    /// Changes files, then reads them again.
    fn change(
        &mut self,
        change: impl FnOnce() -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.failure = None;
        self.stop_trying();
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

    /// Whether a hook can be added in the folder that git looks in.
    pub(super) fn can_add(&self) -> bool {
        let place = self.set.as_ref().map(|set| &set.place);
        place.is_some_and(|place| *place != HookPlace::Elsewhere)
    }

    pub(super) fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_hook.is_none() {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("bash"));
            let taken = |name: &&&str| {
                let set = self.set.as_ref();
                set.is_some_and(|set| set.hooks.iter().any(|hook| hook.name == **name))
            };
            let usual = &HOOK_NAMES[..USUAL];
            let name = usual.iter().find(|name| !taken(name)).unwrap_or(&usual[0]);
            self.new_hook = Some(NewHook {
                name,
                template: Template::Empty,
                shows_others: false,
                project: Project::read(&self.root),
                room: Room::Free,
                editor,
                given: String::new(),
            });
            self.choose_moment(name, window, cx);
        }
        self.show(Shown::New, cx);
    }

    /// The new hook will run at this moment.
    pub(super) fn choose_moment(
        &mut self,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(new) = &mut self.new_hook {
            new.name = name;
        }
        self.choose_template(Template::of(name)[0], window, cx);
    }

    pub(super) fn choose_template(
        &mut self,
        template: Template,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(new), Some(set)) = (&mut self.new_hook, &self.set) else {
            return;
        };
        new.template = template;
        new.room = hooks::room(set, new.name);
        let script = template.script(new.name, &new.project);
        let script = hooks::joined(&script, &new.room, new.name);
        new.given = script.clone();
        new.editor
            .update(cx, |editor, cx| editor.set_value(script, window, cx));
        cx.notify();
    }

    pub(super) fn show_other_moments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = &mut self.new_hook else {
            return;
        };
        new.shows_others = !new.shows_others;
        let first = if new.shows_others { USUAL } else { 0 };
        self.choose_moment(HOOK_NAMES[first], window, cx);
    }

    pub(super) fn leave_new(&mut self, cx: &mut Context<Self>) {
        self.new_hook = None;
        self.shown = None;
        self.read(cx);
    }

    pub(super) fn add(&mut self, cx: &mut Context<Self>) {
        let (Some(new), Some(set)) = (&self.new_hook, &self.set) else {
            return;
        };
        if new.room == Room::Taken {
            return;
        }
        let (file, script) = (
            hooks::file_of(set, new.name),
            new.editor.read(cx).value().to_string(),
        );
        let room = new.room.clone();
        let key = Key {
            name: new.name.to_owned(),
            section: None,
        };
        self.new_hook = None;
        self.shown = Some(Shown::Hook(key.clone()));
        self.added = Some(key);
        self.change(move || hooks::add(&file, &script, &room), cx);
    }

    /// Runs the shown hook without the commit or the push it is for.
    pub(super) fn try_hook(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.hook().map(|hook| hook.name.clone()) else {
            return;
        };
        self.stop_trying();
        self.added = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.tried = Some(Try::Runs {
            hook: None,
            cancelled: cancelled.clone(),
        });
        cx.notify();
        let (git, root) = (ready_git(cx), self.root.clone());
        self._trying = Some(cx.spawn(async move |this, cx| {
            let result = match git.await {
                Some((git, env)) => {
                    let trial = Trial {
                        git: git.path.clone(),
                        root,
                        name,
                    };
                    let work = Work::<()>::start(None, &git.path, env, move |env, _| {
                        trial.run(&env, &cancelled)
                    });
                    Self::follow(work, &this, cx).await
                }
                None => Err(GitFailure::default()),
            };
            let _ = this.update(cx, |page, cx| {
                page.tried = Some(match result {
                    Ok(lasted) => Try::Well(lasted),
                    Err(failure) => Try::Failed(failure),
                });
                page.read(cx);
                cx.notify();
            });
        }));
    }

    /// Follows a try to its end, and says how long the hook took.
    async fn follow(
        mut work: Work<()>,
        this: &WeakEntity<Self>,
        cx: &mut AsyncApp,
    ) -> Result<Duration, GitFailure> {
        let mut lasted = Duration::ZERO;
        loop {
            let next = cx.background_spawn(async move { (work.next(), work) });
            let news;
            (news, work) = next.await;
            match news {
                Some(News::Hook(runs)) => {
                    let _ = this.update(cx, |page, cx| {
                        if let Some(Try::Runs { hook, .. }) = &mut page.tried {
                            *hook = runs;
                        }
                        cx.notify();
                    });
                }
                Some(News::HooksRan(runs)) => {
                    lasted = runs.iter().map(|run| run.lasted).sum();
                    let _ = this.update(cx, |page, _| {
                        let named = runs.into_iter().map(|run| (run.name.clone(), run));
                        page.runs.extend(named);
                    });
                }
                Some(News::Ended(result)) => return result.map(|()| lasted),
                Some(_) => {}
                None => return Err(GitFailure::default()),
            }
        }
    }

    /// Stops the hook that is tried, and forgets the last one.
    pub(super) fn stop_trying(&mut self) {
        if let Some(Try::Runs { hook, cancelled }) = self.tried.take() {
            cancelled.store(true, Ordering::Relaxed);
            if let Some(hook) = hook {
                hook.stop();
            }
        }
        self._trying = None;
    }

    /// Whether closing would lose something.
    fn has_unsaved(&self, cx: &App) -> bool {
        let is_typed = |new: &NewHook| new.editor.read(cx).value().as_ref() as &str != new.given;
        self.new_hook.as_ref().is_some_and(is_typed)
            || self.scripts.values().any(|script| script.is_changed(cx))
    }

    /// Goes at once when nothing would be lost.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_leaving {
            self.is_leaving = false;
        } else if !self.has_unsaved(cx) {
            self.stop_trying();
            cx.emit(Closed);
        } else {
            self.is_leaving = true;
        }
        cx.notify();
    }
}
