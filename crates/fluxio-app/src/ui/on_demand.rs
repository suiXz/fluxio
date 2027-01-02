//! Old files that the clone left on the server: they come when something shows them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::{ReadError, RepositoryReader};
use fluxio_git::actions::GitFailure;
use fluxio_git::ask::Work;
use fluxio_git::on_demand::{all_missing, receive};
use futures::lock::Mutex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{
    AnyElement, AsyncApp, Context, ElementId, Task, TestSupportExt, WeakEntity, div, prelude::*,
};
use rust_i18n::t;

use super::ask_card::{self, asker, reason};
use super::branch_actions::{Look, button};
use super::icons;
use super::repo_view::RepoView;
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;

/// What comes from the server for the views of a repository.
#[derive(Default)]
pub(super) struct Receiving {
    /// Held by each download, waiting or under way.
    count: Arc<()>,
    /// One at a time: two could ask for the same login.
    turn: Arc<Mutex<()>>,
}

impl Receiving {
    pub(super) fn is_active(&self) -> bool {
        Arc::strong_count(&self.count) > 1
    }
}

/// Stops the download that nobody waits for any more.
struct StopOnDrop {
    cancelled: Arc<AtomicBool>,
    _count: Arc<()>,
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Which files are wanted.
enum Wanted {
    These(Vec<String>),
    All,
}

impl RepoView {
    /// Runs `read` in the background, and again once the files it lacks have come.
    pub(super) fn reading<T: Send + 'static>(
        &self,
        read: impl Fn(&dyn RepositoryReader) -> Result<T, ReadError> + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, ReadError>> {
        let (reader, read) = (self.reader.clone(), Arc::new(read));
        cx.spawn(async move |this, cx| {
            let mut asked = Vec::new();
            loop {
                let (reader, read) = (reader.clone(), read.clone());
                let answer = cx.background_spawn(async move { read(reader.as_ref()) });
                let files = match answer.await {
                    Err(ReadError::NotReceived { files, .. }) if files != asked => files,
                    answer => return answer,
                };
                asked = files.clone();
                if let Err(why) = bring(&this, Wanted::These(files.clone()), cx).await {
                    return Err(ReadError::NotReceived { files, why });
                }
            }
        })
    }

    /// Brings every file that is still on the server; fails with the reason.
    pub(super) fn receive_all(&self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        cx.spawn(async move |this, cx| bring(&this, Wanted::All, cx).await)
    }

    /// Counts the lines that could not be counted before.
    fn count_again(&mut self, cx: &mut Context<Self>) {
        let detail = self.detail().into_iter().flat_map(|detail| &detail.changes);
        if detail.into_iter().any(|change| change.is_missing) {
            self.load_detail(cx);
        }
        let compared = self.comparison.iter().flat_map(|c| &c.changes).flatten();
        if compared.into_iter().any(|change| change.is_missing) {
            self.load_comparison(cx);
        }
        self.together.count_again();
        if self.working.has_missing() {
            self.read_files_now(cx);
        }
        cx.notify();
    }
}

async fn bring(
    view: &WeakEntity<RepoView>,
    wanted: Wanted,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let cancelled = Arc::new(AtomicBool::new(false));
    let start = view.update(cx, |view, cx| {
        let guard = StopOnDrop {
            cancelled: cancelled.clone(),
            _count: view.receiving.count.clone(),
        };
        cx.notify();
        let root = view.path().to_path_buf();
        (
            guard,
            view.receiving.turn.clone(),
            root,
            ready_git(cx),
            asker(cx),
        )
    });
    let Ok((guard, turn, root, git, asker)) = start else {
        return Err(String::new());
    };
    let _turn = turn.lock().await;
    let Some((program, env)) = git.await else {
        return Err(t!("branch.failed.no_git").into_owned());
    };
    let purpose = t!("ask.for.old_files").into_owned();
    let reason = reason(purpose, &program.path, &env, &root);
    let work = Work::<()>::start(asker, &program.path.clone(), env, move |env, _| {
        let files = match &wanted {
            Wanted::These(files) => files,
            Wanted::All => &all_missing(&program.path, &env, &root, &cancelled)?,
        };
        receive(&program.path, &env, &root, files, &cancelled)
    });
    let received = ask_card::follow(work, view, reason, |_, (), _| {}, cx).await;
    drop(guard);
    let _ = view.update(cx, |view, cx| {
        if !view.is_acting() {
            // It was about this download.
            view.gave_up = false;
        }
        match received {
            Ok(()) => view.count_again(cx),
            Err(_) => cx.notify(),
        }
    });
    received.map_err(|failure| why(&failure))
}

fn why(failure: &GitFailure) -> String {
    match &failure.problem {
        Some(problem) => explain_git_problem(problem),
        // The next lines only give advice.
        None => failure.said().lines().next().unwrap_or_default().to_owned(),
    }
}

/// Why a file is not shown, when it did not come from the server.
pub(super) fn problem(error: &ReadError) -> Option<String> {
    match error {
        ReadError::NotReceived { why, .. } => {
            Some(t!("on_demand.failed", why = why).trim_end().to_owned())
        }
        _ => None,
    }
}

/// What stands where a file will be: how it comes, or why it did not and a way to try again.
pub(super) fn waiting(
    view: &RepoView,
    problem: Option<&str>,
    again: impl Fn(&mut RepoView, &mut Context<RepoView>) + 'static,
    cx: &Context<RepoView>,
) -> AnyElement {
    let text = match problem {
        Some(problem) => problem.to_owned(),
        None if view.receiving.is_active() => t!("on_demand.receiving").into_owned(),
        None => t!("status.loading").into_owned(),
    };
    let retry = problem.map(|_| {
        let label = t!("on_demand.again");
        button(
            "receive-again",
            label,
            Look::Plain,
            cx,
            move |view, _, cx| again(view, cx),
        )
    });
    div()
        .p_4()
        .flex()
        .flex_col()
        .items_start()
        .gap_3()
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .id("file-waiting")
                .test_support()
                .aria_label(text.clone())
                .child(text),
        )
        .children(retry)
        .into_any_element()
}

/// Stands for the counts of a file whose content is still on the server.
pub(super) fn mark(path: &str, cx: &Context<RepoView>) -> AnyElement {
    let text = t!("on_demand.not_here").into_owned();
    div()
        .id(ElementId::Name(format!("not-here:{path}").into()))
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .child(
            Icon::new(icons::REMOTE)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}
