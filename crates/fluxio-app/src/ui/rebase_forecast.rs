//! What the plan of a rebase says before it runs: where it would stop, and the commits it leaves.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use fluxio_core::{CommitId, RebaseAction, RebasePlan};
use fluxio_git::actions::Git;
use fluxio_git::rehearsal::{Forecast, Rehearsal, Untold};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, IntoElement, Pixels, Task, TestSupportExt, canvas, div,
    prelude::*, px,
};
use rust_i18n::t;

use super::patch_apply::StopOnDrop;
use super::rebase_plan::OpenPlan;
use super::repo_view::RepoView;
use super::signs::Sign;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;

/// How long the plan stays as it is before it is tried out.
const PAUSE: Duration = Duration::from_millis(300);

/// Width of the list of what is left, and of the plan it takes to show it.
const AFTER_WIDTH: f32 = 220.;
const ROOM: f32 = 660.;

/// What is known of the conflicts of a plan.
#[derive(Default)]
pub(super) struct PlanForecast {
    /// The commits it is about, the oldest first.
    commits: Option<Vec<CommitId>>,
    /// Nothing while git looks.
    told: Option<Result<Forecast, Untold>>,
    tried: Arc<Mutex<Option<Rehearsal>>>,
    running: Option<(Task<()>, StopOnDrop)>,
    /// How wide the plan was drawn.
    width: Rc<Cell<Pixels>>,
}

/// The files of a conflict in a few words.
pub(super) fn files_text(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [file] => file.clone(),
        [file, _] => t!("rebase.files.one", file = file, count = 1).into_owned(),
        [file, others @ ..] => {
            t!("rebase.files.other", file = file, count = others.len()).into_owned()
        }
    }
}

impl RepoView {
    /// Tries the plan out in the background, once it stays as it is.
    pub(super) fn rehearse_plan(&mut self, cx: &mut Context<Self>) {
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        let Some(open) = self.center.plan_mut() else {
            return;
        };
        let kept = open.plan.steps.iter().rev();
        let kept = kept.filter(|step| step.action != RebaseAction::Drop);
        let commits: Vec<CommitId> = kept.map(|step| step.commit.clone()).collect();
        // A squash or a new message changes nothing to the conflicts.
        if open.forecast.commits.as_ref() == Some(&commits) {
            return;
        }
        let is_first = open.forecast.commits.is_none();
        open.forecast.commits = Some(commits.clone());
        open.forecast.told = None;
        let (tried, onto) = (open.forecast.tried.clone(), open.onto.clone());
        let stopped = Arc::<AtomicBool>::default();
        let stop = StopOnDrop(stopped.clone());
        let task = cx.spawn(async move |this, cx| {
            if !is_first {
                cx.background_executor().timer(PAUSE).await;
            }
            let told = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let git = Git { program, env, root };
                    let look = cx.background_spawn(async move {
                        let mut tried = tried.lock().unwrap_or_else(PoisonError::into_inner);
                        git.rehearse(&mut tried, &onto, &commits, &stopped)
                    });
                    look.await
                }
                None => Err(Untold::Unreadable),
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(open) = view.center.plan_mut() {
                    open.forecast.told = Some(told);
                    cx.notify();
                }
            });
        });
        open.forecast.running = Some((task, stop));
    }
}

impl PlanForecast {
    fn commit(&self, place: usize) -> Option<&CommitId> {
        self.commits.as_ref()?.get(place)
    }

    /// The commit the rebase would stop at, and the files in conflict.
    fn stop(&self) -> Option<(&CommitId, &[String])> {
        let stop = self.told.as_ref()?.as_ref().ok()?.stop.as_ref()?;
        Some((self.commit(stop.at)?, &stop.files))
    }

    fn is_doubtful(&self, commit: &CommitId) -> bool {
        let forecast = self.told.as_ref().and_then(|told| told.as_ref().ok());
        let stop = forecast.and_then(|forecast| forecast.stop.as_ref());
        stop.is_some_and(|stop| {
            let mut doubtful = stop.doubtful.iter();
            doubtful.any(|&place| self.commit(place) == Some(commit))
        })
    }

