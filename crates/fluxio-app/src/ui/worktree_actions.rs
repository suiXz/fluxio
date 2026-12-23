//! Worktrees: the window that adds one, and the removal of one.

use std::path::{Path, PathBuf};

use fluxio_core::{CommitId, GitRef, RefKind, RepositoryReader, Worktree};
use fluxio_git::GixRepository;
use fluxio_git::actions::{GitAction, WorktreeTarget, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, PathPromptOptions, Subscription, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, title};
use super::notifications::home_path;
use super::repo_view::RepoView;
use super::working::files_label;
use crate::i18n::edit_menu;
use crate::settings::Settings;

/// What a new worktree starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeSource {
    /// A local branch no worktree has.
    Local(String),
    /// A remote branch, followed by a new local one of the same name.
    Remote { name: String, remote_ref: String },
    /// A commit, with a new branch or none.
    Commit(CommitId),
}

/// Asks for the branch and the folder of a new worktree.
pub struct WorktreePrompt {
    source: WorktreeSource,
    /// Name of the new branch; only asked when starting from a commit.
    branch: Entity<InputState>,
    folder: Entity<InputState>,
    detached: bool,
    open_tab: bool,
    /// The folder last proposed; once the folder differs, it is the user's.
    proposed: String,
    _events: [Subscription; 2],
}

impl WorktreePrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        let input = match self.source {
            WorktreeSource::Commit(_) => &self.branch,
            _ => &self.folder,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Whether a tab opens on the worktree once it is added.
    pub(super) fn opens_tab(&self) -> bool {
        self.open_tab
    }

    /// Folder typed in the window.
    pub fn folder_text(&self, cx: &App) -> String {
        self.folder.read(cx).value().to_string()
    }
}

/// A path typed by the user, with `~` for the home folder.
pub(super) fn typed_path(text: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(text),
    }
}

/// Whether a folder holds something: a new worktree cannot go there.
pub(super) fn holds_files(path: &Path) -> bool {
    std::fs::read_dir(path).map_or(path.exists(), |mut entries| entries.next().is_some())
}

impl RepoView {
    /// Folder proposed for a new worktree: next to the main one, named after it and `label`.
    pub fn proposed_worktree_folder(&self, label: &str) -> PathBuf {
        let main = self
            .snapshot()
            .and_then(|s| s.worktrees.iter().find(|w| w.main).map(|w| w.path.clone()))
            .unwrap_or_else(|| self.path().to_path_buf());
        let parent = main.parent().unwrap_or(&main).to_path_buf();
        let name = main.file_name().map(|n| n.to_string_lossy().into_owned());
        let base = format!("{}-{}", name.unwrap_or_default(), label.replace('/', "-"));
        (1..)
            .map(|n| match n {
                1 => parent.join(&base),
                n => parent.join(format!("{base}-{n}")),
            })
            .find(|path| !holds_files(path))
            .unwrap_or_else(|| parent.join(base))
    }

    /// What a new worktree on this branch starts from; `None` when it is checked out somewhere.
    pub fn worktree_source(&self, git_ref: &GitRef) -> Option<WorktreeSource> {
        let snapshot = self.snapshot()?;
        let local = match &git_ref.kind {
            RefKind::LocalBranch => git_ref.name.clone(),
            RefKind::RemoteBranch { remote } => {
                let name = git_ref.name.strip_prefix(remote.as_str())?;
                name.strip_prefix('/')?.to_owned()
            }
            _ => return None,
        };
        let busy = snapshot
            .worktrees
            .iter()
            .any(|w| w.branch() == Some(&local));
        let here =
            matches!(&snapshot.head, fluxio_core::Head::Branch { name, .. } if *name == local);
        if busy || here {
            return None;
        }
        let exists = snapshot
            .refs
            .iter()
            .any(|r| r.kind == RefKind::LocalBranch && r.name == local);
        Some(match exists {
            true => WorktreeSource::Local(local),
            false => WorktreeSource::Remote {
                name: local,
                remote_ref: git_ref.name.clone(),
            },
        })
    }

    pub fn ask_new_worktree(
        &mut self,
        source: WorktreeSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = match &source {
            WorktreeSource::Local(name) | WorktreeSource::Remote { name, .. } => name.clone(),
            WorktreeSource::Commit(at) => at.short().to_owned(),
        };
        let proposed = home_path(&self.proposed_worktree_folder(&label));
        let branch = cx.new(|cx| InputState::new(window, cx));
        let folder = cx.new(|cx| InputState::new(window, cx).default_value(proposed.clone()));
        let named = cx.subscribe_in(
            &branch,
            window,
            |view, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                InputEvent::Change => view.follow_worktree_branch(window, cx),
                _ => {}
            },
        );
        let placed = cx.subscribe_in(
            &folder,
            window,
            |view, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        let open_tab = !Settings::load(self.settings_dir()).worktrees_stay_closed;
        let prompt = WorktreePrompt {
            source,
            branch,
            folder,
            detached: false,
            open_tab,
            proposed,
            _events: [named, placed],
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::Worktree(prompt));
        cx.notify();
    }

