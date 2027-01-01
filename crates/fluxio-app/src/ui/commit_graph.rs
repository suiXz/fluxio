//! The commit-graph of git, offered on a very long history: it then shows all at once.

use std::path::PathBuf;

use fluxio_git::actions::{Git, GitFailure};
use fluxio_git::commit_graph::{self, Barrier, CommitGraph};
use fluxio_git::journal::Journal;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, App, Context, Global, Task, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::actions::ShowCommitGraph;
use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::notifications::Failure;
use super::repo_view::RepoView;
use super::theme::skin;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::model::format::{count_text, size_text};
use crate::model::git_journal::ActionEnd;
use crate::settings::Settings;

/// It is offered when more commits than this are not in one; a test sets fewer.
#[derive(Clone, Copy)]
pub struct OfferAbove(pub usize);

impl Global for OfferAbove {}

const OFFER_ABOVE: usize = 100_000;
/// What git writes for each commit, about.
const BYTES: u64 = 60;

/// What is known of the commit-graph of the repository.
#[derive(Default)]
pub(super) struct GraphFile {
    /// Nothing while it is read; the reason when it cannot be.
    known: Option<Result<CommitGraph, String>>,
    /// Whether to offer one has been looked at.
    is_checked: bool,
    is_writing: bool,
    _read: Option<Task<()>>,
}

/// What a message says of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GraphNotice {
    Offer,
    Writing,
}

type Read = Task<Result<CommitGraph, String>>;

impl RepoView {
    pub(super) fn on_show_commit_graph(
        &mut self,
        _: &ShowCommitGraph,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_commit_graph(cx);
    }