    /// What is said over the rows.
    pub(super) fn banner(&self, plan: &RebasePlan, cx: &App) -> Option<AnyElement> {
        if self.commits.as_ref()?.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let quiet = (None, theme.muted_foreground);
        let ((sign, color), text) = match &self.told {
            None => (quiet, t!("rebase.looking")),
            Some(Err(Untold::OldGit)) => (quiet, t!("rebase.old_git")),
            Some(Err(_)) => (quiet, t!("rebase.untold")),
            Some(Ok(forecast)) => match self.stop() {
                Some((commit, files)) => {
                    let mut steps = plan.steps.iter();
                    let step = steps.find(|step| step.commit == *commit)?;
                    let files = files_text(files);
                    let text = t!("rebase.will_stop", name = step.summary, files = files);
                    ((Some(Sign::Alert), theme.warning), text)
                }
                None if forecast.checked < forecast.total => {
                    (quiet, t!("rebase.checked_up_to", count = forecast.checked))
                }
                None => ((Some(Sign::Check), theme.success), t!("rebase.clean")),
            },
        };
        let text = text.into_owned();
        let banner = div()
            .id("plan-forecast")
            .test_support()
            .aria_label(text.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(zoomed(skin(cx).row_radius))
            .bg(color.opacity(0.12))
            .text_xs()
            .children(sign.map(|sign| div().flex_none().text_color(color).child(sign)))
            .child(div().min_w_0().child(text));
        Some(banner.into_any_element())
    }

    /// What the row of a commit says of its conflicts.
    pub(super) fn mark(&self, index: usize, plan: &RebasePlan, cx: &App) -> Option<AnyElement> {
        let step = &plan.steps[index];
        if step.action == RebaseAction::Drop {
            return None;
        }
        let stops = self.stop().filter(|(commit, _)| **commit == step.commit);
        let text = match stops {
            Some((_, files)) => t!("rebase.conflict_in", files = files_text(files)),
            None if self.is_doubtful(&step.commit) => t!("rebase.maybe"),
            None => return None,
        };
        let theme = cx.theme();
        let text = text.into_owned();
        let mark = div()
            .id(("plan-conflict", index))
            .test_support()
            .aria_label(text.clone())
            .text_xs()
            .truncate()
            .map(|mark| match stops.is_some() {
                // The name of the commit gives way first, but not all of it.
                true => mark
                    .max_w(gpui_kit::relative(0.4))
                    .px_2()
                    .rounded(zoomed(skin(cx).label_radius))
                    .bg(theme.warning.opacity(0.18))
                    .text_color(theme.warning),
                false => mark.flex_none().text_color(theme.muted_foreground),
            })
            .child(text);
        Some(mark.into_any_element())
    }
}

/// The commits that will be left, at the right of the plan when there is room.
pub(super) fn after(open: &OpenPlan, zoom: f32, cx: &App) -> Option<AnyElement> {
    if open.forecast.width.get() < px(ROOM * zoom) {
        return None;
    }
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let steps = &open.plan.steps;
    let stop = open.forecast.stop().map(|(commit, _)| commit);
    let left = open.plan.outcome().into_iter().enumerate();
    let left = left.map(|(place, commit)| {
        let mut rows = std::iter::once(&commit.root).chain(&commit.joined);
        let stops = rows.any(|&row| Some(&steps[row].commit) == stop);
        let names = commit.joined.iter().map(|&row| {
            let name = steps[row].summary.as_str();
            t!("rebase.after.name", name = name).into_owned()
        });
        let names: Vec<String> = names.collect();
        let note = match names.is_empty() {
            false => Some(t!("rebase.after.with", names = names.join(", ")).into_owned()),
            true => (commit.is_reworded).then(|| t!("rebase.after.reworded").into_owned()),
        };
        let spoken = match &note {
            Some(note) => format!("{}, {note}", commit.title),
            None => commit.title.clone(),
        };
        let dot = match stops {
            true => theme.warning,
            false => theme.info,
        };
        div()
            .id(("plan-after", place))
            .test_support()
            .aria_label(spoken)
            .flex()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex_none()
                    .mt(zoomed(6.))
                    .size(zoomed(8.))
                    .rounded_full()
                    .bg(dot),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(commit.title)
                    .children(note.map(|note| div().text_xs().text_color(muted).child(note))),
            )
    });
    let list = div()
        .id("plan-after-list")
        .flex_none()
        .w(zoomed(AFTER_WIDTH))
        .h_full()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(border)
        .px_3()
        .py_2()
        .child(
            div()
                .pb_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t!("rebase.after.title")),
        )
        .children(left);
    Some(list.into_any_element())
}

/// Draws the plan again when the list of what is left gets the room it takes, or loses it.
pub(super) fn follow_width(open: &OpenPlan, cx: &Context<RepoView>) -> impl IntoElement + use<> {
    let (width, view) = (open.forecast.width.clone(), cx.weak_entity());
    let measure =
        move |bounds: gpui_kit::Bounds<Pixels>, _: &mut gpui_kit::Window, cx: &mut App| {
            if width.replace(bounds.size.width) != bounds.size.width {
                let view = view.clone();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |_, cx| cx.notify());
                });
            }
        };
    canvas(measure, |_, _, _, _| ()).absolute().size_full()
}