    /// Keeps the proposed folder after the branch typed until the user picks one of their own.
    fn follow_worktree_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Worktree(prompt)) = &self.prompt else {
            return;
        };
        let name = prompt.branch.read(cx).value().trim().to_owned();
        let followed = prompt.folder.read(cx).value().as_ref() == prompt.proposed;
        if followed && !name.is_empty() {
            let proposed = home_path(&self.proposed_worktree_folder(&name));
            if let Some(Prompt::Worktree(prompt)) = &mut self.prompt {
                let value = proposed.clone();
                prompt
                    .folder
                    .update(cx, |folder, cx| folder.set_value(value, window, cx));
                prompt.proposed = proposed;
            }
        }
        cx.notify();
    }

    /// Why the branch or the folder typed cannot be used; nothing while one is missing.
    pub(super) fn worktree_error(&self, prompt: &WorktreePrompt, cx: &App) -> Option<String> {
        let name = prompt.branch.read(cx).value().trim().to_owned();
        let asks_name = matches!(prompt.source, WorktreeSource::Commit(_)) && !prompt.detached;
        if asks_name && !name.is_empty() {
            if !is_branch_name(&name) {
                return Some(t!("branch.invalid_name").into_owned());
            }
            let refs = self
                .snapshot()
                .map(|s| s.refs.as_slice())
                .unwrap_or_default();
            let taken = refs
                .iter()
                .any(|r| r.kind == RefKind::LocalBranch && r.name == name);
            if taken {
                return Some(t!("branch.name_taken", name = name).into_owned());
            }
        }
        let folder = prompt.folder.read(cx).value().trim().to_owned();
        if folder.is_empty() {
            return None;
        }
        let path = typed_path(&folder);
        if !path.is_absolute() {
            return Some(t!("worktree.relative_path").into_owned());
        }
        holds_files(&path).then(|| t!("worktree.folder_not_empty").into_owned())
    }

    /// The worktree the window would add; nothing while the answer is not usable.
    pub(super) fn prompted_worktree(&self, prompt: &WorktreePrompt, cx: &App) -> Option<GitAction> {
        if self.worktree_error(prompt, cx).is_some() {
            return None;
        }
        let folder = prompt.folder.read(cx).value().trim().to_owned();
        let name = prompt.branch.read(cx).value().trim().to_owned();
        let target = match prompt.source.clone() {
            WorktreeSource::Local(name) => WorktreeTarget::Branch(name),
            WorktreeSource::Remote { name, remote_ref } => {
                WorktreeTarget::Track { name, remote_ref }
            }
            WorktreeSource::Commit(at) if prompt.detached => WorktreeTarget::Detached(at),
            WorktreeSource::Commit(_) if name.is_empty() => return None,
            WorktreeSource::Commit(at) => WorktreeTarget::NewBranch { name, at },
        };
        (!folder.is_empty()).then(|| GitAction::AddWorktree {
            path: typed_path(&folder),
            target,
        })
    }

    fn toggle_worktree_detached(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Prompt::Worktree(prompt)) = &mut self.prompt {
            prompt.detached = !prompt.detached;
            prompt.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_worktree_tab(&mut self, cx: &mut Context<Self>) {
        let Some(Prompt::Worktree(prompt)) = &mut self.prompt else {
            return;
        };
        prompt.open_tab = !prompt.open_tab;
        let closed = !prompt.open_tab;
        let mut settings = Settings::load(self.settings_dir());
        settings.worktrees_stay_closed = closed;
        let _ = settings.save(self.settings_dir());
        cx.notify();
    }

    /// Asks the system for the folder of the new worktree.
    fn choose_worktree_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("worktree.create.choose").into_owned().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |view, window, cx| {
                if let Some(Prompt::Worktree(prompt)) = &view.prompt {
                    let value = home_path(&path);
                    prompt
                        .folder
                        .update(cx, |folder, cx| folder.set_value(value, window, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The window that adds a worktree.
pub(super) fn worktree_card(
    view: &RepoView,
    prompt: &WorktreePrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let error = view.worktree_error(prompt, cx);
    let ready = view.prompted_worktree(prompt, cx).is_some();
    let theme = cx.theme();
    let (danger, muted) = (theme.danger, theme.muted_foreground);
    let heading = match &prompt.source {
        WorktreeSource::Local(name) | WorktreeSource::Remote { name, .. } => {
            t!("worktree.create.title_branch", name = name)
        }
        WorktreeSource::Commit(at) => t!("worktree.create.title_commit", sha = at.short()),
    };
    let check = |id: &'static str, on: bool, text: String| {
        let mark = if on { "☑" } else { "☐" };
        div()
            .id(id)
            .test_support()
            .aria_label(format!("{mark} {text}"))
            .flex()
            .gap_2()
            .cursor_pointer()
            .child(mark)
            .child(text)
    };
    let from_commit = matches!(prompt.source, WorktreeSource::Commit(_));
    card.child(title(heading))
        .when_some(
            match &prompt.source {
                WorktreeSource::Remote { remote_ref, .. } => {
                    Some(t!("worktree.create.follows", remote = remote_ref).into_owned())
                }
                _ => None,
            },
            |card, text| card.child(div().text_xs().text_color(muted).child(text)),
        )
        .when(from_commit, |card| {
            card.when(!prompt.detached, |card| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("worktree.create.branch")),
                )
                .child(
                    Input::new(&prompt.branch)
                        .id("worktree-branch")
                        .context_menu(edit_menu),
                )
            })
            .child(
                check(
                    "worktree-detached",
                    prompt.detached,
                    t!("worktree.create.detached").into_owned(),
                )
                .on_click(
                    cx.listener(|view, _, window, cx| view.toggle_worktree_detached(window, cx)),
                ),
            )
        })
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child(t!("worktree.create.folder")),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div().flex_1().child(
                        Input::new(&prompt.folder)
                            .id("worktree-folder")
                            .context_menu(edit_menu),
                    ),
                )
                .child(button(
                    "worktree-choose",
                    t!("worktree.create.choose"),
                    Look::Plain,
                    cx,
                    |view, window, cx| view.choose_worktree_folder(window, cx),
                )),
        )
        .children(error.map(|error| {
            div()
                .id("worktree-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .child(
            check(
                "worktree-open-tab",
                prompt.open_tab,
                t!("worktree.create.open_tab").into_owned(),
            )
            .on_click(cx.listener(|view, _, _, cx| view.toggle_worktree_tab(cx))),
        )
        .child(buttons([
            button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            button(
                "prompt-confirm",
                t!("worktree.create.confirm"),
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// Files changed or untracked in a worktree, which deleting it loses.
fn changed_files(path: &Path) -> usize {
    let repo = GixRepository::open(path).ok();
    let changes = repo.and_then(|repo| repo.working_changes().ok());
    changes.map_or(0, |changes| changes.file_count())
}

impl RepoView {
    /// Asks before deleting a linked worktree and its folder, saying what would be lost.
    pub fn ask_remove_worktree(
        &mut self,
        worktree: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = changed_files(&worktree.path);
        let path = home_path(&worktree.path);
        let text = match worktree.branch() {
            Some(branch) => t!("worktree.remove.text_branch", path = path, branch = branch),
            None => t!("worktree.remove.text", path = path),
        };
        let lock = worktree
            .lock
            .as_ref()
            .map(|reason| match reason.is_empty() {
                true => t!("worktree.remove.locked_no_reason").into_owned(),
                false => t!("worktree.remove.locked", reason = reason).into_owned(),
            });
        let lost = (changed > 0)
            .then(|| t!("worktree.remove.changed", files = files_label(changed)).into_owned());
        let warnings: Vec<String> = lock.into_iter().chain(lost).collect();
        let button = match warnings.is_empty() {
            true => t!("worktree.remove.confirm"),
            false => t!("worktree.remove.anyway"),
        };
        let confirm = Confirm {
            title: t!("worktree.remove.title", name = worktree.folder_name()).into_owned(),
            text: text.into_owned(),
            warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
            button: button.into_owned(),
            lines: Vec::new(),
            actions: vec![GitAction::RemoveWorktree {
                path: worktree.path.clone(),
                force: changed > 0,
                locked: worktree.lock.is_some(),
            }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }

    /// Forgets the worktrees whose folder is gone; git keeps the locked ones.
    pub fn prune_worktrees(&mut self, cx: &mut Context<Self>) {
        self.run_action(GitAction::PruneWorktrees, cx);
    }

    /// Whether a worktree can be cleaned up: its folder is gone and it is not locked.
    pub fn has_prunable_worktree(&self) -> bool {
        let worktrees = self.snapshot().map(|s| s.worktrees.clone());
        worktrees.is_some_and(|list| list.iter().any(|w| w.missing && w.lock.is_none()))
    }
}