    /// Opens the window that creates, updates or deletes it.
    pub fn show_commit_graph(&mut self, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::CommitGraph);
        self.commit_graph.known = None;
        self.read_commit_graph(false, cx);
        cx.notify();
    }

    /// Once the history is read again: for the open window, or to see whether to offer one.
    pub(super) fn look_at_commit_graph(&mut self, cx: &mut Context<Self>) {
        if matches!(self.prompt, Some(Prompt::CommitGraph)) {
            return self.read_commit_graph(false, cx);
        }
        let above = offer_above(cx);
        let is_long = self.snapshot().is_some_and(|snapshot| {
            !snapshot.is_partial() && !snapshot.is_shallow && snapshot.whole().len() > above
        });
        if is_long && !std::mem::replace(&mut self.commit_graph.is_checked, true) {
            self.read_commit_graph(true, cx);
        }
    }

    fn graph_reading(&self, cx: &App) -> Option<Read> {
        let snapshot = self.snapshot().filter(|snapshot| !snapshot.is_partial())?;
        let (commits, refs) = (snapshot.whole().clone(), snapshot.refs.clone());
        let root = self.path().to_path_buf();
        Some(cx.background_spawn(async move {
            let read = commit_graph::read(&root, commits.history(), &refs);
            read.map_err(|err| err.to_string())
        }))
    }

    /// Nothing is read before the whole history is.
    fn read_commit_graph(&mut self, offers: bool, cx: &mut Context<Self>) {
        let Some(read) = self.graph_reading(cx) else {
            return;
        };
        self.commit_graph._read = Some(cx.spawn(async move |this, cx| {
            let known = read.await;
            let _ = this.update(cx, |view, cx| {
                view.commit_graph.known = Some(known);
                if offers {
                    view.offer_commit_graph(cx);
                }
                cx.notify();
            });
        }));
    }

    fn known_graph(&self) -> Option<&CommitGraph> {
        self.commit_graph.known.as_ref()?.as_ref().ok()
    }

    fn offer_commit_graph(&mut self, cx: &mut Context<Self>) {
        let Some(graph) = self.known_graph() else {
            return;
        };
        let settings = Settings::load(self.settings_dir());
        let is_told = settings.commit_graph_told.contains(&graph.shared);
        let is_enough = graph.missing <= offer_above(cx);
        if is_told || is_enough || graph.barrier.is_some() || self.commit_graph.is_writing {
            return;
        }
        let text = t!(
            "commit_graph.offer.text",
            commits = commits_text(graph.commits),
            size = expected_size(graph)
        );
        let (title, text) = (t!("commit_graph.offer.title"), text.into_owned());
        self.announce_commit_graph(title.into_owned(), text, GraphNotice::Offer, cx);
    }

    /// The user has answered: nothing is offered any more for this repository.
    pub(super) fn remember_graph_answer(&self, cx: &mut App) {
        if let Some(shared) = self.known_graph().map(|graph| graph.shared.clone()) {
            let tell = |settings: &mut Settings| {
                settings.commit_graph_told.insert(shared);
            };
            self.change_settings(tell, cx);
        }
    }

    /// Says where to find it again.
    pub(super) fn refuse_commit_graph(&mut self, cx: &mut Context<Self>) {
        let title = t!("commit_graph.refused.title").into_owned();
        self.announce(title, t!("commit_graph.refused.text").into_owned(), cx);
    }

    /// Creates it or updates it, while the user goes on working.
    pub fn write_commit_graph(&mut self, cx: &mut Context<Self>) {
        if self.commit_graph.is_writing {
            return;
        }
        self.remember_graph_answer(cx);
        self.close_graph_notices(cx);
        self.commit_graph.is_writing = true;
        let is_new = self.known_graph().is_none_or(|graph| graph.size.is_none());
        if !matches!(self.prompt, Some(Prompt::CommitGraph)) {
            let title = t!("commit_graph.writing.title").into_owned();
            let text = t!("commit_graph.writing.notice").into_owned();
            self.announce_commit_graph(title, text, GraphNotice::Writing, cx);
        }
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        let journal = Journal::default();
        let noted = journal.clone();
        cx.spawn(async move |this, cx| {
            let result = match git.await {
                Some((program, mut env)) => {
                    env.journal = Some(noted);
                    let write = cx.background_spawn(async move { write(program.path, env, root) });
                    write.await.map_err(Some)
                }
                None => Err(None),
            };
            let _ = this.update(cx, |view, cx| {
                view.end_graph_writing(result, is_new, &journal, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// A failure is `None` when there is no git to run.
    fn end_graph_writing(
        &mut self,
        result: Result<(), Option<GitFailure>>,
        is_new: bool,
        journal: &Journal,
        cx: &mut Context<Self>,
    ) {
        let end = match result {
            Ok(()) => ActionEnd::Done,
            Err(_) => ActionEnd::Failed,
        };
        let name = t!("journal.name.commit_graph").into_owned();
        let entry = self.note_commands(name, end, false, journal.take());
        self.commit_graph.is_writing = false;
        self.close_graph_notices(cx);
        if let Err(failure) = result {
            let failure = Failure {
                failure,
                journal: entry,
                ..Default::default()
            };
            self.notify_failure(t!("commit_graph.failed").into_owned(), failure, cx);
            return self.read_commit_graph(false, cx);
        }
        let Some(read) = self.graph_reading(cx) else {
            return;
        };
        self.commit_graph._read = Some(cx.spawn(async move |this, cx| {
            let known = read.await;
            let _ = this.update(cx, |view, cx| {
                // For some repositories, git writes nothing and does not say so.
                let is_there = known.as_ref().is_ok_and(|graph| graph.size.is_some());
                view.commit_graph.known = Some(known);
                view.tell_graph_written(is_there, is_new, cx);
            });
        }));
    }

    fn tell_graph_written(&mut self, is_there: bool, is_new: bool, cx: &mut Context<Self>) {
        cx.notify();
        if !is_there {
            let (title, text) = (t!("commit_graph.failed"), t!("commit_graph.nothing"));
            return self.show_failure(title.into_owned(), text.into_owned(), cx);
        }
        // The open window says it.
        if matches!(self.prompt, Some(Prompt::CommitGraph)) {
            return;
        }
        let title = match is_new {
            true => t!("commit_graph.done.title"),
            false => t!("commit_graph.done.updated"),
        };
        let text = t!("commit_graph.done.text").into_owned();
        self.announce(title.into_owned(), text, cx);
    }

    /// Deletes it: git makes the same one again in a few seconds.
    pub fn delete_commit_graph(&mut self, cx: &mut Context<Self>) {
        if self.commit_graph.is_writing {
            return;
        }
        self.remember_graph_answer(cx);
        let root = self.path().to_path_buf();
        let delete = cx.background_spawn(async move { commit_graph::delete(&root) });
        cx.spawn(async move |this, cx| {
            let deleted = delete.await;
            let _ = this.update(cx, |view, cx| {
                if let Err(err) = deleted {
                    let title = t!("commit_graph.delete_failed").into_owned();
                    view.show_failure(title, err.to_string(), cx);
                }
                view.read_commit_graph(false, cx);
            });
        })
        .detach();
    }
}

fn write(
    program: PathBuf,
    env: fluxio_git::programs::TerminalEnv,
    root: PathBuf,
) -> Result<(), GitFailure> {
    Git { program, env, root }.write_commit_graph()
}

fn offer_above(cx: &App) -> usize {
    let set = cx.try_global::<OfferAbove>();
    set.map_or(OFFER_ABOVE, |above| above.0)
}

fn commits_text(count: usize) -> String {
    let form = if count == 1 { "one" } else { "other" };
    let key = format!("commit_graph.commits.{form}");
    t!(key, count = count_text(count)).into_owned()
}

fn expected_size(graph: &CommitGraph) -> String {
    size_text(graph.commits as u64 * BYTES)
}

/// What the window says, and the button that creates or updates.
struct State {
    title: String,
    text: String,
    main: Option<(&'static str, Look)>,
}

impl State {
    fn new(title: &str, text: String) -> Self {
        Self {
            title: t!(title).into_owned(),
            text,
            main: None,
        }
    }

    fn with(self, button: &'static str, look: Look) -> Self {
        let main = Some((button, look));
        Self { main, ..self }
    }
}

fn state(file: &GraphFile) -> State {
    if file.is_writing {
        let text = t!("commit_graph.writing.text").into_owned();
        return State::new("commit_graph.writing.title", text);
    }
    let graph = match &file.known {
        None => return State::new("commit_graph.reading", String::new()),
        Some(Err(why)) => return State::new("commit_graph.unreadable", why.clone()),
        Some(Ok(graph)) => graph,
    };
    let why = match graph.barrier {
        Some(Barrier::Shallow) => Some(t!("commit_graph.barrier.shallow")),
        Some(Barrier::TurnedOff) => Some(t!("commit_graph.barrier.off")),
        Some(Barrier::Replaced) => Some(t!("commit_graph.barrier.replaced")),
        None if graph.commits == 0 => Some(t!("commit_graph.barrier.empty")),
        None => None,
    };
    if let Some(why) = why {
        let state = State::new("commit_graph.barrier.title", why.into_owned());
        return state.with("commit_graph.create", Look::Off);
    }
    let commits = commits_text(graph.commits);
    match graph.size {
        None => {
            let size = expected_size(graph);
            let text = t!("commit_graph.absent.text", commits = commits, size = size);
            State::new("commit_graph.absent.title", text.into_owned())
                .with("commit_graph.create", Look::Main)
        }
        Some(size) if graph.missing == 0 => {
            let size = size_text(size);
            let text = t!("commit_graph.ready.text", commits = commits, size = size);
            State::new("commit_graph.ready.title", text.into_owned())
        }
        Some(_) => {
            let form = if graph.missing == 1 { "one" } else { "other" };
            let key = format!("commit_graph.late.{form}");
            let text = t!(key, count = count_text(graph.missing));
            State::new("commit_graph.late.title", text.into_owned())
                .with("commit_graph.update", Look::Main)
        }
    }
}

/// The window: what there is, and what can be done.
pub(super) fn card(
    view: &RepoView,
    card: impl ParentElement + IntoElement,
    cx: &Context<RepoView>,
) -> AnyElement {
    let file = &view.commit_graph;
    let state = state(file);
    let has_file = view.known_graph().is_some_and(|graph| graph.size.is_some());
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let about = div()
        .id("commit-graph-state")
        .test_support()
        .aria_label(format!("{}\n{}", state.title, state.text))
        .p_3()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(theme.muted)
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(state.title),
        )
        .child(div().text_color(muted).child(state.text));
    let delete = (has_file && !file.is_writing).then(|| {
        let text = t!("commit_graph.delete");
        button(
            "commit-graph-delete",
            text,
            Look::Plain,
            cx,
            |view: &mut RepoView, _, cx| view.delete_commit_graph(cx),
        )
    });
    let close = button(
        "prompt-cancel",
        t!("branch.close"),
        Look::Plain,
        cx,
        |view: &mut RepoView, _, cx| view.close_prompt(cx),
    );
    let main = state.main.map(|(text, look)| {
        button(
            "commit-graph-write",
            t!(text),
            look,
            cx,
            |view: &mut RepoView, _, cx| view.write_commit_graph(cx),
        )
    });
    let text = t!("commit_graph.text").into_owned();
    card.child(title(t!("commit_graph.title")))
        .child(div().text_color(muted).child(text))
        .child(about)
        .child(buttons(delete.into_iter().chain([close]).chain(main)))
        .into_any_element()
}
