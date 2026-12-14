//! Bringing submodules to the commit the parent expects, by hand or after an operation.

use std::path::{Component, Path};

use fluxio_core::{SubmoduleState, newly_outdated};
use fluxio_git::actions::{Git, GitAction, SubmoduleWork, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{App, Context, Entity, Subscription, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, title};
use super::notifications::SubmoduleOffer;
use super::repo_view::RepoView;
use super::working::files_label;
use crate::git_choice::ready_git;
use crate::i18n::edit_menu;
use crate::settings::Settings;

impl RepoView {
    /// Clones what is missing and checks out the expected commits; no path means all of them.
    pub fn update_submodules(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.run_action(GitAction::UpdateSubmodules { paths }, cx);
    }

    /// Copies the URLs of `.gitmodules` to the configuration of the submodules.
    pub fn sync_submodules(&mut self, cx: &mut Context<Self>) {
        self.run_action(GitAction::SyncSubmodules, cx);
    }

    /// Whether a submodule needs `update`: it is not where the parent expects it.
    pub fn submodule_needs_update(&self, path: &str) -> bool {
        let submodules = self.snapshot().map(|s| s.submodules.clone());
        submodules.is_some_and(|list| {
            list.iter()
                .any(|sub| sub.path == path && sub.state() != SubmoduleState::UpToDate)
        })
    }

    /// A submodule never cloned cannot open: offers to initialize it.
    pub(super) fn offer_initialize(&mut self, path: &str, cx: &mut Context<Self>) {
        let title = t!("submodule.not_initialized.title", path = path).into_owned();
        let text = t!("submodule.not_initialized.text").into_owned();
        let offer = SubmoduleOffer::Initialize(path.to_owned());
        self.announce_submodules(title, text, offer, cx);
    }

    /// Once the repository is read again, says which submodules the parent left behind.
    pub(super) fn check_submodules(&mut self, cx: &mut Context<Self>) {
        // During an action the files move under git: the comparison waits for its end.
        if self.is_acting() {
            return;
        }
        let Some(after) = self.snapshot().map(|s| s.submodules.clone()) else {
            return;
        };
        let Some(before) = self.submodules_seen.replace(after.clone()) else {
            return;
        };
        let outdated = newly_outdated(&before, &after);
        if outdated.is_empty() {
            return;
        }
        if !Settings::load(self.settings_dir()).update_submodules_automatically {
            let paths: Vec<String> = outdated.iter().map(|sub| sub.path.clone()).collect();
            let title = match paths.as_slice() {
                [path] => t!("submodule.outdated.one", path = path),
                _ => t!("submodule.outdated.other", count = paths.len()),
            };
            let text = t!("submodule.outdated.text").into_owned();
            let offer = SubmoduleOffer::Update(paths);
            self.announce_submodules(title.into_owned(), text, offer, cx);
            return;
        }
        // Work of the user's own is never moved without being seen.
        let (kept, updated): (Vec<_>, Vec<_>) = outdated.into_iter().partition(|sub| sub.modified);
        if !kept.is_empty() {
            let paths: Vec<&str> = kept.iter().map(|sub| sub.path.as_str()).collect();
            let text = t!("submodule.kept.text", paths = paths.join(", ")).into_owned();
            let offer = SubmoduleOffer::Update(paths.iter().map(|p| p.to_string()).collect());
            self.announce_submodules(t!("submodule.kept.title").into_owned(), text, offer, cx);
        }
        if !updated.is_empty() {
            let paths = updated.iter().map(|sub| sub.path.clone()).collect();
            self.update_submodules(paths, cx);
        }
    }
}

/// Asks for the repository to clone, its folder and the branch it follows.
pub struct SubmodulePrompt {
    url: Entity<InputState>,
    folder: Entity<InputState>,
    branch: Entity<InputState>,
    /// The folder last proposed; once the folder differs, it is the user's.
    proposed: String,
    _events: [Subscription; 3],
}

impl SubmodulePrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.url.update(cx, |input, cx| input.focus(window, cx));
    }
}

/// The folder a clone of `url` takes by default: the name of the repository.
pub fn folder_of_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let last = url.rsplit(['/', ':', '\\']).next().unwrap_or(url);
    last.strip_suffix(".git").unwrap_or(last).to_owned()
}

/// Whether a path, given from the top of the repository, stays inside it.
fn is_inside(path: &str) -> bool {
    let components = Path::new(path).components();
    !path.is_empty()
        && components
            .into_iter()
            .all(|c| matches!(c, Component::Normal(_)))
}

