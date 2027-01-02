//! The search of the history: what the bar asks, the work in the background, what it finds.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fluxio_core::{CommitId, DiffSource, RepositoryReader, Timestamp};
use fluxio_git::actions::{GitFailure, GitProblem};
use fluxio_git::programs::{GitProgram, TerminalEnv};
use fluxio_git::search::{Found, SearchNews};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::{App, Context, Entity, SharedString, Subscription, Task, Window, prelude::*};
use rust_i18n::t;

use super::actions::Search;
use super::diff_view::SearchedText;
use super::repo_view::RepoView;
use crate::git_choice::ready_git;
use crate::i18n::{current_language, sync_placeholder};
use crate::model::search::{
    Day, Filters, SearchMode, SearchPlan, SearchQuery, SearchState, parse_day,
};
use crate::model::search_texts::SearchTexts;
use crate::model::snapshot::RepoSnapshot;

/// Pause in the typing after which the messages of the commits are read.
const TYPING_PAUSE: Duration = Duration::from_millis(150);
/// Pause in the typing after which git reads the changes: a longer work, so a longer pause.
const GIT_PAUSE: Duration = Duration::from_millis(800);
/// Letters needed for that search to start without ↵.
const GIT_LETTERS: usize = 2;
/// Least time between two updates of the graph.
const UPDATE_EVERY: Duration = Duration::from_millis(250);
/// Commits whose message is read between two looks at a stop.
const MESSAGES: usize = 1_000;

type Authors = SelectState<SearchableVec<SharedString>>;

/// Mode and text of the last search of a repository.
#[derive(Clone, Debug, Default)]
pub struct LastSearch {
    mode: SearchMode,
    text: String,
    ignore_case: bool,
}

/// How far the search is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SearchProgress {
    #[default]
    Done,
    /// Part of the commits read, from 0 to 1, and the date it has reached.
    Running(f32, Option<Timestamp>),
    Stopped(Option<Timestamp>),
    Failed(String),
    /// Old files are still on the server: the user says whether they may come.
    PartialClone,
    /// They are coming; the search starts again after them.
    Receiving,
}

/// The open search bar: its fields and what it found.
pub(super) struct SearchUi {
    pub input: Entity<InputState>,
    pub mode: SearchMode,
    pub ignore_case: bool,
    pub filters_open: bool,
    pub author: Option<String>,
    pub authors: Entity<Authors>,
    pub since: Entity<InputState>,
    pub until: Entity<InputState>,
    pub path: Entity<InputState>,
    pub current_branch: bool,
    pub state: SearchState,
    pub progress: SearchProgress,
    /// Lines of the bar at the last render: each one takes room from the graph.
    lines: usize,
    /// The history as last searched, to tell which commits are new.
    searched: Option<Arc<RepoSnapshot>>,
    /// What the commits say, read when the bar opens and again when the history changes.
    texts: Option<Arc<SearchTexts>>,
    /// What waits for these texts.
    after_texts: Option<AfterTexts>,
    reading_texts: Option<Task<()>>,
    /// Whether the list of the authors is the one of the texts.
    has_authors: Cell<bool>,
    /// The search itself, then those of the commits that came since.
    jobs: Vec<Job>,
    /// The search that starts when the typing pauses.
    waiting: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

enum AfterTexts {
    /// The search asked for.
    Search,
    /// Only the commits that came since this history, unless HEAD moved.
    New {
        before: Arc<RepoSnapshot>,
        head_moved: bool,
    },
}

/// A search in the background; dropping it stops it.
struct Job {
    cancelled: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// What a search says from the background.
enum JobNews {
    Found(Vec<Found>),
    /// Part of the commits read, and the last of them.
    Read(f32, Option<CommitId>),
    PartialClone,
    Failed(String),
}

impl SearchUi {
    fn has_texts_of(&self, snapshot: &RepoSnapshot) -> bool {
        let texts = self.texts.as_ref();
        texts.is_some_and(|texts| texts.is_of(snapshot.all_commits()))
    }

