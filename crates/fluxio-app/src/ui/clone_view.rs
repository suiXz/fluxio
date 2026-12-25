//! A clone under way in its tab, then its failure if it has one.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::without_secrets;
use fluxio_git::actions::GitFailure;
use fluxio_git::create::{CloneProgress, CloneRequest, CloneStage, Creator};
use futures::StreamExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, EventEmitter, FocusHandle, Subscription, Task, TestSupportExt, Window, div,
    prelude::*, relative,
};
use rust_i18n::t;

use super::branch_actions::{Look, button};
use super::notifications::home_path;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;
use crate::model::format::size_text;

const WIDTH: f32 = 480.0;

/// What a clone asks of the window around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloneEvent {
    /// The repository is there; `missing` says why its submodules are not.
    Done { missing: Option<String> },
    /// Another address or folder is wanted.
    Edit,
    /// The clone was stopped, or its failure was read.
    Close,
}

enum State {
    Running(CloneProgress),
    Stopping,
    /// Why it failed: what Fluxio explains, then what git says.
    Failed(String, String),
}

pub struct CloneView {
    request: CloneRequest,
    state: State,
    /// The user wants to leave: they must say whether to stop the clone.
    leaving: bool,
    cancelled: Arc<AtomicBool>,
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
            leaving: false,
            cancelled: Arc::default(),
            focus: cx.focus_handle(),
            _task: None,
            _quit: cx.on_app_quit(|view, _| {
                view.cancelled.store(true, Ordering::Relaxed);
                async {}
            }),
        };
        view.start(cx);
        view
    }

    pub fn request(&self) -> &CloneRequest {
        &self.request
    }

    pub fn is_running(&self) -> bool {
        !matches!(self.state, State::Failed(..))
    }

    /// The name of the tab: the folder, then how far the clone is.
    pub fn tab_name(&self) -> String {
        let name = folder_name(&self.request.folder);
        match &self.state {
            State::Running(CloneProgress {
                percent: Some(percent),
                ..
            }) => t!("clone.tab.percent", name = name, percent = percent).into_owned(),
            State::Failed(..) => t!("clone.tab.failed", name = name).into_owned(),
            _ => name,
        }
    }

    pub fn take_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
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

    fn start(&mut self, cx: &mut Context<Self>) {
        self.state = State::Running(CloneProgress::default());
        self.cancelled = Arc::default();
        let (cancelled, request) = (self.cancelled.clone(), self.request.clone());
        let git = ready_git(cx);
        self._task = Some(cx.spawn(async move |this, cx| {
            let Some((program, env)) = git.await else {
                let said = t!("branch.failed.no_git").into_owned();
                let _ = this.update(cx, |view, cx| view.fail(said, String::new(), cx));
                return;
            };
            let creator = Creator {
                program: program.path,
                env,
            };
            let (sender, mut news) = futures::channel::mpsc::unbounded();
            let run = cx.background_spawn(async move {
                creator.clone_repository(&request, &cancelled, |progress| {
                    let _ = sender.unbounded_send(progress);
                })
            });
            while let Some(progress) = news.next().await {
                let _ = this.update(cx, |view, cx| view.follow(progress, cx));
            }
            let result = run.await;
            let _ = this.update(cx, |view, cx| view.end(result, cx));
        }));
        cx.notify();
    }

    fn follow(&mut self, progress: CloneProgress, cx: &mut Context<Self>) {
        if matches!(self.state, State::Running(_)) {
            self.state = State::Running(progress);
            cx.notify();
        }
    }

    fn end(&mut self, result: Result<(), GitFailure>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => cx.emit(CloneEvent::Done { missing: None }),
            Err(_) if self.cancelled.load(Ordering::Relaxed) => cx.emit(CloneEvent::Close),
            Err(failure) if failure.done => cx.emit(CloneEvent::Done {
                missing: Some(failure.message),
            }),
            Err(failure) => {
                let problem = failure.problem.as_ref().map(explain_git_problem);
                // A problem seen before git ran has no words of git to show.
                let said = match &failure.problem {
                    Some(problem) if failure.message == format!("{problem:?}") => String::new(),
                    _ => failure.message.clone(),
                };
                self.fail(problem.unwrap_or_default(), said, cx);
            }
        }
    }

    fn fail(&mut self, explained: String, said: String, cx: &mut Context<Self>) {
        self.leaving = false;
        self.state = State::Failed(explained, said);
        cx.notify();
    }

    fn render_running(&self, progress: &CloneProgress, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (track, bar) = (cx.theme().muted, cx.theme().primary);
        let stage = stage_name(progress);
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
                    |view: &mut Self, _, cx| {
                        view.leaving = false;
                        cx.notify();
                    },
                )),
        )
    }

    fn render_failed(&self, explained: &str, said: &str, cx: &mut Context<Self>) -> gpui_kit::Div {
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
                        |view: &mut Self, _, cx| view.start(cx),
                    ))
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
            State::Failed(explained, said) => self.render_failed(explained, said, cx),
        };
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        div()
            .id("clone-view")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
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
                            ),
                    )
                    .child(body),
            )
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
