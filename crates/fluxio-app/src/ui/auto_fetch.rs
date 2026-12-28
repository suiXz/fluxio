//! The fetch that starts by itself: for the repository on screen, while the window is in front.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use fluxio_core::Timestamp;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::ask::{News, Question, Work};
use fluxio_git::journal::Journal;
use fluxio_git::quiet_fetch::last_fetch;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{
    AnyElement, AsyncApp, Context, Entity, SharedString, Task, TestSupportExt, div, prelude::*,
};
use rust_i18n::t;

use super::action_names::action_name;
use super::ask_card::asker;
use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::form::{self, Choice};
use super::repo_view::RepoView;
use super::workspace::is_out_of_sight;
use super::{shell, zoomed};
use crate::git_choice::ready_git;
use crate::i18n::explain_git_problem;
use crate::keeping::recall;
use crate::model::format::{now_seconds, relative_date};
use crate::model::git_journal::ActionEnd;
use crate::settings::{AutoFetch, Settings, change_settings, settings_dir};

/// How often the time of the last fetch is looked at, and shown again.
const TICK: Duration = Duration::from_secs(20);
const FETCH: GitAction = GitAction::Fetch { remote: None };

/// When the repository was last fetched, and when it will be again.
pub(super) struct FetchClock {
    every: AutoFetch,
    is_off_here: bool,
    pub(super) is_window_active: bool,
    /// In seconds since 1970, as `tried`.
    last: Option<i64>,
    /// The last one that failed.
    tried: Option<i64>,
    paused: Option<Pause>,
    run: Option<Run>,
    /// Runs only while there is something to wait for.
    _clock: Option<Task<()>>,
}

/// Why nothing starts by itself any more, until a fetch of the user goes well.
struct Pause {
    /// `None` when the server waits for an answer.
    problem: Option<GitProblem>,
    entry: Option<usize>,
}

/// A fetch under way; dropping it stops it.
struct Run {
    cancelled: Arc<AtomicBool>,
    task: Option<Task<()>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl FetchClock {
    pub(super) fn new(is_window_active: bool) -> Self {
        Self {
            every: AutoFetch::Off,
            is_off_here: false,
            is_window_active,
            last: None,
            tried: None,
            paused: None,
            run: None,
            _clock: None,
        }
    }

    fn is_on(&self) -> bool {
        self.every != AutoFetch::Off && !self.is_off_here
    }

    fn is_due(&self, now: i64) -> bool {
        let Some(minutes) = self.every.minutes() else {
            return false;
        };
        let since = self.last.max(self.tried);
        // A time to come is one of a computer whose clock was wrong.
        since.is_none_or(|since| !(since..since + minutes * 60).contains(&now))
    }

    /// Stops the fetch under way, for an action of the user to begin once it has ended.
    pub(super) fn give_way(&mut self) -> Option<Task<()>> {
        self.run.take()?.task.take()
    }

    /// The user has fetched: the server answers again.
    pub(super) fn resume(&mut self) {
        self.last = Some(now_seconds());
        self.paused = None;
    }
}

impl RepoView {
    /// Whether a fetch that nobody asked for is under way.
    pub fn is_fetching_quietly(&self) -> bool {
        self.fetch_clock.run.is_some()
    }

    pub fn is_auto_fetch_paused(&self) -> bool {
        self.fetch_clock.paused.is_some()
    }

    /// Follows the settings, and fetches at once when it is time: the repository has just come on
    /// screen.
    pub fn wake_auto_fetch(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::load(self.settings_dir());
        self.fetch_clock.is_off_here = settings.auto_fetch_off.contains(self.path());
        self.fetch_clock.every = settings.auto_fetch;
        self.fetch_clock._clock = None;
        if self.fetch_clock.is_on() && self.fetch_clock.is_window_active {
            self.fetch_clock._clock = Some(self.start_clock(cx));
        }
        self.offer_auto_fetch(&settings, cx);
        cx.notify();
    }