    /// Lists the authors once they are known.
    fn list_authors(&self, window: &mut Window, cx: &mut App) {
        let Some(texts) = self.texts.as_ref().filter(|_| self.filters_open) else {
            return;
        };
        if self.has_authors.replace(true) {
            return;
        }
        let names = texts.authors().into_iter().map(SharedString::from);
        let names: Vec<SharedString> = names.collect();
        let chosen = self.author.clone().map(SharedString::from);
        self.authors.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(names), window, cx);
            if let Some(chosen) = chosen {
                state.set_selected_value(&chosen, window, cx);
            }
        });
    }

    /// What the fields ask for.
    pub fn wanted(&self, cx: &App) -> SearchQuery {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        SearchQuery {
            mode: self.mode,
            text: text(&self.input),
            ignore_case: self.ignore_case && self.mode == SearchMode::Content,
            filters: Filters {
                author: self.author.clone(),
                since: typed_day(&text(&self.since), false),
                until: typed_day(&text(&self.until), true),
                path: text(&self.path),
                current_branch: self.current_branch,
            },
        }
    }

    /// Lines of the bar: the fields, the filters, the status and the hidden results.
    fn lines(&self) -> usize {
        let status = self.progress != SearchProgress::Done || self.misses_case();
        let lines = [self.filters_open, status, self.state.hidden > 0];
        1 + lines.into_iter().filter(|shown| *shown).count()
    }

    /// Nothing was found, maybe because case counts.
    pub fn misses_case(&self) -> bool {
        let query = &self.state.query;
        let done = self.progress == SearchProgress::Done;
        done && self.state.total() == 0 && query.reads_files() && !query.ignore_case
    }

    pub fn is_running(&self) -> bool {
        matches!(self.progress, SearchProgress::Running(..))
    }
}

/// Reads a day as it is written in the current language.
pub(super) fn typed_day(text: &str, end: bool) -> Option<Day> {
    parse_day(text, current_language().day_first(), end)
}

fn placeholder(mode: SearchMode) -> &'static str {
    match mode {
        SearchMode::Message => "search.placeholder.message",
        SearchMode::Content => "search.placeholder.content",
        SearchMode::File => "search.placeholder.file",
    }
}

/// Follows a change of language or of mode.
pub(super) fn sync_placeholders(view: &RepoView, window: &mut Window, cx: &mut App) {
    if let Some(search) = &view.search {
        sync_placeholder(&search.input, placeholder(search.mode), window, cx);
        sync_placeholder(&search.since, "search.filter.day", window, cx);
        sync_placeholder(&search.until, "search.filter.day", window, cx);
        sync_placeholder(&search.path, "search.filter.path_hint", window, cx);
        search.list_authors(window, cx);
    }
}

impl RepoView {
    /// What was found, when the search bar is open.
    pub fn search(&self) -> Option<&SearchState> {
        self.search.as_ref().map(|search| &search.state)
    }

    pub fn search_progress(&self) -> Option<&SearchProgress> {
        self.search.as_ref().map(|search| &search.progress)
    }

    /// Placeholder of the search input, when the search bar is open.
    pub fn search_placeholder(&self, cx: &App) -> Option<SharedString> {
        let search = self.search.as_ref()?;
        Some(search.input.read(cx).presentation().placeholder().clone())
    }

    /// Files of the selected commit that the search found.
    pub(super) fn found_files(&self) -> &[String] {
        match (self.search(), self.selected_commit_id()) {
            (Some(state), Some(id)) if self.comparison.is_none() && !self.has_several() => {
                state.files_of(&id)
            }
            _ => &[],
        }
    }

