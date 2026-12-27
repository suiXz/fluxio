//! A clone under way in its tab, then its failure if it has one.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::{has_password, without_secrets};
use fluxio_git::actions::{GitFailure, GitProblem};
use fluxio_git::ask::Work;
use fluxio_git::create::{CloneProgress, CloneRequest, CloneStage, Creator};
use fluxio_git::large_files::LargeFile;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Entity, EventEmitter, FocusHandle, Subscription, Task, TestSupportExt, Window, div,
    prelude::*, relative,
};
use rust_i18n::t;

use super::ask_card::{self, AskCard, Asks, asker, copyable, forget_key, large_file_text, reason};
use super::branch_actions::{Look, button};
use super::clone_scope::told;
use super::notifications::home_path;
use super::settings_window::open_connections;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;
use crate::keeping::forget_logins;
use crate::model::format::size_text;

const WIDTH: f32 = 480.0;

/// What a clone asks of the window around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloneEvent {
    /// The repository is there.
    Done {
        /// Why its submodules are not.
        missing: Option<String>,
        /// The large files that are not.
        left_out: Option<GitProblem>,
        /// The old files came too: the server could not leave them out.
        sent_all: bool,
    },
    /// Another address or folder is wanted.
    Edit,
    /// The clone was stopped, or its failure was read.
    Close,
    /// Git asks something, or does not any more.
    Asks,
}

enum State {
    Running(CloneProgress),
    Stopping,
    Failed(CloneFailure),
}

#[derive(Default)]
struct CloneFailure {
    /// What Fluxio says of it.
    explained: String,
    /// What git says.
    said: String,
    /// The address of the repository that another login could open.
    refused: Option<String>,
    /// What to type in a terminal before the next try.
    command: Option<String>,
    /// The server knows none of the SSH keys.
    needs_key: bool,
}

pub struct CloneView {
    request: CloneRequest,
    state: State,
    /// What Git LFS is receiving.
    large_file: Option<LargeFile>,
    left_out: Option<GitProblem>,
    /// The user wants to leave: they must say whether to stop the clone.
    leaving: bool,
    cancelled: Arc<AtomicBool>,
    /// What git asks while it clones.
    ask: Option<Entity<AskCard>>,
    focus: FocusHandle,
    _task: Option<Task<()>>,
    _quit: Subscription,
}

impl EventEmitter<CloneEvent> for CloneView {}

impl Drop for CloneView {
    /// A clone nobody can see any more must not go on.
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl CloneView {
    pub fn new(request: CloneRequest, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            request,
            state: State::Stopping,
            large_file: None,
            left_out: None,
            leaving: false,
            cancelled: Arc::default(),
            ask: None,
            focus: cx.focus_handle(),
            _task: None,
            _quit: cx.on_app_quit(|view, _| {
                view.cancelled.store(true, Ordering::Relaxed);
                async {}
            }),
        };
        view.start(None, cx);
        view
    }