    fn start_clock(&self, cx: &mut Context<Self>) -> Task<()> {
        let path = self.path().to_path_buf();
        cx.spawn(async move |this, cx| {
            loop {
                let path = path.clone();
                let last = cx.background_spawn(async move { last_fetch(&path) }).await;
                let last = last.and_then(|last| last.duration_since(UNIX_EPOCH).ok());
                let last = last.map(|last| last.as_secs() as i64);
                let goes_on = this.update(cx, |view, cx| {
                    let is_seen =
                        view.fetch_clock.is_window_active && !is_out_of_sight(cx.entity_id(), cx);
                    if is_seen {
                        view.fetch_clock.last = view.fetch_clock.last.max(last);
                        view.fetch_if_due(cx);
                        // The text says how long ago it was.
                        cx.notify();
                    }
                    is_seen
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(TICK).await;
            }
        })
    }

    fn fetch_if_due(&mut self, cx: &mut Context<Self>) {
        let has_remote = self.snapshot().is_some_and(|s| !s.remotes.is_empty());
        // What a question says must stay true until it is answered.
        let is_busy = self.is_acting() || self.prompt.is_some() || self.is_asking();
        let clock = &self.fetch_clock;
        let waits = clock.run.is_some() || clock.paused.is_some() || !clock.is_due(now_seconds());
        if has_remote && !is_busy && !waits {
            self.fetch_quietly(cx);
        }
    }

    fn fetch_quietly(&mut self, cx: &mut Context<Self>) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (stop, is_stopped) = (cancelled.clone(), cancelled.clone());
        let root = self.path().to_path_buf();
        let (git, asker) = (ready_git(cx), asker(cx));
        let journal = Journal::default();
        let noted = journal.clone();
        let task = cx.spawn(async move |this, cx| {
            let end = match git.await {
                Some((program, env)) => {
                    let path = program.path.clone();
                    let leaves_fetch_head = program.is_since(2, 29);
                    let work = Work::<bool>::start(asker, &path, env, move |env, _| {
                        let (program, root) = (program.path.clone(), root.clone());
                        let mut git = Git { program, env, root };
                        git.env.journal = Some(noted.clone());
                        git.fetch_quietly(leaves_fetch_head, &stop)
                    });
                    follow(work, &is_stopped, cx).await
                }
                None => End::Failed(GitFailure::default()),
            };
            let end = match end {
                End::Failed(_) if is_stopped.load(Ordering::Relaxed) => End::Stopped,
                end => end,
            };
            let _ = this.update(cx, |view, cx| view.end_quiet_fetch(end, &journal, cx));
        });
        self.fetch_clock.run = Some(Run {
            cancelled,
            task: Some(task),
        });
    }

    fn end_quiet_fetch(&mut self, end: End, journal: &Journal, cx: &mut Context<Self>) {
        let told = match end {
            End::Done(_) => ActionEnd::Done,
            End::Stopped => ActionEnd::Stopped,
            End::Asked | End::Failed(_) => ActionEnd::Failed,
        };
        let entry = self.note_commands(action_name(&FETCH), told, true, journal.take());
        self.fetch_clock.run = None;
        let now = Some(now_seconds());
        let has_changed = match end {
            End::Done(has_changed) => {
                self.fetch_clock.last = now;
                has_changed
            }
            // It starts again at the next tick; the action of the user reads the history again.
            End::Stopped => false,
            End::Asked => {
                let problem = None;
                self.fetch_clock.paused = Some(Pause { problem, entry });
                true
            }
            End::Failed(failure) => {
                self.fetch_clock.tried = now;
                if let Some(problem) = failure.problem.filter(needs_the_user) {
                    let problem = Some(problem);
                    self.fetch_clock.paused = Some(Pause { problem, entry });
                }
                // Another remote may have answered.
                true
            }
        };
        if has_changed {
            self.reload(cx);
        }
        cx.notify();
    }

    /// Turns it off for this repository alone, or on again.
    pub fn toggle_auto_fetch_here(&mut self, cx: &mut Context<Self>) {
        let (path, is_off) = (self.path().to_path_buf(), !self.fetch_clock.is_off_here);
        self.change_settings(
            |settings| {
                match is_off {
                    true => settings.auto_fetch_off.insert(path),
                    false => settings.auto_fetch_off.remove(&path),
                };
            },
            cx,
        );
        self.fetch_clock.paused = None;
        self.wake_auto_fetch(cx);
    }

    /// Tells once those who had Fluxio before it could fetch by itself.
    fn offer_auto_fetch(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        let has_remote = self.snapshot().is_some_and(|s| !s.remotes.is_empty());
        let is_new = settings.welcomed && !settings.auto_fetch_told;
        if !is_new || !has_remote || !self.fetch_clock.is_window_active {
            return;
        }
        self.change_settings(|settings| settings.auto_fetch_told = true, cx);
        if settings.auto_fetch == AutoFetch::Off {
            let (title, text) = (t!("auto_fetch.offer.title"), t!("auto_fetch.offer.text"));
            self.announce_auto_fetch(title.into_owned(), text.into_owned(), cx);
        }
    }

    pub(super) fn accept_auto_fetch(&mut self, cx: &mut Context<Self>) {
        change_auto_fetch(AutoFetch::PROPOSED, cx);
        self.wake_auto_fetch(cx);
    }
}

/// How a fetch that nobody asked for has ended.
enum End {
    /// Whether something has come.
    Done(bool),
    /// The server or a key waits for an answer.
    Asked,
    Failed(GitFailure),
    /// An action of the user comes first.
    Stopped,
}

/// Whether trying again would fail the same way until the user does something.
fn needs_the_user(problem: &GitProblem) -> bool {
    matches!(
        problem,
        GitProblem::LoginRefused(_)
            | GitProblem::NotAllowed { .. }
            | GitProblem::NotOnServer(_)
            | GitProblem::KeyRefused { .. }
            | GitProblem::KeyChanged(_)
            | GitProblem::UnknownHost
            | GitProblem::MissingCredentials
    )
}

/// Follows a fetch to its end: only what the user has answered before is answered.
async fn follow(mut work: Work<bool>, cancelled: &AtomicBool, cx: &mut AsyncApp) -> End {
    let mut has_asked = false;
    loop {
        let news;
        (news, work) = cx
            .background_spawn(async move { (work.next(), work) })
            .await;
        match news {
            // The key would wait for a finger that nobody knows is needed.
            Some(News::Asked(asked)) if matches!(asked.question, Question::Touch { .. }) => {
                has_asked = true;
                cancelled.store(true, Ordering::Relaxed);
            }
            // A login that was refused stays kept: the user decides what becomes of it.
            Some(News::Asked(asked)) if asked.refused => has_asked = true,
            Some(News::Asked(asked)) => match recall(&asked.question, cx).await {
                Some(answer) => asked.answer(answer),
                None => has_asked = true,
            },
            Some(News::Ended(Ok(has_changed))) => return End::Done(has_changed),
            Some(News::Ended(Err(_))) if has_asked => return End::Asked,
            Some(News::Ended(Err(failure))) => return End::Failed(failure),
            Some(_) => {}
            None => return End::Failed(GitFailure::default()),
        }
    }
}

/// Changes how often every repository is fetched.
pub(super) fn change_auto_fetch(every: AutoFetch, cx: &mut gpui_kit::App) {
    let change = |settings: &mut Settings| {
        settings.auto_fetch = every;
        settings.auto_fetch_told = true;
    };
    change_settings(&settings_dir(cx), change, cx);
    cx.refresh_windows();
}

/// The choices, `current` marked.
pub(super) fn choices(current: AutoFetch, choose: form::Choose, cx: &gpui_kit::App) -> AnyElement {
    let all = AutoFetch::ALL.map(|every| Choice {
        id: ("auto-fetch", every as usize).into(),
        name: match every.minutes() {
            None => t!("auto_fetch.off"),
            Some(60) => t!("auto_fetch.hour"),
            Some(minutes) => t!("auto_fetch.minutes", count = minutes),
        }
        .into_owned()
        .into(),
        selected: every == current,
        off: false,
        choose: choose.clone(),
    });
    form::choices(all, cx).into_any_element()
}

/// The entry of the menu of Pull, when something is fetched by itself.
pub(super) fn menu_item(view: &Entity<RepoView>, cx: &gpui_kit::App) -> Option<PopupMenuItem> {
    let clock = &view.read(cx).fetch_clock;
    let is_off_here = clock.is_off_here;
    let view = view.downgrade();
    (clock.every != AutoFetch::Off).then(|| {
        PopupMenuItem::new(t!("auto_fetch.here"))
            .checked(!is_off_here)
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |view, cx| view.toggle_auto_fetch_here(cx));
            })
    })
}