    /// The text to show in the diff of a file that the search found.
    pub(super) fn searched_text(&self, path: &str, source: &DiffSource) -> Option<SearchedText> {
        let state = self.search()?;
        let DiffSource::Commit(id) = source else {
            return None;
        };
        let found = state.files_of(id).iter().any(|found| found == path);
        (found && state.query.reads_files()).then(|| SearchedText {
            text: state.query.text.clone(),
            ignore_case: state.query.ignore_case,
        })
    }

    pub(super) fn on_search(&mut self, _: &Search, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_in_file(window, cx) || !self.free_graph(cx) {
            return;
        }
        // The field takes the keyboard, not what was behind the file.
        self.refocus = false;
        if let Some(search) = &self.search {
            search.input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            return;
        }
        let last = self.last_search.clone();
        let field = |key: &str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(t!(key)))
        };
        let mut field = field;
        let input = field(placeholder(last.mode), cx);
        let since = field("search.filter.day", cx);
        let until = field("search.filter.day", cx);
        let path = field("search.filter.path_hint", cx);
        let authors = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        input.update(cx, |input, cx| {
            input.set_value(last.text, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let mut subscriptions: Vec<Subscription> = [&input, &since, &until, &path]
            .map(|field| cx.subscribe(field, Self::on_search_field))
            .into();
        let chosen = |view: &mut Self,
                      _,
                      event: &SelectEvent<SearchableVec<SharedString>>,
                      cx: &mut Context<Self>| {
            let SelectEvent::Confirm(author) = event;
            view.set_search_author(author.as_ref().map(|name| name.to_string()), cx);
        };
        subscriptions.push(cx.subscribe(&authors, chosen));
        self.search = Some(SearchUi {
            input,
            mode: last.mode,
            ignore_case: last.ignore_case,
            filters_open: false,
            author: None,
            authors,
            since,
            until,
            path,
            current_branch: false,
            state: SearchState::default(),
            progress: SearchProgress::Done,
            lines: 1,
            searched: None,
            texts: None,
            after_texts: None,
            reading_texts: None,
            has_authors: Cell::new(false),
            jobs: Vec::new(),
            waiting: None,
            _subscriptions: subscriptions,
        });
        self.read_search_texts(cx);
        self.follow_typing(cx);
        cx.notify();
    }

    /// Reads what the commits say, unless it is known or being read.
    fn read_search_texts(&mut self, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, &self.snapshot) else {
            return;
        };
        if search.has_texts_of(snapshot) || search.reading_texts.is_some() {
            return;
        }
        let (commits, old) = (snapshot.all_commits().clone(), search.texts.clone());
        let read = cx.background_spawn(async move { SearchTexts::read(&commits, old.as_deref()) });
        search.reading_texts = Some(cx.spawn(async move |this, cx| {
            let texts = Arc::new(read.await);
            let _ = this.update(cx, |view, cx| view.hear_search_texts(texts, cx));
        }));
    }

    fn hear_search_texts(&mut self, texts: Arc<SearchTexts>, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, &self.snapshot) else {
            return;
        };
        search.texts = Some(texts);
        search.reading_texts = None;
        search.has_authors.set(false);
        if !search.has_texts_of(snapshot) {
            // The history changed meanwhile.
            return self.read_search_texts(cx);
        }
        match search.after_texts.take() {
            Some(AfterTexts::Search) => self.run_search(cx),
            Some(AfterTexts::New { before, head_moved }) => {
                self.search_since(&before, head_moved, cx)
            }
            None => {}
        }
        cx.notify();
    }

    /// Keeps the result shown in view when the bar takes more room than before.
    pub(super) fn follow_bar(&mut self) {
        let Some(search) = &mut self.search else {
            return;
        };
        let lines = search.lines();
        let grew = lines > std::mem::replace(&mut search.lines, lines);
        let row = search.state.current_row().filter(|_| grew);
        if let Some(row) = row.filter(|row| self.selected == Some(*row)) {
            self.scroll_to_row(row);
        }
    }

    fn on_search_field(
        &mut self,
        _: Entity<InputState>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.follow_typing(cx),
            InputEvent::PressEnter { .. } => self.confirm_search(cx),
            _ => {}
        }
    }

    /// Searches at each letter what is already in memory; what git must read waits for a pause, or ↵.
    fn follow_typing(&mut self, cx: &mut Context<Self>) {
        match self.search_is_late(cx) {
            Some(false) => self.run_search(cx),
            Some(true) => self.search_after_pause(cx),
            None => self.forget_waiting(),
        }
        cx.notify();
    }

    /// Starts the search when nothing changes for a while.
    fn search_after_pause(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let query = search.wanted(cx);
        let long_enough = |text: &str| text.trim().chars().count() >= GIT_LETTERS;
        let ready = long_enough(&query.text) || long_enough(&query.filters.path);
        search.waiting = ready.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(GIT_PAUSE).await;
                let _ = this.update(cx, |view, cx| view.run_search(cx));
            })
        });
    }

    fn forget_waiting(&mut self) {
        if let Some(search) = &mut self.search {
            search.waiting = None;
        }
    }

    /// Whether the fields ask for something else than what was searched, and need a pause or ↵ for it.
    fn search_is_late(&self, cx: &App) -> Option<bool> {
        let search = self.search.as_ref()?;
        let wanted = search.wanted(cx);
        (wanted != search.state.query).then(|| wanted.reads_changes())
    }

    /// Whether a search is still to start, at ↵ or after a pause.
    pub(super) fn search_waits_for_enter(&self, cx: &App) -> bool {
        self.search_is_late(cx) == Some(true)
    }

    /// ↵ starts the search asked for, then goes from one result to the next.
    fn confirm_search(&mut self, cx: &mut Context<Self>) {
        if self.search_is_late(cx).is_some() {
            self.run_search(cx);
        } else {
            self.step_search(1, cx);
        }
    }

    pub fn set_search_mode(
        &mut self,
        mode: SearchMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.input.update(cx, |input, cx| input.focus(window, cx));
        if mode == search.mode {
            return;
        }
        search.mode = mode;
        // What another mode found would be misread.
        search.jobs.clear();
        search.after_texts = None;
        search.state = SearchState::default();
        search.progress = SearchProgress::Done;
        self.follow_typing(cx);
    }

    pub fn toggle_search_case(&mut self, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.ignore_case = !search.ignore_case;
        }
        self.refine_search(cx);
    }

    pub fn toggle_search_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.filters_open = !search.filters_open;
        search.list_authors(window, cx);
        cx.notify();
    }

    pub fn set_search_author(&mut self, author: Option<String>, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.author = author;
        }
        self.refine_search(cx);
    }

    pub fn toggle_search_branch(&mut self, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.current_branch = !search.current_branch;
        }
        self.refine_search(cx);
    }

    /// Follows a filter chosen with the mouse: a search that ran already runs again.
    fn refine_search(&mut self, cx: &mut Context<Self>) {
        let ran = self.search().is_some_and(SearchState::is_active);
        match self.search_is_late(cx) {
            Some(needs_enter) if ran || !needs_enter => self.run_search(cx),
            _ => self.follow_typing(cx),
        }
    }

    /// Searches what the fields ask for; it stops the search before it.
    fn run_search(&mut self, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, self.snapshot.clone()) else {
            return;
        };
        let query = search.wanted(cx);
        search.jobs.clear();
        search.waiting = None;
        search.state = SearchState::new(query);
        search.searched = Some(snapshot.clone());
        let Some(texts) = search
            .texts
            .clone()
            .filter(|_| search.has_texts_of(&snapshot))
        else {
            search.after_texts = Some(AfterTexts::Search);
            search.progress = match search.state.is_active() {
                true => SearchProgress::Running(0.0, None),
                false => SearchProgress::Done,
            };
            self.read_search_texts(cx);
            return cx.notify();
        };
        search.after_texts = None;
        search.progress = SearchProgress::Done;
        let plan = search.state.query.plan(&snapshot, &texts, None);
        self.start_search(plan, true, cx);
    }

    /// Shows what is known at once, then reads the rest in the background.
    fn start_search(&mut self, mut plan: SearchPlan, main: bool, cx: &mut Context<Self>) {
        let found = std::mem::take(&mut plan.found).into_iter();
        let files = Vec::new;
        self.add_found(
            found
                .map(|commit| Found {
                    commit,
                    files: files(),
                })
                .collect(),
            main,
            cx,
        );
        if !plan.to_read.is_empty() {
            let job = self.search_job(plan, main, cx);
            if let Some(search) = &mut self.search {
                if main {
                    search.progress = SearchProgress::Running(0.0, None);
                }
                search.jobs.push(job);
            }
        }
        cx.notify();
    }

    /// `main` is the search asked for, not the one of the commits that came since.
    fn search_job(&mut self, plan: SearchPlan, main: bool, cx: &mut Context<Self>) -> Job {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let (reader, root) = (self.reader.clone(), self.path().to_path_buf());
        let git = plan.changes.is_some().then(|| ready_git(cx));
        let selected = self.selected_commit_id();
        let task = cx.spawn(async move |this, cx| {
            let git = match git {
                Some(git) => git.await,
                None => {
                    cx.background_executor().timer(TYPING_PAUSE).await;
                    None
                }
            };
            let (sender, mut news) = unbounded();
            let work = Work {
                reader,
                root,
                git,
                plan,
                cancelled: stop,
                news: sender,
            };
            let _work = cx.background_spawn(async move { work.run() });
            while let Some(news) = news.next().await {
                let heard = this.update(cx, |view, cx| {
                    view.hear_search(news, main, selected.as_ref(), cx)
                });
                if heard.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                if let Some(search) = view.search.as_mut().filter(|s| main && s.is_running()) {
                    search.progress = SearchProgress::Done;
                }
                cx.notify();
            });
        });
        Job {
            cancelled,
            _task: task,
        }
    }

    fn hear_search(
        &mut self,
        news: JobNews,
        main: bool,
        selected: Option<&CommitId>,
        cx: &mut Context<Self>,
    ) {
        if let JobNews::Found(found) = news {
            // The user may have gone elsewhere while nothing was found.
            let still_there = self.selected_commit_id().as_ref() == selected;
            let follow = main && still_there && self.diff_path().is_none();
            return self.add_found(found, follow, cx);
        }
        let snapshot = self.snapshot.clone();
        let Some(search) = self.search.as_mut().filter(|_| main) else {
            return;
        };
        search.progress = match news {
            JobNews::Read(part, last) => {
                let date = last.and_then(|id| {
                    let snapshot = snapshot.as_ref()?;
                    let commit = snapshot.all_commits().find(&id)?;
                    Some(commit.author.time)
                });
                SearchProgress::Running(part, date)
            }
            JobNews::PartialClone => SearchProgress::PartialClone,
            JobNews::Failed(message) => SearchProgress::Failed(message),
            JobNews::Found(_) => return,
        };
        cx.notify();
    }

    /// Adds commits to the results; `follow` selects the first one when it comes.
    fn add_found(&mut self, found: Vec<Found>, follow: bool, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, &self.snapshot) else {
            return;
        };
        let first = search.state.add(found, snapshot);
        let row = search.state.current_row().filter(|_| first && follow);
        if let Some(row) = row {
            self.select_row(row, cx);
        }
        cx.notify();
    }

    /// Brings the old files that the search lacks, then searches again.
    pub fn search_with_old_files(&mut self, cx: &mut Context<Self>) {
        if self.search_progress() != Some(&SearchProgress::PartialClone) {
            return;
        }
        let received = self.receive_all(cx);
        let task = cx.spawn(async move |this, cx| {
            let received = received.await;
            let _ = this.update(cx, |view, cx| {
                match (received, &mut view.search) {
                    (Ok(()), _) => view.run_search(cx),
                    (Err(why), Some(search)) => search.progress = SearchProgress::Failed(why),
                    (Err(_), None) => {}
                }
                cx.notify();
            });
        });
        if let Some(search) = &mut self.search {
            search.progress = SearchProgress::Receiving;
            let cancelled = Arc::default();
            let _task = task;
            search.jobs = vec![Job { cancelled, _task }];
        }
        cx.notify();
    }

    /// Stops the search; what it found stays.
    pub fn stop_search(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.jobs.clear();
        search.after_texts = None;
        if let SearchProgress::Running(_, date) = search.progress {
            search.progress = SearchProgress::Stopped(date);
        }
        cx.notify();
    }

    /// The commit the search shows, before the graph changes.
    pub(super) fn found_commit(&self) -> Option<CommitId> {
        let row = self.search()?.current_row()?;
        Some(self.snapshot()?.commits.id(row))
    }

    /// Finds the results again in a graph that changed; `current` was shown until then.
    pub(super) fn place_search(&mut self, current: Option<CommitId>) {
        if let (Some(search), Some(snapshot)) = (&mut self.search, &self.snapshot) {
            search.state.place_again(snapshot, current.as_ref());
        }
    }

    /// Searches the commits that came since the search, and only them.
    pub(super) fn search_new_commits(&mut self, head_moved: bool, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, self.snapshot.clone()) else {
            return;
        };
        let Some(before) = search.searched.replace(snapshot.clone()) else {
            return;
        };
        if search.has_texts_of(&snapshot) {
            return self.search_since(&before, head_moved, cx);
        }
        search.after_texts = Some(match search.after_texts.take() {
            Some(AfterTexts::Search) => AfterTexts::Search,
            Some(AfterTexts::New {
                before,
                head_moved: moved,
            }) => AfterTexts::New {
                before,
                head_moved: head_moved || moved,
            },
            None => AfterTexts::New { before, head_moved },
        });
        self.read_search_texts(cx);
    }

    fn search_since(&mut self, before: &RepoSnapshot, head_moved: bool, cx: &mut Context<Self>) {
        let (Some(search), Some(snapshot)) = (&mut self.search, self.snapshot.clone()) else {
            return;
        };
        let Some(texts) = search.texts.clone() else {
            return;
        };
        if head_moved && search.state.query.filters.current_branch {
            // Commits already read may have joined the branch, or left it.
            search.state = SearchState::new(search.state.query.clone());
            search.jobs.clear();
            let plan = search.state.query.plan(&snapshot, &texts, None);
            return self.start_search(plan, true, cx);
        }
        let plan = search.state.query.plan(&snapshot, &texts, Some(before));
        self.start_search(plan, false, cx);
    }

    /// Moves to the previous (-1) or next (+1) search result.
    pub fn step_search(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        if delta < 0 {
            search.state.previous();
        } else {
            search.state.next();
        }
        if let Some(row) = search.state.current_row() {
            self.pass_row(row, cx);
        }
        cx.notify();
    }

    pub fn close_search(&mut self, cx: &mut Context<Self>) {
        if let Some(search) = self.search.take() {
            self.last_search = LastSearch {
                mode: search.mode,
                text: search.input.read(cx).value().to_string(),
                ignore_case: search.ignore_case,
            };
            self.refocus = true;
            cx.notify();
        }
    }

    /// Searches the messages for `text`, in the graph; a conflict not saved keeps its place.
    pub fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.free_graph(cx) {
            return;
        }
        // Another search, without the filters of the one before.
        self.search = None;
        self.last_search = LastSearch {
            text: text.to_owned(),
            ..Default::default()
        };
        self.on_search(&Search, window, cx);
    }
}

