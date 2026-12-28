//! The window that starts an empty repository.

use std::path::{Path, PathBuf};

use fluxio_git::actions::is_branch_name;
use fluxio_git::create::{Creator, FolderLook, look_at_folder};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, Subscription, Task, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{CloseOverlay, DIALOG};
use super::branch_actions::{Look, button, buttons, dialog, title};
use super::clone_form::choose_folder;
use super::notifications::home_path;
use super::worktree_actions::typed_path;
use crate::git_choice::ready_git;
use crate::i18n::{edit_menu, explain_git_problem};

/// What the window answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InitFormEvent {
    Cancelled,
    /// A repository is there, just made or already before.
    Ready(PathBuf),
}

pub struct InitForm {
    folder: Entity<InputState>,
    branch: Entity<InputState>,
    /// What the folder typed holds.
    look: FolderLook,
    /// Why git could not make the repository.
    failure: Option<String>,
    working: Option<Task<()>>,
    _first_branch: Task<()>,
    _events: [Subscription; 2],
}

impl EventEmitter<InitFormEvent> for InitForm {}

impl InitForm {
    /// Asks where, or proposes `folder`.
    pub fn new(folder: Option<&Path>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shown = folder.map(home_path).unwrap_or_default();
        let folder_input = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        let branch = cx.new(|cx| InputState::new(window, cx));
        let typed = |form: &mut Self,
                     _: &Entity<InputState>,
                     event: &InputEvent,
                     _: &mut Window,
                     cx: &mut Context<Self>| match event {
            InputEvent::PressEnter { .. } => form.confirm(cx),
            InputEvent::Change => {
                form.failure = None;
                form.look = form
                    .folder(cx)
                    .map(|f| look_at_folder(&f))
                    .unwrap_or_default();
                cx.notify();
            }
            _ => {}
        };
        let events = [
            cx.subscribe_in(&folder_input, window, typed),
            cx.subscribe_in(&branch, window, typed),
        ];
        folder_input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            folder: folder_input,
            branch,
            look: folder.map(look_at_folder).unwrap_or_default(),
            failure: None,
            working: None,
            _first_branch: Self::propose_branch(window, cx),
            _events: events,
        }
    }

    /// Fills the branch with the name of the user's settings, unless one was typed meanwhile.
    fn propose_branch(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let git = ready_git(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some((program, env)) = git.await else {
                return;
            };
            let creator = Creator {
                program: program.path,
                env,
            };
            let name = cx.background_spawn(async move { creator.first_branch() });
            let name = name.await;
            let _ = this.update_in(cx, |form, window, cx| {
                if form.branch.read(cx).value().is_empty() {
                    form.branch
                        .update(cx, |branch, cx| branch.set_value(name, window, cx));
                }
                cx.notify();
            });
        })
    }

    fn folder(&self, cx: &App) -> Option<PathBuf> {
        let text = self.folder.read(cx).value().trim().to_owned();
        (!text.is_empty()).then(|| typed_path(&text))
    }

    fn branch(&self, cx: &App) -> String {
        self.branch.read(cx).value().trim().to_owned()
    }

    /// Why the answer cannot be used, or why git refused it.
    fn error(&self, cx: &App) -> Option<String> {
        let folder = self.folder(cx)?;
        let branch = self.branch(cx);
        if !folder.is_absolute() {
            return Some(t!("worktree.relative_path").into_owned());
        }
        if folder.is_file() {
            return Some(t!("init.is_a_file").into_owned());
        }
        if !self.look.is_repository && !branch.is_empty() && !is_branch_name(&branch) {
            return Some(t!("branch.invalid_name").into_owned());
        }
        self.failure.clone()
    }

    /// What the folder holds that is worth knowing.
    fn note(&self) -> Option<String> {
        if self.look.is_repository {
            return Some(t!("create.already_repository").into_owned());
        }
        let files = match self.look.entries {
            0 => None,
            1 => Some(t!("init.holds.one").into_owned()),
            count => Some(t!("init.holds.other", count = count).into_owned()),
        };
        let inside = self.look.inside.as_deref();
        let inside = inside.map(|top| t!("init.inside", path = home_path(top)).into_owned());
        let notes: Vec<_> = files.into_iter().chain(inside).collect();
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    fn is_ready(&self, cx: &App) -> bool {
        self.working.is_none()
            && self.folder(cx).is_some()
            && self.error(cx).is_none()
            && (self.look.is_repository || !self.branch(cx).is_empty())
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(cx).filter(|_| self.is_ready(cx)) else {
            return;
        };
        if self.look.is_repository {
            cx.emit(InitFormEvent::Ready(folder));
            return;
        }
        let branch = self.branch(cx);
        let git = ready_git(cx);
        self.working = Some(cx.spawn(async move |this, cx| {
            let made = match git.await {
                Some((program, env)) => {
                    let creator = Creator {
                        program: program.path,
                        env,
                    };
                    let folder = folder.clone();
                    let run = cx
                        .background_spawn(async move { creator.init_repository(&folder, &branch) });
                    run.await.map_err(|failure| match &failure.problem {
                        Some(problem) => explain_git_problem(problem),
                        None => failure.message,
                    })
                }
                None => Err(t!("branch.failed.no_git").into_owned()),
            };
            let _ = this.update(cx, |form, cx| {
                form.working = None;
                match made {
                    Ok(()) => cx.emit(InitFormEvent::Ready(folder)),
                    Err(why) => form.failure = Some(why),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for InitForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let label = |text: std::borrow::Cow<'static, str>| {
            div().text_xs().text_color(muted).child(text.into_owned())
        };
        let line = |id: &'static str, color: gpui_kit::Hsla, text: String| {
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .w_full()
                .overflow_hidden()
                .text_xs()
                .text_color(color)
                .child(text)
        };
        let there = self.look.is_repository;
        let confirm = match there {
            true => t!("init.open"),
            false => t!("init.confirm"),
        };
        let look = if self.is_ready(cx) {
            Look::Main
        } else {
            Look::Off
        };
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title(t!("init.title")))
            .child(label(t!("init.folder")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.folder)
                                .id("init-folder")
                                .context_menu(edit_menu),
                        ),
                    )
                    .child(button(
                        "init-choose",
                        t!("worktree.create.choose"),
                        Look::Plain,
                        cx,
                        |form: &mut Self, window, cx| choose_folder(&form.folder, window, cx),
                    )),
            )
            .children(self.note().map(|text| line("init-note", muted, text)))
            .when(!there, |card| {
                card.child(label(t!("init.branch"))).child(
                    Input::new(&self.branch)
                        .id("init-branch")
                        .context_menu(edit_menu),
                )
            })
            .children(self.error(cx).map(|text| line("init-error", danger, text)))
            .child(buttons([
                button(
                    "prompt-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |_, _, cx| cx.emit(InitFormEvent::Cancelled),
                ),
                button(
                    "prompt-confirm",
                    confirm,
                    look,
                    cx,
                    |form: &mut Self, _, cx| form.confirm(cx),
                ),
            ]));
        dialog(card, window, cx)
            .key_context(DIALOG)
            .on_action(cx.listener(|_, _: &CloseOverlay, _, cx| {
                cx.emit(InitFormEvent::Cancelled);
            }))
    }
}