/// How long ago the last fetch was, or that there will be no other; nothing when it is turned off.
pub(super) fn status(view: &RepoView, cx: &Context<RepoView>) -> Option<AnyElement> {
    let clock = &view.fetch_clock;
    if !clock.is_on() {
        return None;
    }
    if clock.paused.is_some() {
        return Some(pill(cx));
    }
    let last = clock.last?;
    let time = Timestamp {
        seconds: last,
        offset_minutes: 0,
    };
    let ago = relative_date(time, now_seconds());
    let text = match clock.tried > clock.last {
        true => t!("auto_fetch.last", ago = ago),
        false => t!("auto_fetch.ago", ago = ago),
    };
    let text = SharedString::from(text.into_owned());
    let status = div()
        .id("toolbar-fetched")
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .text_color(shell::header(cx).quiet)
        .child(format!("· {text}"));
    Some(status.into_any_element())
}

fn pill(cx: &Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let hover = theme.list_hover;
    let text = SharedString::from(t!("auto_fetch.paused").into_owned());
    div()
        .id("fetch-paused")
        .test_support()
        .aria_label(text.clone())
        .self_center()
        .flex_none()
        .px_2()
        .rounded_full()
        .border_1()
        .border_color(theme.warning)
        .text_color(theme.warning)
        .text_xs()
        .cursor_pointer()
        .hover(move |pill| pill.bg(hover))
        .on_click(cx.listener(|view, _, _, cx| {
            view.prompt = Some(Prompt::FetchPaused);
            cx.notify();
        }))
        .child(text)
        .into_any_element()
}