/// A search ready to run in the background.
struct Work {
    reader: Arc<dyn RepositoryReader>,
    root: PathBuf,
    git: Option<(GitProgram, TerminalEnv)>,
    plan: SearchPlan,
    cancelled: Arc<AtomicBool>,
    news: UnboundedSender<JobNews>,
}

impl Work {
    fn say(&self, news: JobNews) {
        // The search bar may be closed already.
        let _ = self.news.unbounded_send(news);
    }

    fn run(&self) {
        match &self.plan.changes {
            None => self.read_messages(),
            Some(_) => self.read_changes(),
        }
    }

    fn with_text(&self, ids: &[CommitId]) -> Vec<CommitId> {
        let text = self.plan.message.as_deref().unwrap_or_default();
        let found = self.reader.find_in_messages(ids, text, &self.cancelled);
        found.unwrap_or_default()
    }

    fn read_messages(&self) {
        let mut outbox = Outbox::new(self);
        let total = self.plan.to_read.len();
        for (i, ids) in self.plan.to_read.chunks(MESSAGES).enumerate() {
            if self.cancelled.load(Ordering::Relaxed) {
                return;
            }
            let found = self.with_text(ids).into_iter();
            let found = found.map(|commit| Found {
                commit,
                files: Vec::new(),
            });
            outbox.found.extend(found);
            let read = i * MESSAGES + ids.len();
            outbox.read = Some((read as f32 / total as f32, ids.last().cloned()));
            outbox.send_if_due();
        }
        outbox.send();
    }