impl RepoView {
    pub fn ask_new_submodule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = cx.new(|cx| InputState::new(window, cx));
        let folder = cx.new(|cx| InputState::new(window, cx));
        let branch = cx.new(|cx| InputState::new(window, cx));
        let typed = |follows: bool| {
            move |view: &mut RepoView,
                  _: &Entity<InputState>,
                  event: &InputEvent,
                  window: &mut Window,
                  cx: &mut Context<RepoView>| match event {
                InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                InputEvent::Change if follows => view.follow_submodule_url(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        };
        let events = [
            cx.subscribe_in(&url, window, typed(true)),
            cx.subscribe_in(&folder, window, typed(false)),
            cx.subscribe_in(&branch, window, typed(false)),
        ];
        let prompt = SubmodulePrompt {
            url,
            folder,
            branch,
            proposed: String::new(),
            _events: events,
        };
        prompt.focus(window, cx);
        self.prompt = Some(Prompt::Submodule(prompt));
        cx.notify();
    }

    /// Keeps the folder on the name of the repository until the user picks one of their own.
    fn follow_submodule_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Submodule(prompt)) = &mut self.prompt else {
            return;
        };
        let proposed = folder_of_url(&prompt.url.read(cx).value());
        if prompt.folder.read(cx).value().as_ref() == prompt.proposed {
            let value = proposed.clone();
            prompt
                .folder
                .update(cx, |folder, cx| folder.set_value(value, window, cx));
            prompt.proposed = proposed;
        }
        cx.notify();
    }

    /// Why the folder or the branch typed cannot be used; nothing while one is missing.
    pub(super) fn submodule_error(&self, prompt: &SubmodulePrompt, cx: &App) -> Option<String> {
        let branch = prompt.branch.read(cx).value().trim().to_owned();
        if !branch.is_empty() && !is_branch_name(&branch) {
            return Some(t!("branch.invalid_name").into_owned());
        }
        let folder = prompt.folder.read(cx).value().trim().to_owned();
        if folder.is_empty() {
            return None;
        }
        if !is_inside(&folder) {
            return Some(t!("submodule.outside").into_owned());
        }
        let path = self.submodule_folder(&folder);
        let full = std::fs::read_dir(&path).map_or(path.exists(), |mut f| f.next().is_some());
        full.then(|| t!("worktree.folder_not_empty").into_owned())
    }

    /// The submodule the window would add; nothing while the answer is not usable.
    pub(super) fn prompted_submodule(
        &self,
        prompt: &SubmodulePrompt,
        cx: &App,
    ) -> Option<GitAction> {
        if self.submodule_error(prompt, cx).is_some() {
            return None;
        }
        let url = prompt.url.read(cx).value().trim().to_owned();
        let path = prompt.folder.read(cx).value().trim().to_owned();
        let branch = prompt.branch.read(cx).value().trim().to_owned();
        (!url.is_empty() && !path.is_empty()).then(|| GitAction::AddSubmodule {
            url,
            path,
            branch: (!branch.is_empty()).then_some(branch),
        })
    }

    /// Counts what a removal would lose, then asks before it.
    pub fn ask_remove_submodule(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.path().to_path_buf();
        let path = path.to_owned();
        let git = ready_git(cx);
        cx.spawn_in(window, async move |this, cx| {
            let work = match git.await {
                Some((program, env)) => {
                    let git = Git {
                        program: program.path,
                        env,
                        root,
                    };
                    let path = path.clone();
                    let counted = cx.background_spawn(async move { git.submodule_work(&path) });
                    counted.await
                }
                None => SubmoduleWork::default(),
            };
            let _ = this.update_in(cx, |view, window, cx| {
                view.confirm_remove_submodule(&path, work, window, cx)
            });
        })
        .detach();
    }

    fn confirm_remove_submodule(
        &mut self,
        path: &str,
        work: SubmoduleWork,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = (work.files > 0)
            .then(|| t!("submodule.remove.files", files = files_label(work.files)).into_owned());
        let unpushed = (work.unpushed > 0)
            .then(|| t!("submodule.remove.unpushed", count = work.unpushed).into_owned());
        let warnings: Vec<String> = files.into_iter().chain(unpushed).collect();
        let button = match warnings.is_empty() {
            true => t!("submodule.remove.confirm"),
            false => t!("submodule.remove.anyway"),
        };
        let confirm = Confirm {
            title: t!("submodule.remove.title", path = path).into_owned(),
            text: t!("submodule.remove.text").into_owned(),
            warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
            button: button.into_owned(),
            lines: Vec::new(),
            actions: vec![GitAction::RemoveSubmodule {
                path: path.to_owned(),
                force: !work.is_empty(),
            }],
            other: None,
        };
        self.ask(confirm, window, cx);
    }
}

/// The window that adds a submodule.
pub(super) fn submodule_card(
    view: &RepoView,
    prompt: &SubmodulePrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let error = view.submodule_error(prompt, cx);
    let ready = view.prompted_submodule(prompt, cx).is_some();
    let theme = cx.theme();
    let (danger, muted) = (theme.danger, theme.muted_foreground);
    let label = |text: std::borrow::Cow<'static, str>| {
        div().text_xs().text_color(muted).child(text.into_owned())
    };
    card.child(title(t!("submodule.add.title")))
        .child(label(t!("submodule.add.url")))
        .child(
            Input::new(&prompt.url)
                .id("submodule-url")
                .context_menu(edit_menu),
        )
        .child(label(t!("submodule.add.folder")))
        .child(
            Input::new(&prompt.folder)
                .id("submodule-folder")
                .context_menu(edit_menu),
        )
        .child(label(t!("submodule.add.branch")))
        .child(
            Input::new(&prompt.branch)
                .id("submodule-branch")
                .context_menu(edit_menu),
        )
        .children(error.map(|error| {
            div()
                .id("submodule-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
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
                t!("submodule.add.confirm"),
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}