/// Says why it is paused.
pub(super) fn paused_card(
    view: &RepoView,
    card: impl ParentElement + IntoElement,
    cx: &Context<RepoView>,
) -> AnyElement {
    let pause = view.fetch_clock.paused.as_ref();
    let why = match pause.and_then(|pause| pause.problem.as_ref()) {
        Some(problem) => explain_git_problem(problem),
        None => t!("auto_fetch.asked").into_owned(),
    };
    let text = format!("{why}\n{}", t!("auto_fetch.paused_text"));
    let entry = pause.and_then(|pause| pause.entry);
    let entry = entry.filter(|entry| view.journal().get(*entry).is_some());
    let see = entry.map(|entry| {
        let label = t!("journal.see");
        button(
            "paused-journal",
            label,
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.close_prompt(cx);
                view.show_in_journal(entry, cx);
            },
        )
    });
    let close = button(
        "prompt-cancel",
        t!("branch.close"),
        Look::Plain,
        cx,
        |view: &mut RepoView, _, cx| view.close_prompt(cx),
    );
    let fetch = button(
        "prompt-confirm",
        t!("auto_fetch.fetch"),
        Look::Main,
        cx,
        |view: &mut RepoView, window, cx| view.confirm_prompt(window, cx),
    );
    card.child(title(t!("auto_fetch.paused").into_owned()))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone())
                .flex()
                .flex_col()
                .gap_2()
                .text_size(zoomed(super::theme::skin(cx).text))
                .children(text.lines().map(str::to_owned)),
        )
        .child(buttons([close].into_iter().chain(see).chain([fetch])))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetch_is_due_once_its_time_has_passed() {
        let due = |last, tried| {
            let mut clock = FetchClock::new(true);
            (clock.last, clock.tried) = (last, tried);
            assert!(!clock.is_due(10_000), "it is off");
            clock.every = AutoFetch::Ten;
            clock.is_due(10_000)
        };
        assert!(due(None, None));
        assert!(due(Some(9_400), None) && !due(Some(9_401), None));
        // A failure waits its turn too.
        assert!(!due(Some(1_000), Some(9_401)) && !due(None, Some(9_500)));
        assert!(due(Some(20_000), None));
    }
}