    fn read_changes(&self) {
        let (Some(changes), Some((program, env))) = (&self.plan.changes, &self.git) else {
            return self.say(JobNews::Failed(t!("branch.failed.no_git").into_owned()));
        };
        let mut ids = self.plan.to_read.clone();
        if self.plan.message.is_some() {
            let written = &self.plan.written;
            let others: Vec<CommitId> = ids
                .iter()
                .filter(|id| !written.contains(id))
                .cloned()
                .collect();
            let found: HashSet<CommitId> = self.with_text(&others).into_iter().collect();
            ids.retain(|id| written.contains(id) || found.contains(id));
        }
        let mut outbox = Outbox::new(self);
        let heard = |news| {
            match news {
                SearchNews::Found(found) => outbox.found.extend(found),
                SearchNews::Searched(count) => {
                    let last = count.checked_sub(1).and_then(|i| ids.get(i)).cloned();
                    outbox.read = Some((count as f32 / ids.len().max(1) as f32, last));
                }
            }
            outbox.send_if_due();
        };
        let ended = changes.run(&program.path, env, &self.root, &ids, &self.cancelled, heard);
        outbox.send();
        match ended {
            Err(failure) if failure.problem == Some(GitProblem::FilesNotReceived) => {
                self.say(JobNews::PartialClone);
            }
            Err(failure) if failure != GitFailure::default() => {
                let message = failure
                    .message
                    .lines()
                    .last()
                    .unwrap_or_default()
                    .to_owned();
                self.say(JobNews::Failed(message));
            }
            _ => {}
        }
    }
}

/// Keeps what is found until it is time to draw the graph again.
struct Outbox<'a> {
    work: &'a Work,
    found: Vec<Found>,
    read: Option<(f32, Option<CommitId>)>,
    /// The first results go at once.
    sent: Option<Instant>,
}

impl<'a> Outbox<'a> {
    fn new(work: &'a Work) -> Self {
        Self {
            work,
            found: Vec::new(),
            read: None,
            sent: None,
        }
    }

    fn send_if_due(&mut self) {
        if self.sent.is_none_or(|sent| sent.elapsed() >= UPDATE_EVERY) {
            self.send();
        }
    }

    fn send(&mut self) {
        if !self.found.is_empty() {
            let found = std::mem::take(&mut self.found);
            self.work.say(JobNews::Found(found));
        }
        if let Some((part, last)) = self.read.take() {
            self.work.say(JobNews::Read(part, last));
        }
        self.sent = Some(Instant::now());
    }
}