    pub fn request(&self) -> &CloneRequest {
        &self.request
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.state, State::Failed(_))
    }

    /// The name of the tab: the folder, then how far the clone is.
    pub fn tab_name(&self) -> String {
        let name = folder_name(&self.request.folder);
        match &self.state {
            State::Running(CloneProgress {
                percent: Some(percent),
                ..
            }) => t!("clone.tab.percent", name = name, percent = percent).into_owned(),
            State::Failed(_) => t!("clone.tab.failed", name = name).into_owned(),
            _ => name,
        }
    }

    pub fn take_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.answer_first(window, cx);
    }

    /// Whether git waits for the user.
    pub fn is_asking(&self) -> bool {
        self.ask.is_some()
    }

    /// Gives the keyboard to what git asks, if it does.
    pub(super) fn answer_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.ask.as_ref().filter(|_| !self.leaving) {
            card.update(cx, |card, cx| card.take_keyboard(window, cx));
        }
    }

    /// Asks whether to stop, before the tab or the window closes.
    pub fn ask_stop(&mut self, cx: &mut Context<Self>) {
        self.leaving = matches!(self.state, State::Running(_));
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.state = State::Stopping;
        self.leaving = false;
        cx.notify();
    }

    /// Clones, once git has forgotten its login for the repository at `refused`.
    fn start(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.state = State::Running(CloneProgress::default());
        if let Some(refused) = &refused {
            forget_logins(refused, cx);
        }
        self.cancelled = Arc::default();
        let (cancelled, request) = (self.cancelled.clone(), self.request.clone());
        let git = ready_git(cx);
        let asker = asker(cx);
        let name = folder_name(&self.request.folder);
        let purpose = t!("ask.for.clone", name = name).into_owned();
        self._task = Some(cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                let said = t!("branch.failed.no_git").into_owned();
                let failure = CloneFailure {
                    explained: said,
                    ..Default::default()
                };
                let _ = this.update(cx, |view, cx| view.fail(failure, cx));
                return;
            };
            let reason = reason(purpose, &program.path, &env, Path::new("/"));
            let work = Work::start(asker, &program.path.clone(), env, move |env, tell| {
                let program = program.path.clone();
                let mut creator = Creator { program, env };
                if let Some(refused) = &refused {
                    creator = creator.forget_login(refused);
                }
                creator.clone_repository(&request, &cancelled, tell)
            });
            let result = ask_card::follow(work, &this, reason, Self::follow, cx).await;
            let _ = this.update(cx, |view, cx| view.end(result, cx));
        }));
        cx.notify();
    }

    fn follow(&mut self, progress: CloneProgress, cx: &mut Context<Self>) {
        if matches!(self.state, State::Running(_)) {
            self.large_file = None;
            self.state = State::Running(progress);
            cx.notify();
        }
    }

    fn end(&mut self, result: Result<(), GitFailure>, cx: &mut Context<Self>) {
        let sent_all = matches!(&self.state, State::Running(progress) if progress.sends_all);
        match result {
            Ok(()) => cx.emit(CloneEvent::Done {
                sent_all,
                missing: None,
                left_out: self.left_out.take(),
            }),
            Err(_) if self.cancelled.load(Ordering::Relaxed) => cx.emit(CloneEvent::Close),
            Err(failure) if failure.done => cx.emit(CloneEvent::Done {
                sent_all,
                missing: Some(failure.message),
                left_out: self.left_out.take(),
            }),
            Err(failure) => {
                let problem = failure.problem.as_ref();
                let mut explained = problem.map(explain_git_problem).unwrap_or_default();
                let mut refused = problem.and_then(|problem| problem.refusing_server());
                if refused.is_some() && has_password(&self.request.address) {
                    explained = format!("{explained} {}", t!("server.login_in_address"));
                    refused = None;
                }
                let failure = CloneFailure {
                    explained,
                    said: failure.said().to_owned(),
                    command: match problem {
                        Some(GitProblem::KeyChanged(server)) => forget_key(server),
                        _ => None,
                    },
                    needs_key: matches!(problem, Some(GitProblem::KeyRefused { .. })),
                    refused: refused.map(|server| server.address.clone()),
                };
                self.fail(failure, cx);
            }
        }
    }

    fn fail(&mut self, failure: CloneFailure, cx: &mut Context<Self>) {
        self.leaving = false;
        self.state = State::Failed(failure);
        cx.notify();
    }

    fn render_running(&self, progress: &CloneProgress, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (track, bar) = (cx.theme().muted, cx.theme().primary);
        let file = self.large_file.as_ref();
        let stage = file.map_or_else(|| stage_name(progress), large_file_text);
        let progress = match file {
            Some(file) => &CloneProgress {
                percent: Some((file.done * 100 / file.size.max(1)) as u8),
                ..Default::default()
            },
            None => progress,
        };
        let percent = progress.percent.map(|n| t!("clone.percent", percent = n));
        let received = progress.received.map(size_text);
        let numbers = [percent.map(|text| text.into_owned()), received];
        let numbers = numbers.into_iter().flatten().collect::<Vec<_>>();
        let numbers = numbers.join(" · ");
        let done = f32::from(progress.percent.unwrap_or_default()) / 100.0;
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("clone-progress")
                    .test_support()
                    .aria_label(format!("{stage} {numbers}").trim_end().to_owned())
                    .flex()
                    .justify_between()
                    .child(stage)
                    .child(numbers),
            )
            .child(
                div()
                    .h(zoomed(6.))
                    .w_full()
                    .rounded_full()
                    .bg(track)
                    .child(div().h_full().w(relative(done)).rounded_full().bg(bar)),
            );
        if !self.leaving {
            let stop = button(
                "clone-stop",
                t!("clone.stop"),
                Look::Plain,
                cx,
                |view: &mut Self, _, cx| view.stop(cx),
            );
            return body.child(div().flex().child(stop));
        }
        body.child(t!("clone.leaving").into_owned()).child(
            div()
                .flex()
                .gap_2()
                .child(button(
                    "clone-stop",
                    t!("clone.stop_and_remove"),
                    Look::Danger,
                    cx,
                    |view: &mut Self, _, cx| view.stop(cx),
                ))
                .child(button(
                    "clone-stay",
                    t!("clone.go_on"),
                    Look::Plain,
                    cx,
                    |view: &mut Self, window, cx| {
                        view.leaving = false;
                        view.answer_first(window, cx);
                        cx.notify();
                    },
                )),
        )
    }

    fn render_failed(&self, failure: &CloneFailure, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (explained, said) = (&failure.explained, &failure.said);
        let other_login = failure.refused.clone().map(|refused| {
            button(
                "clone-login",
                t!("server.other_login"),
                Look::Plain,
                cx,
                move |view: &mut Self, _, cx| view.start(Some(refused.clone()), cx),
            )
        });
        let theme = cx.theme();
        let (background, border) = (theme.muted, theme.border);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(!explained.is_empty(), |body| {
                body.child(
                    div()
                        .id("clone-explained")
                        .test_support()
                        .aria_label(explained.to_owned())
                        .child(explained.to_owned()),
                )
            })
            .children(
                failure
                    .command
                    .clone()
                    .map(|line| copyable("forget-key", line, cx)),
            )
            .when(!said.is_empty(), |body| {
                body.child(
                    div()
                        .id("clone-said")
                        .test_support()
                        .aria_label(said.to_owned())
                        .max_h(zoomed(240.))
                        .overflow_y_scroll()
                        .p_3()
                        .rounded(zoomed(skin(cx).row_radius))
                        .border_1()
                        .border_color(border)
                        .bg(background)
                        .font_family(code_font(cx))
                        .text_xs()
                        .children(said.lines().map(str::to_owned)),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(
                        "clone-retry",
                        t!("clone.retry"),
                        Look::Main,
                        cx,
                        |view: &mut Self, _, cx| view.start(None, cx),
                    ))
                    .children(other_login)
                    .children(failure.needs_key.then(|| {
                        let keys = t!("server.keys");
                        button("clone-keys", keys, Look::Plain, cx, |_, _, cx| {
                            open_connections(cx)
                        })
                    }))
                    .child(button(
                        "clone-edit",
                        t!("clone.edit"),
                        Look::Plain,
                        cx,
                        |_, _, cx| cx.emit(CloneEvent::Edit),
                    ))
                    .child(button(
                        "clone-close",
                        t!("tabs.close"),
                        Look::Plain,
                        cx,
                        |_, _, cx| cx.emit(CloneEvent::Close),
                    )),
            )
    }
}

impl Render for CloneView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = folder_name(&self.request.folder);
        let failed = !self.is_running();
        let heading = match failed {
            true => t!("clone.failed", name = name),
            false => t!("clone.running", name = name),
        }
        .into_owned();
        let from = t!(
            "clone.from_to",
            address = without_secrets(&self.request.address),
            path = home_path(&self.request.folder)
        )
        .into_owned();
        let body = match &self.state {
            State::Running(progress) => self.render_running(progress, cx),
            State::Stopping => div().child(t!("clone.stopping").into_owned()),
            State::Failed(failure) => self.render_failed(failure, cx),
        };
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        div()
            .id("clone-view")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .child(
                div()
                    .w(zoomed(WIDTH))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id("clone-heading")
                                    .test_support()
                                    .aria_label(heading.clone())
                                    .text_lg()
                                    .when(failed, |heading| heading.text_color(danger))
                                    .child(heading),
                            )
                            .child(
                                div()
                                    .id("clone-from")
                                    .test_support()
                                    .aria_label(from.clone())
                                    .w_full()
                                    .truncate()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(from),
                            )
                            .children(told(&self.request).map(|text| {
                                div()
                                    .id("clone-scope")
                                    .test_support()
                                    .aria_label(text.clone())
                                    .text_xs()
                                    .text_color(muted)
                                    .child(text)
                            })),
                    )
                    .child(body),
            )
            // Whether to stop is asked first.
            .children(self.ask.clone().filter(|_| !self.leaving))
    }
}

impl Asks for CloneView {
    fn card(&mut self) -> &mut Option<Entity<AskCard>> {
        &mut self.ask
    }

    fn ask_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(CloneEvent::Asks);
        cx.notify();
    }

    fn large_file(&mut self, file: LargeFile, cx: &mut Context<Self>) {
        self.large_file = Some(file);
        cx.notify();
    }

    fn left_out(&mut self, problem: GitProblem) {
        self.left_out = Some(problem);
    }

    fn give_up(&mut self, cx: &mut Context<Self>) {
        self.stop(cx);
    }
}

fn folder_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn stage_name(progress: &CloneProgress) -> String {
    let stage = match progress.stage {
        CloneStage::Connecting => t!("clone.stage.connecting"),
        CloneStage::Preparing => t!("clone.stage.preparing"),
        CloneStage::Receiving => t!("clone.stage.receiving"),
        CloneStage::Resolving => t!("clone.stage.resolving"),
        CloneStage::WritingFiles => t!("clone.stage.writing"),
    };
    match progress.in_submodules {
        true => t!("clone.stage.in_submodules", stage = stage).into_owned(),
        false => stage.into_owned(),
    }
}
