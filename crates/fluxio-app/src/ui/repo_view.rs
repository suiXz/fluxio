use std::collections::{BTreeSet, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use fluxio_core::{
    ChangeArea, CommitDetails, CommitId, DiffSource, FileChange, GitRef, Head, ReadError, RefKind,
    RepositoryReader, Submodule,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{
    ActiveTheme, ResizableState, VirtualListScrollHandle, h_resizable, resizable_panel,
};
use gpui_kit::{
    App, Context, Entity, FocusHandle, Pixels, ScrollStrategy, SharedString, Size, Subscription,
    Task, TestSupportExt, Window, div, point, prelude::*, px, size,
};
use rust_i18n::t;

use fluxio_git::actions::{GitAction, GitProblem, MergeMode, PullMode};
use fluxio_git::hook_run::{FailedHook, RunningHook};
use fluxio_git::identity::UserConfig;
use fluxio_git::large_files::LargeFile;
use fluxio_git::local_merges::Accepted;
use fluxio_git::signature::Checked;
use fluxio_git::{RepoChange, RepositoryWatcher};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};

use super::actions::{
    FocusRefsFilter, REPO_VIEW, SelectNext, SelectPrevious, ToggleAuthorColumn, ToggleDateColumn,
    ToggleRefsPanel, ToggleShaColumn,
};
use super::after_checkout::AfterCheckout;
use super::ask_card::AskCard;
use super::auto_fetch::FetchClock;
use super::branch_actions::{self, Prompt};
use super::branch_drop::DropMenu;
use super::branch_hover::BranchHover;
use super::branch_picks::BranchPicks;
use super::center::{Center, Shown};
use super::code_selection::CodeSelection;
use super::column_resize::Resizing;
use super::commit_files::CommitFiles;
use super::commit_form::{CommitForm, CommitPush};
use super::commit_graph::GraphFile;
use super::connections::ssh_folder;
use super::diff_view::{self, DiffDocument, Find, SearchedText, Unfolded};
use super::file_editor::{Then, unsaved_diff};
use super::file_history::FileHistory;
use super::file_search::FileSearch;
use super::file_tree::FileFolders;
use super::forge::Pulls;
use super::history_search::{self, LastSearch, SearchUi};
use super::hooks_window::{HookRuns, OpenHooks};
use super::image_diff::ImageView;
use super::incomplete;
use super::journal_panel::JournalPanel;
use super::line_staging::LineSelection;
use super::notifications::{self, News, Notifications};
use super::on_demand::{self, Receiving};
use super::profile::RepoProfile;
use super::reflog_panel::ReflogPanel;
use super::stash_files::StashPicks;
use super::terminal_panel::{self, TerminalPanel};
use super::theme::skin;
use super::undo::{LastAction, MessageMove, Undone};
use super::working::Working;
use super::{
    BASE_REM, blame_view, commit_list, conflict_editor, conflict_list, detail_panel, file_editor,
    operation_banner, rebase_plan, refs_panel, search_bar, shell, toolbar, zoomed,
};
use crate::accounts::Known as Accounts;
use crate::git_choice::ready_git;
use crate::host;
use crate::i18n::{explain_read_error, sync_placeholder};
use crate::model::column_widths::{ColumnWidths, SizedColumn};
use crate::model::panel_widths::PanelWidths;
use crate::model::ref_tree::{
    PanelRow, SectionKind, add_bare_remotes, flow_section, folder_key, panel_rows, ref_tree,
    submodule_section, worktree_section,
};
use crate::model::search::found_first;
use crate::model::selection::Selection;
use crate::model::snapshot::{RepoSnapshot, Shape};
use crate::settings::{
    Column, Columns, DiffLayout, Draft, Settings, change_settings, set_edits_files,
};

const REFS_PANEL_WIDTH: f32 = 240.0;
/// Room for both buttons of the unstaged files in every language.
const DETAIL_PANEL_WIDTH: f32 = 340.0;
const RAIL_WIDTH: f32 = 40.0;

/// Lines kept in view above a place where the searched text is.
pub(super) const LINES_ABOVE_FIND: usize = 3;

/// Pause after which commits passed with a held arrow have settled on one; longer than a key repeat.
const SETTLE_DELAY: Duration = Duration::from_millis(150);

/// Moment the app started; used by `FLUXIO_TIMING`.
pub static LAUNCHED_AT: OnceLock<Instant> = OnceLock::new();

/// What a repository asks of the window around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoEvent {
    /// Shows this repository in its tab, new unless it is open already.
    OpenRepo(PathBuf),
    /// Closes the tab of this repository, which is about to be deleted.
    CloseRepo(PathBuf),
    /// Git asks something, or does not any more.
    Asks,
}

impl gpui_kit::EventEmitter<RepoEvent> for RepoView {}

pub enum LoadState {
    Loading,
    Ready,
    Failed(String),
}

/// One open repository: its snapshot, the selection and the panels around the commit list.
pub struct RepoView {
    pub(super) reader: Arc<dyn RepositoryReader>,
    path: PathBuf,
    settings_dir: PathBuf,
    /// Refs hidden from the graph, found again at the next opening.
    hidden_keys: BTreeSet<String>,
    columns: Columns,
    column_widths: ColumnWidths,
    /// The edge of a column being dragged.
    pub(super) resizing: Option<Resizing>,
    /// Width of the commit list at the last frame, at 100 % zoom.
    pub(super) list_width: Option<f32>,
    pub(super) sideways: super::sideways::Sideways,
    state: LoadState,
    /// Last refresh error while an older snapshot stays on screen.
    refresh_error: Option<String>,
    pub(super) snapshot: Option<Arc<RepoSnapshot>>,
    pub(super) selected: Option<usize>,
    /// The commits chosen with the selected one.
    pub(super) selection: Selection,
    pub(super) working: Working,
    pub(super) stash_picks: StashPicks,
    /// The last stash renamed: its old commit, then the new one, which stays selected.
    pub(super) renamed_stash: Option<(CommitId, CommitId)>,
    pub(super) form: CommitForm,
    /// Text to write in the form at the next render.
    pub(super) fill_form: Option<Draft>,
    /// The selection goes to HEAD when it next moves, unless the user selects something before.
    pub(super) follow_head: bool,
    pub(super) branch_picks: BranchPicks,
    pub(super) hover: BranchHover,
    /// Full name of the branch kept in the first column of the graph.
    pub(super) pinned: Option<String>,
    /// Full name of the branch being dragged; may be left from a drag that ended nowhere.
    pub(super) dragged: Option<String>,
    pub(super) drop_menu: Option<DropMenu>,
    /// What waits for the checkout that was started for it.
    pub(super) after_checkout: Option<AfterCheckout>,
    pub(super) prompt: Option<Prompt>,
    pub(super) prompt_focus: FocusHandle,
    /// What git asks while it acts, over everything else.
    pub(super) ask: Option<Entity<AskCard>>,
    /// The user has not answered during the action under way.
    pub(super) gave_up: bool,
    /// Git acting on the repository.
    pub(super) _action: Option<Task<()>>,
    pub(super) line_selection: LineSelection,
    pub(super) code_selection: CodeSelection,
    pub(super) _patch: Option<Task<()>>,
    /// Actions asked while the index was being changed.
    pub(super) queue: VecDeque<GitAction>,
    /// Folder of the worktree being added, opened in a tab once it is there.
    pub(super) open_added: Option<PathBuf>,
    /// Submodules as last compared, to tell which ones the parent left behind.
    pub(super) submodules_seen: Option<Arc<Vec<Submodule>>>,
    /// Set once git has been running long enough to be worth saying.
    pub(super) acting_slowly: bool,
    /// What Git LFS is sending or receiving.
    pub(super) large_file: Option<LargeFile>,
    /// The large files that git went on without.
    pub(super) left_out: Option<GitProblem>,
    /// The hook that git waits for, once it is long.
    pub(super) hook: Option<RunningHook>,
    /// The hook that failed once the work was done.
    pub(super) late_hook: Option<Box<FailedHook>>,
    pub(super) hook_runs: HookRuns,
    /// The last commit was made here: what it changed is known.
    pub(super) own_commit: bool,
    /// The window of the hooks, while it is open.
    pub(super) hooks: Option<OpenHooks>,
    pub(super) _slow: Option<Task<()>>,
    pub(super) changing_index: bool,
    /// Set to stop git while it talks to a remote.
    pub(super) network: Option<Arc<AtomicBool>>,
    /// What to announce once the repository is read again.
    pub(super) news: Option<News>,
    /// A push asked with a commit, until it has ended.
    pub(super) commit_push: Option<CommitPush>,
    /// What the Pull button does in this repository.
    pub(super) pull_mode: PullMode,
    /// A pull by rebase takes the local merges apart without asking.
    pub(super) flat_pulls: bool,
    /// How a merge started from the graph joins, in this repository.
    pub(super) merge_mode: MergeMode,
    /// The last merge asked for, offered again with a merge commit when it cannot move forward.
    pub(super) last_merge: Option<GitAction>,
    /// The last rebase asked for, offered again with the changed files put aside.
    pub(super) last_rebase: Option<GitAction>,
    /// How the last pull was asked.
    pub(super) last_pull: (PullMode, Accepted),
    /// Set while a rebase rewrites commits already pushed, to offer a force push at its end.
    pub(super) offer_force_push: bool,
    /// The last action started here, while it can be undone.
    pub(super) last_action: Option<LastAction>,
    /// The action being undone, taken again if its undo fails.
    pub(super) undoing: Option<LastAction>,
    /// The action just undone, while it can be done again.
    pub(super) redo: Option<LastAction>,
    /// The action being done again.
    pub(super) redoing: Option<LastAction>,
    /// What is being undone, announced once it is back.
    pub(super) undone: Option<Undone>,
    /// The message of the commit being taken back or put again.
    pub(super) message_moves: Option<MessageMove>,
    pub(super) notifications: Notifications,
    pub(super) profile: RepoProfile,
    pub(super) list_focus: FocusHandle,
    pub(super) scroll: VirtualListScrollHandle,
    pub(super) row_sizes: Rc<Vec<Size<Pixels>>>,
    /// The rows whose texts were last asked for ahead of the scrolling.
    texts_around: Option<Range<usize>>,
    /// Height of a commit row in the theme, followed at each render like the zoom.
    commit_row: f32,
    /// Zoom of the window, followed at each render.
    pub(super) zoom: f32,
    pub(super) refs_filter: Entity<InputState>,
    pub(super) refs_visible: bool,
    pub(super) expanded_folders: HashSet<String>,
    pub(super) collapsed_sections: HashSet<SectionKind>,
    refs_rows: Rc<Vec<PanelRow>>,
    refs_rows_key: Option<(usize, String, u64)>,
    refs_version: u64,
    detail: Option<CommitDetails>,
    /// The signature of that commit, once git has checked it.
    signature: Option<(CommitId, Checked)>,
    _signature: Option<Task<()>>,
    /// The commit list, or what takes its place.
    pub(super) center: Center,
    diff_layout: DiffLayout,
    pub(super) images: ImageView,
    pub(super) diff_wrap: bool,
    /// The files in conflict that are open in another application.
    pub(super) merging_outside: BTreeSet<String>,
    /// The file being saved from the conflict editor, to say that it is resolved.
    pub(super) saving_conflict: Option<String>,
    /// The user was told that putting this file back in conflict drops their result.
    pub(super) unresolve_asked: Option<String>,
    pub(super) diff_whole_file: bool,
    pub(super) folders: FileFolders,
    pub(super) commit_files: CommitFiles,
    pub(super) diff_scroll: VirtualListScrollHandle,
    pub(super) _blame_load: Option<Task<()>>,
    pub(super) blame_scroll: VirtualListScrollHandle,
    pub(super) refs_scroll: VirtualListScrollHandle,
    pub(super) files_scroll: VirtualListScrollHandle,
    pub(super) staged_scroll: VirtualListScrollHandle,
    pub(super) history_scroll: VirtualListScrollHandle,
    pub(super) reflog_scroll: VirtualListScrollHandle,
    pub(super) diff_focus: FocusHandle,
    /// Something was closed: what stands in the middle takes the keyboard at the next render.
    pub(super) refocus: bool,
    pub(super) search: Option<SearchUi>,
    /// Looks for a text in the open file.
    pub(super) file_search: Option<FileSearch>,
    /// What was last searched here, offered again by the next search.
    pub(super) last_search: LastSearch,
    timing_reported: bool,
    _load: Option<Task<()>>,
    /// The graph is being laid out again, as it is to be shown now.
    _reshape: Option<Task<()>>,
    /// The ref to select once the graph shows it.
    reveal_next: Option<GitRef>,
    _detail_load: Option<Task<()>>,
    /// Commit whose details were last asked for.
    detail_wanted: Option<CommitId>,
    /// Running while commits are passed quickly, one after the other.
    _settling: Option<Task<()>>,
    pub(super) comparison: Option<Comparison>,
    compare_base: Option<usize>,
    _compare_load: Option<Task<()>>,
    pub(super) history: Option<FileHistory>,
    pub(super) _history_load: Option<Task<()>>,
    pub(super) reflog: Option<ReflogPanel>,
    pub(super) terminal: TerminalPanel,
    pub(super) journal: JournalPanel,
    pub(super) fetch_clock: FetchClock,
    pub(super) commit_graph: GraphFile,
    pub(super) pulls: Pulls,
    pub(super) _reflog_load: Option<Task<()>>,
    pub(super) _reflog_commit_load: Option<Task<()>>,
    /// Reads what a branch put back would change.
    pub(super) _reset_load: Option<Task<()>>,
    pub(super) receiving: Receiving,
    _diff_load: Option<Task<()>>,
    /// What the open diff is being prepared for: the lines shown, a dark theme.
    pub(super) diff_wanted: Option<(Unfolded, bool)>,
    pub(super) _diff_rebuild: Option<Task<()>>,
    _changes: Option<Task<()>>,
    _watcher: Option<RepositoryWatcher>,
    _subscriptions: Vec<Subscription>,
}

/// Two commits compared: the changes from `base` to `target`.
pub struct Comparison {
    /// The files on disk when there is no commit.
    pub base: Option<CommitId>,
    pub target: Option<CommitId>,
    pub base_label: String,
    pub target_label: String,
    /// `None` while loading.
    pub changes: Option<Vec<FileChange>>,
}

impl Comparison {
    /// The versions compared; none when both sides are the files on disk.
    fn source(&self) -> Option<DiffSource> {
        Some(match (&self.base, &self.target) {
            (Some(base), Some(target)) => DiffSource::Between(base.clone(), target.clone()),
            (base, target) => DiffSource::Now {
                from: base.as_ref().or(target.as_ref())?.clone(),
                backwards: base.is_none(),
            },
        })
    }

    /// Whether it changes with the files on disk.
    pub(super) fn follows_disk(&self) -> bool {
        self.base.is_none() || self.target.is_none()
    }
}

/// The file diff shown in place of the commit list.
pub(super) struct OpenDiff {
    pub(super) path: String,
    /// `None` compares the file on the disk with what is typed and not saved.
    source: Option<DiffSource>,
    pub(super) document: Option<DiffDocument>,
    current_hunk: usize,
    /// The text searched in the history, shown in the lines.
    pub(super) searched: Option<SearchedText>,
    current_find: usize,
    /// Images of any size are drawn: the user asked for it.
    any_size: bool,
    /// Why it cannot be shown.
    problem: Option<String>,
}

impl OpenDiff {
    /// The place of the searched text that is shown.
    pub(super) fn shown_find(&self) -> Option<&Find> {
        self.document.as_ref()?.finds.get(self.current_find)
    }

    /// Marks what the bar over the file looks for, or without it what the history was searched for;
    /// the place shown stays so if it is still there.
    pub(super) fn mark(&mut self, typed: Option<Option<SearchedText>>) {
        let shown = self.shown_find().cloned();
        let Some(document) = &mut self.document else {
            return;
        };
        match &typed {
            Some(typed) => document.look_for(typed.as_ref(), true),
            None => document.look_for(self.searched.as_ref(), false),
        }
        let last = document.finds.len().saturating_sub(1);
        let again = document
            .finds
            .iter()
            .position(|find| Some(find) == shown.as_ref());
        self.current_find = again.unwrap_or(self.current_find.min(last));
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn source(&self) -> Option<DiffSource> {
        self.source.clone()
    }

    pub fn is_working(&self) -> bool {
        matches!(self.source, Some(DiffSource::Working(_)))
    }

    pub fn is_unsaved(&self) -> bool {
        self.source.is_none()
    }

    /// Whether the text typed in the file at `path` may stay behind this diff.
    pub fn may_hide(&self, path: &str) -> bool {
        self.path == path && (self.is_working() || self.is_unsaved())
    }
}

/// Frees a history away from the window: a long one takes time.
fn free(history: impl Send + 'static, cx: &App) {
    cx.background_spawn(async move { drop(history) }).detach();
}

/// Rows whose texts are read ahead, above and below the ones on screen.
const TEXTS_AROUND: usize = 200;

fn row_sizes(count: usize, height: f32) -> Rc<Vec<Size<Pixels>>> {
    Rc::new(vec![size(px(1.), px(height)); count])
}

impl RepoView {
    pub fn new(
        reader: Arc<dyn RepositoryReader>,
        path: PathBuf,
        settings_dir: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        window.set_window_title(&format!("Fluxio — {name}"));
        let list_focus = cx.focus_handle();
        list_focus.focus(window, cx);
        let refs_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("refs.filter_placeholder")));
        let filter_changes = cx.subscribe(&refs_filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        // Some changes are only noticed here: Linux cannot watch every folder of a huge repository.
        let window_shown = cx.observe_window_activation(window, |view, window, cx| {
            view.fetch_clock.is_window_active = window.is_window_active();
            if window.is_window_active() {
                view.wake_auto_fetch(cx);
                view.wake_pulls(cx);
                view.files_changed(cx);
                view.read_hooks(cx);
                view.read_profile(cx);
            }
        });
        // The user signs in, or out, from any window.
        let signed = cx.observe_global::<Accounts>(|view, cx| view.follow_pulls(cx));
        let settings = Settings::load(settings_dir);
        let form = CommitForm::new(settings.drafts.get(&path).cloned(), window, cx);
        let pull_mode = settings.pull_mode(&path);
        let flat_pulls = settings.pulls_flat(&path);
        let merge_mode = settings.merge_mode(&path);
        let mut view = Self {
            reader,
            pinned: settings.pinned_branches.get(&path).cloned(),
            hidden_keys: settings.hidden_refs.get(&path).cloned().unwrap_or_default(),
            path,
            settings_dir: settings_dir.to_path_buf(),
            columns: settings.columns,
            column_widths: settings.column_widths,
            terminal: TerminalPanel::new(&settings),
            journal: JournalPanel::default(),
            fetch_clock: FetchClock::new(window.is_window_active()),
            commit_graph: GraphFile::default(),
            pulls: Pulls::default(),
            resizing: None,
            list_width: None,
            sideways: Default::default(),
            diff_layout: settings.diff_layout,
            images: ImageView::new(cx),
            diff_wrap: settings.diff_wrap,
            merging_outside: BTreeSet::new(),
            saving_conflict: None,
            unresolve_asked: None,
            diff_whole_file: settings.diff_whole_file,
            folders: FileFolders::new(settings.file_layout),
            commit_files: CommitFiles::new(window, cx),
            state: LoadState::Loading,
            refresh_error: None,
            snapshot: None,
            selected: None,
            selection: Selection::default(),
            working: Working::default(),
            stash_picks: StashPicks::default(),
            renamed_stash: None,
            form,
            fill_form: None,
            follow_head: false,
            branch_picks: BranchPicks::default(),
            hover: BranchHover::default(),
            dragged: None,
            drop_menu: None,
            after_checkout: None,
            prompt: None,
            prompt_focus: cx.focus_handle(),
            ask: None,
            gave_up: false,
            _action: None,
            line_selection: LineSelection::default(),
            code_selection: CodeSelection::default(),
            _patch: None,
            queue: VecDeque::new(),
            open_added: None,
            submodules_seen: None,
            acting_slowly: false,
            large_file: None,
            left_out: None,
            hook: None,
            late_hook: None,
            hook_runs: HookRuns::new(),
            own_commit: false,
            hooks: None,
            _slow: None,
            changing_index: false,
            network: None,
            news: None,
            commit_push: None,
            pull_mode,
            flat_pulls,
            merge_mode,
            last_merge: None,
            last_rebase: None,
            last_pull: Default::default(),
            offer_force_push: false,
            last_action: None,
            undoing: None,
            redo: None,
            redoing: None,
            undone: None,
            message_moves: None,
            notifications: Notifications::default(),
            profile: RepoProfile::default(),
            list_focus,
            scroll: VirtualListScrollHandle::new(),
            row_sizes: Rc::new(Vec::new()),
            texts_around: None,
            commit_row: skin(cx).commit_row,
            zoom: 1.0,
            refs_filter,
            refs_visible: true,
            expanded_folders: HashSet::new(),
            collapsed_sections: HashSet::new(),
            refs_rows: Rc::new(Vec::new()),
            refs_rows_key: None,
            refs_version: 0,
            detail: None,
            signature: None,
            _signature: None,
            center: Center::default(),
            diff_scroll: VirtualListScrollHandle::new(),
            _blame_load: None,
            blame_scroll: VirtualListScrollHandle::new(),
            refs_scroll: VirtualListScrollHandle::new(),
            files_scroll: VirtualListScrollHandle::new(),
            staged_scroll: VirtualListScrollHandle::new(),
            history_scroll: VirtualListScrollHandle::new(),
            reflog_scroll: VirtualListScrollHandle::new(),
            diff_focus: cx.focus_handle(),
            refocus: false,
            search: None,
            file_search: None,
            last_search: LastSearch::default(),
            timing_reported: false,
            _load: None,
            _reshape: None,
            reveal_next: None,
            _detail_load: None,
            detail_wanted: None,
            _settling: None,
            comparison: None,
            compare_base: None,
            _compare_load: None,
            history: None,
            _history_load: None,
            reflog: None,
            _reflog_load: None,
            _reflog_commit_load: None,
            _reset_load: None,
            receiving: Receiving::default(),
            _diff_load: None,
            diff_wanted: None,
            _diff_rebuild: None,
            _changes: None,
            _watcher: None,
            _subscriptions: vec![filter_changes, window_shown, signed],
        };
        view.reload(cx);
        view.read_profile(cx);
        view
    }

    /// Folder of the repository.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn settings_dir(&self) -> &Path {
        &self.settings_dir
    }

    pub(super) fn change_settings(&self, change: impl FnOnce(&mut Settings), cx: &mut App) {
        change_settings(&self.settings_dir, change, cx);
    }

    pub(super) fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Height of a commit row on screen.
    pub(super) fn row_height(&self) -> f32 {
        self.commit_row * self.zoom
    }

    /// Adopts the row height of the theme; the graph stays on the commits it was showing.
    fn follow_skin(&mut self, cx: &App) {
        let before = std::mem::replace(&mut self.commit_row, skin(cx).commit_row);
        if before == self.commit_row {
            return;
        }
        self.row_sizes = row_sizes(self.row_sizes.len(), self.row_height());
        let base = self.scroll.base_handle();
        let offset = base.offset();
        base.set_offset(point(offset.x, offset.y * (self.commit_row / before)));
    }

    /// Adopts the zoom of the window; every list stays on the rows it was showing.
    fn follow_zoom(&mut self, window: &Window) {
        let zoom = f32::from(window.rem_size()) / BASE_REM;
        if zoom == self.zoom {
            return;
        }
        let ratio = zoom / self.zoom;
        self.zoom = zoom;
        self.row_sizes = row_sizes(self.row_sizes.len(), self.row_height());
        for handle in [
            &self.scroll,
            &self.diff_scroll,
            &self.blame_scroll,
            &self.refs_scroll,
            &self.files_scroll,
            &self.staged_scroll,
            &self.history_scroll,
            &self.reflog_scroll,
        ] {
            let base = handle.base_handle();
            let offset = base.offset();
            base.set_offset(point(offset.x, offset.y * ratio));
        }
    }

    pub fn columns(&self) -> Columns {
        self.columns
    }

    /// Takes the keyboard when its tab is shown, with the choices made in other tabs meanwhile.
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = Settings::load(&self.settings_dir);
        self.columns = settings.columns;
        self.column_widths = settings.column_widths;
        self.set_diff_layout(settings.diff_layout, cx);
        self.set_diff_wrap(settings.diff_wrap, cx);
        self.set_whole_file(settings.diff_whole_file, cx);
        self.set_file_layout(settings.file_layout, cx);
        set_edits_files(settings.edits_files, cx);
        if let Some(Prompt::Name(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Tag(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Worktree(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::LockWorktree(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Submodule(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Remote(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::PushTo(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Upstream(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Flow(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::StartFlow(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(Prompt::Finish(prompt)) = &self.prompt {
            prompt.focus(window, cx);
        } else if let Some(hooks) = &self.hooks {
            hooks.focus(window, cx);
        } else {
            self.focus_center(window, cx);
        }
        self.answer_first(window, cx);
        self.fetch_clock.is_window_active = window.is_window_active();
        self.wake_auto_fetch(cx);
        self.wake_pulls(cx);
        cx.notify();
    }

    /// Whether git waits for the user.
    /// Whether there is no graph to show.
    pub(super) fn is_blank(&self) -> bool {
        self.snapshot().is_none_or(is_blank)
    }

    pub fn is_asking(&self) -> bool {
        self.ask.is_some()
    }

    /// Gives the keyboard to what git asks, if it does.
    pub(super) fn answer_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = &self.ask {
            card.update(cx, |card, cx| card.take_keyboard(window, cx));
        }
    }

    /// Shows or hides an optional column and remembers it.
    pub fn toggle_column(&mut self, column: Column, cx: &mut Context<Self>) {
        self.columns.toggle(column);
        self.change_settings(|settings| settings.columns = self.columns, cx);
        cx.notify();
    }

    pub fn column_widths(&self) -> ColumnWidths {
        self.column_widths
    }

    /// Changes the width of a column; `save_column_widths` remembers it.
    pub(super) fn set_column_width(
        &mut self,
        column: SizedColumn,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.column_widths.set(column, width);
        cx.notify();
    }

    /// Remembers the widths of the columns.
    pub(super) fn save_column_widths(&self, cx: &mut App) {
        self.change_settings(|settings| settings.column_widths = self.column_widths, cx);
    }

    /// Gives every column its first width back.
    pub(super) fn reset_column_widths(&mut self, cx: &mut Context<Self>) {
        self.column_widths = ColumnWidths::default();
        self.save_column_widths(cx);
        cx.notify();
    }

    pub fn diff_layout(&self) -> DiffLayout {
        self.diff_layout
    }

    /// Lays the diff out in one column or side by side, keeps the current hunk in view, and remembers it.
    pub fn set_diff_layout(&mut self, layout: DiffLayout, cx: &mut Context<Self>) {
        if layout == self.diff_layout {
            return;
        }
        self.change_settings(|settings| settings.diff_layout = layout, cx);
        self.diff_layout = layout;
        self.code_selection.clear();
        if let Some(open) = self.center.diff()
            && let Some(row) = open
                .document
                .as_ref()
                .and_then(|doc| doc.hunk_rows(layout).get(open.current_hunk).copied())
        {
            self.scroll_diff_to(row, cx);
        }
        cx.notify();
    }

    fn on_toggle_author(&mut self, _: &ToggleAuthorColumn, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_column(Column::Author, cx);
    }

    fn on_toggle_date(&mut self, _: &ToggleDateColumn, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_column(Column::Date, cx);
    }

    fn on_toggle_sha(&mut self, _: &ToggleShaColumn, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_column(Column::Sha, cx);
    }

    pub fn load_state(&self) -> &LoadState {
        &self.state
    }

    pub fn snapshot(&self) -> Option<&RepoSnapshot> {
        self.snapshot.as_deref()
    }

    pub(super) fn shared_snapshot(&self) -> Option<Arc<RepoSnapshot>> {
        self.snapshot.clone()
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.selected
    }

    /// Details of the selected commit, once loaded.
    /// What git says of the signature of a commit; nothing until it has answered.
    pub fn signature(&self, id: &CommitId) -> Option<&Checked> {
        let (checked, signature) = self.signature.as_ref()?;
        (checked == id).then_some(signature)
    }

    pub fn detail(&self) -> Option<&CommitDetails> {
        self.detail.as_ref()
    }

    /// Placeholder of the refs filter, as shown.
    pub fn refs_filter_placeholder(&self, cx: &App) -> SharedString {
        self.refs_filter
            .read(cx)
            .presentation()
            .placeholder()
            .clone()
    }

    /// Reads again what each message of `changes` reports; `watcher` is kept alive with the view.
    pub fn watch_changes(
        &mut self,
        mut changes: UnboundedReceiver<RepoChange>,
        watcher: Option<RepositoryWatcher>,
        cx: &mut Context<Self>,
    ) {
        self._watcher = watcher;
        self._changes = Some(cx.spawn(async move |this, cx| {
            while let Some(change) = changes.next().await {
                let updated = this.update(cx, |view, cx| match change {
                    RepoChange::History => view.reload(cx),
                    RepoChange::Files => view.files_changed(cx),
                });
                if updated.is_err() {
                    break;
                }
            }
        }));
    }

    /// Path of the file whose diff is open.
    pub fn diff_path(&self) -> Option<&str> {
        self.center.diff().map(|open| open.path.as_str())
    }

    /// Whether the open diff's syntax colors were made for a dark background.
    pub fn diff_is_dark(&self) -> Option<bool> {
        self.diff_document().map(|doc| doc.dark)
    }

    pub fn diff_document(&self) -> Option<&DiffDocument> {
        self.center.diff()?.document.as_ref()
    }

    /// Shows the diff of one file of the selected commit in place of the commit list.
    pub fn open_diff(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(source) = self.listed_source() {
            self.show_diff(path, source, window, cx);
        }
    }

    /// The versions that the files listed for a commit, or a comparison, are between.
    pub(super) fn listed_source(&self) -> Option<DiffSource> {
        Some(match &self.comparison {
            Some(comparison) => comparison.source()?,
            None => DiffSource::Commit(self.selected_commit_id()?),
        })
    }

    /// The file of the side panel whose diff is shown, and its group when it is not committed.
    pub(super) fn open_file(&self) -> Option<(&str, Option<ChangeArea>)> {
        let open = self.center.diff()?;
        let area = match open.source.as_ref()? {
            DiffSource::Working(area) => Some(*area),
            source if self.listed_source().as_ref() == Some(source) => None,
            _ => return None,
        };
        Some((&open.path, area))
    }

    /// Shows one file's diff in place of the commit list.
    pub(super) fn show_diff(
        &mut self,
        path: String,
        source: DiffSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_same = self.edited_path() == Some(&path) && matches!(source, DiffSource::Working(_));
        if !is_same {
            let again = (path.clone(), source.clone());
            let then: Then = Box::new(move |view, window, cx| {
                view.show_diff(again.0, again.1, window, cx);
            });
            if !self.may_leave_file(Some(then), cx) {
                return;
            }
        }
        self.replace_diff(path, Some(source), cx);
        self.diff_focus.focus(window, cx);
    }

    /// Shows a diff in place of the open file, which has nothing to lose.
    pub(super) fn replace_diff(
        &mut self,
        path: String,
        source: Option<DiffSource>,
        cx: &mut Context<Self>,
    ) {
        let searched = source
            .as_ref()
            .and_then(|source| self.searched_text(&path, source));
        self.center.show_diff(OpenDiff {
            path,
            source,
            document: None,
            current_hunk: 0,
            searched,
            current_find: 0,
            any_size: false,
            problem: None,
        });
        self.leave_folder();
        self.line_selection.clear();
        self.code_selection.clear();
        self.diff_scroll = VirtualListScrollHandle::new();
        self.refocus = true;
        self.load_diff(cx);
        cx.notify();
    }

    /// Reads the open diff in the background; the one on screen stays until then.
    pub(super) fn load_diff(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.center.diff_mut() else {
            return;
        };
        open.problem = None;
        let (path, source) = (open.path.clone(), open.source.clone());
        let searched = open.searched.clone();
        let any_size = open.any_size;
        let open_is_unsaved = open.is_unsaved();
        let known = open.document.as_ref().and_then(|doc| doc.pictures.clone());
        let wanted = (path.clone(), source.clone());
        let dark = cx.theme().is_dark();
        let unfolded = Unfolded {
            whole: self.diff_whole_file,
            gaps: BTreeSet::new(),
        };
        // The gaps opened stay so as long as the file is the same.
        let opened = open.document.as_ref();
        let opened = opened.filter(|shown| !shown.unfolded.gaps.is_empty());
        let opened = opened.map(|shown| (shown.diff.clone(), shown.unfolded.gaps.clone()));
        let typed = self.unsaved_texts(cx).filter(|_| open_is_unsaved);
        let read = move |reader: &dyn RepositoryReader| {
            let diff = match &source {
                None => Ok(unsaved_diff(&path, &typed.clone().unwrap_or_default())),
                Some(DiffSource::Commit(id)) => reader.file_diff(id, &path),
                Some(DiffSource::Between(base, target)) => {
                    reader.compare_file_diff(base, target, &path)
                }
                Some(DiffSource::Now { from, backwards }) => {
                    reader.compare_with_now_file_diff(from, *backwards, &path)
                }
                Some(DiffSource::Working(area)) => reader.working_file_diff(*area, &path),
            };
            diff.map(|diff| {
                let mut unfolded = unfolded.clone();
                if let Some((_, gaps)) = opened.as_ref().filter(|(shown, _)| *shown == diff) {
                    unfolded.gaps = gaps.clone();
                }
                let document = DiffDocument::unfolded(diff, dark, unfolded);
                let document = document.with_finds(searched.as_ref());
                let document = document.with_submodule_log(reader);
                match &source {
                    Some(source) => document.with_pictures(reader, source, any_size, known.clone()),
                    None => document,
                }
            })
        };
        let task = self.reading(read, cx);
        self._diff_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let covered = view.center.blame().is_some();
                let open = view.center.diff_mut();
                let Some(open) = open.filter(|o| o.path == wanted.0 && o.source == wanted.1) else {
                    return;
                };
                match result {
                    Ok(document) => {
                        let shown = open.document.as_ref().map(|shown| &shown.diff);
                        if shown != Some(&document.diff) {
                            // Its lines are not where they were.
                            view.line_selection.clear();
                            if !covered {
                                view.code_selection.clear();
                            }
                        }
                        let last = document.diff.hunks.len().saturating_sub(1);
                        open.current_hunk = open.current_hunk.min(last);
                        let first_time = open.document.is_none();
                        open.document = Some(document);
                        view.mark_diff_again(cx);
                        if first_time {
                            view.show_find(0, cx);
                        }
                    }
                    Err(_) if covered => view.center.forget_diff(),
                    Err(err @ ReadError::NotReceived { .. }) => {
                        open.problem = on_demand::problem(&err);
                    }
                    Err(error) => {
                        let is_asked = open.document.is_none();
                        view.close_diff(cx);
                        if is_asked && matches!(error, ReadError::FileUnchanged(_)) {
                            let same = t!("compare.identical").into_owned();
                            view.announce(same, wanted.0, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Draws the images of the open diff whatever their size.
    pub fn draw_huge_pictures(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.center.diff_mut() {
            open.any_size = true;
            self.load_diff(cx);
        }
    }

    /// Whether they were asked for, and are not ready yet.
    pub(super) fn is_drawing_huge(&self) -> bool {
        self.center.diff().is_some_and(|open| open.any_size)
    }

    /// Why the open diff cannot be shown.
    pub(super) fn diff_problem(&self) -> Option<&str> {
        self.center.diff()?.problem.as_deref()
    }

    /// File and versions of the open diff; none while it shows what is typed and not saved.
    pub(super) fn open_diff_source(&self) -> Option<(&str, &DiffSource)> {
        let open = self.center.diff()?;
        Some((&open.path, open.source.as_ref()?))
    }

    /// Whether the open diff is the one of an uncommitted file named `path`.
    pub(super) fn shows_working_diff(&self, path: &str) -> bool {
        let open = self.center.diff().filter(|open| open.path == path);
        open.is_some_and(OpenDiff::is_working)
    }

    /// Follows the files on disk; the diff closes once its file has no change left.
    pub(super) fn follow_disk(&mut self, cx: &mut Context<Self>) {
        if self
            .comparison
            .as_ref()
            .is_some_and(Comparison::follows_disk)
        {
            self.load_comparison(cx);
        }
        let open = self.center.diff();
        let on_disk =
            |source: &DiffSource| matches!(source, DiffSource::Working(_) | DiffSource::Now { .. });
        if open.is_some_and(|open| open.source.as_ref().is_some_and(on_disk)) {
            self.load_diff(cx);
        }
        self.recheck_edit(cx);
    }

    /// First line of the current hunk in the new version, from 0, when the diff of `path` is open.
    pub(super) fn current_hunk_line(&self, path: &str) -> Option<usize> {
        let open = self.center.diff().filter(|open| open.path == path)?;
        let hunk = open.document.as_ref()?.diff.hunks.get(open.current_hunk)?;
        Some(hunk.new_start.saturating_sub(1) as usize)
    }

    /// Place of the searched text shown, among those of the open diff.
    pub fn diff_find(&self) -> Option<(usize, usize)> {
        let open = self.center.diff()?;
        let count = open.document.as_ref()?.finds.len();
        (count > 0).then_some((open.current_find, count))
    }

    /// Scrolls to a place where the searched text is, the last one at most.
    pub(super) fn show_find(&mut self, find: usize, cx: &mut Context<Self>) {
        let layout = self.diff_layout;
        let Some(open) = self.center.diff_mut() else {
            return;
        };
        let Some(document) = open.document.as_ref().filter(|d| !d.finds.is_empty()) else {
            return;
        };
        open.current_find = find.min(document.finds.len() - 1);
        let place = &document.finds[open.current_find];
        open.current_hunk = place.hunk;
        if let Some(row) = document.line_row(place.hunk, place.line, layout) {
            let row = row.saturating_sub(LINES_ABOVE_FIND);
            self.scroll_diff_to(row, cx);
        }
        cx.notify();
    }

    /// Scrolls to the previous (-1) or next (+1) hunk, or place of the searched text.
    pub fn step_hunk(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(open) = self.center.diff_mut() else {
            return;
        };
        let Some(document) = &open.document else {
            return;
        };
        // The bar of the search has its own arrows.
        if !document.finds.is_empty() && self.file_search.is_none() {
            let find = open.current_find.saturating_add_signed(delta);
            return self.show_find(find, cx);
        }
        let rows = document.hunk_rows(self.diff_layout);
        if rows.is_empty() {
            return;
        }
        let last = rows.len() - 1;
        open.current_hunk = open.current_hunk.saturating_add_signed(delta).min(last);
        let row = rows[open.current_hunk];
        self.scroll_diff_to(row, cx);
        cx.notify();
    }

    pub fn refs_panel_visible(&self) -> bool {
        self.refs_visible
    }

    /// Selects the commit a ref points to.
    pub fn reveal_ref(&mut self, git_ref: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot().is_some_and(|s| s.knows(&git_ref.target)) {
            self.focus_center(window, cx);
        }
        // A ref that was hidden, or whose commit is not read yet, comes with the next graph.
        match self.wanted_shape().is_some() || self.is_to_come(&git_ref.target) {
            true => self.reveal_next = Some(git_ref.clone()),
            false => self.select_ref(git_ref, cx),
        }
    }

    fn select_ref(&mut self, git_ref: &GitRef, cx: &mut Context<Self>) {
        if let Some(row) = self.snapshot().and_then(|s| s.row_of(&git_ref.target)) {
            self.select_row(row, cx);
        }
    }

    pub fn toggle_section(&mut self, kind: SectionKind, cx: &mut Context<Self>) {
        if !self.collapsed_sections.remove(&kind) {
            self.collapsed_sections.insert(kind);
        }
        self.refs_version += 1;
        cx.notify();
    }

    pub fn toggle_folder(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.expanded_folders.remove(key) {
            self.expanded_folders.insert(key.to_owned());
        }
        self.refs_version += 1;
        cx.notify();
    }

    /// Rows of the left panel, rebuilt only when the snapshot, the filter or a fold changes.
    pub(super) fn refs_rows(&mut self, cx: &mut Context<Self>) -> Rc<Vec<PanelRow>> {
        let filter = self.refs_filter.read(cx).value().to_string();
        let snapshot_id = self
            .snapshot
            .as_ref()
            .map_or(0, |s| Arc::as_ptr(s) as usize);
        let key = (snapshot_id, filter.clone(), self.refs_version);
        if self.refs_rows_key.as_ref() != Some(&key) {
            let rows = match &self.snapshot {
                Some(snapshot) => {
                    // The branches of GitFlow have a section of their own.
                    let flow = self.flow();
                    let is_apart = |r: &&GitRef| {
                        let is_local = r.kind == RefKind::LocalBranch;
                        is_local && flow.is_some_and(|flow| flow.part_of(&r.name).is_some())
                    };
                    let others = snapshot.refs.iter().filter(|r| !is_apart(r));
                    let others: Vec<GitRef> = others.cloned().collect();
                    let mut sections =
                        ref_tree(&others, &snapshot.head, &filter, &snapshot.stash_names());
                    let remotes = &snapshot.remotes;
                    add_bare_remotes(&mut sections, remotes, &snapshot.refs, &filter);
                    let flow =
                        flow.and_then(|f| flow_section(f, &snapshot.refs, &snapshot.head, &filter));
                    sections.splice(0..0, flow);
                    let worktrees = &snapshot.worktrees;
                    sections.extend(worktree_section(worktrees, &self.path, &filter));
                    sections.extend(submodule_section(&snapshot.submodules, &filter));
                    let filtering = !filter.trim().is_empty();
                    let mut rows = panel_rows(
                        &sections,
                        &self.expanded_folders,
                        &self.collapsed_sections,
                        filtering,
                    );
                    // After the local branches, which they are for.
                    let is_after = |row: &PanelRow| {
                        matches!(row, PanelRow::Section { kind, .. }
                            if !matches!(kind, SectionKind::Flow | SectionKind::Local))
                    };
                    let at = rows.iter().position(is_after).unwrap_or(rows.len());
                    rows.splice(at..at, self.pull_rows(&filter, cx));
                    rows
                }
                None => Vec::new(),
            };
            self.refs_rows = Rc::new(rows);
            self.refs_rows_key = Some(key);
        }
        self.refs_rows.clone()
    }

    /// Opens a worktree of this repository in its tab; the one on screen stays as it is.
    pub fn open_worktree(&mut self, path: &Path, cx: &mut Context<Self>) {
        if path != self.path && path.is_dir() {
            cx.emit(RepoEvent::OpenRepo(path.to_path_buf()));
        }
    }

    /// Whether the repository declares a submodule at `path`.
    pub fn is_submodule(&self, path: &str) -> bool {
        let snapshot = self.snapshot();
        snapshot.is_some_and(|s| s.submodules.iter().any(|sub| sub.path == path))
    }

    /// Folder of the submodule at `path`.
    pub fn submodule_folder(&self, path: &str) -> PathBuf {
        self.path.join(path)
    }

    /// Opens a cloned submodule in its tab.
    pub fn open_submodule(&mut self, path: &str, cx: &mut Context<Self>) {
        let folder = self.submodule_folder(path);
        if folder.join(".git").exists() {
            cx.emit(RepoEvent::OpenRepo(folder));
        } else {
            self.offer_initialize(path, cx);
        }
    }

    /// Has the rows of the left panel made again.
    pub(super) fn refs_changed(&mut self) {
        self.refs_version += 1;
    }

    pub(super) fn is_window_active(&self) -> bool {
        self.fetch_clock.is_window_active
    }

    /// The row of a commit, which a service may cut short.
    pub(super) fn row_of_commit(&self, commit: &str) -> Option<usize> {
        let snapshot = self.snapshot()?;
        let mut refs = snapshot.refs.iter();
        let known = refs.find(|r| commit.len() >= 7 && r.target.to_string().starts_with(commit));
        snapshot.row_of(&known?.target)
    }

    /// Closes what the right panel shows in place of a commit.
    pub(super) fn make_room_for_pull(&mut self, cx: &mut Context<Self>) {
        (self.comparison, self.history) = (None, None);
        self.close_reflog(cx);
        self.leave_branches(cx);
    }

    pub(super) fn cached_refs_rows(&self) -> Rc<Vec<PanelRow>> {
        self.refs_rows.clone()
    }

    /// Selects a row, scrolls it into view and reads its details.
    pub fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if self.move_selection(row, cx) {
            self.load_detail(cx);
        }
    }

    /// Selects a row as an arrow key does: while it is held, only the first and last commits are read.
    pub(super) fn pass_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if !self.move_selection(row, cx) {
            return;
        }
        if self._settling.is_none() {
            self.load_detail(cx);
        }
        self._settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE_DELAY).await;
            let _ = this.update(cx, |view, cx| {
                view._settling = None;
                if view.detail_wanted != view.selected_commit_id() {
                    view.load_detail(cx);
                }
            });
        }));
    }

    /// Selects a row and scrolls it into view; returns whether the selection changed.
    fn move_selection(&mut self, row: usize, cx: &mut Context<Self>) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        if row >= snapshot.commits.len() {
            return false;
        }
        self.reveal_next = None;
        self.pulls.leave();
        let changed = self.selected != Some(row);
        self.selected = Some(row);
        self.selection.clear();
        self.working.deselect();
        self.follow_head = false;
        if changed {
            self.comparison = None;
            self.history = None;
        }
        self.scroll_to_row(row);
        cx.notify();
        changed
    }

    /// Rows of the list above the first commit.
    pub(super) fn rows_above(&self) -> usize {
        usize::from(self.snapshot().is_some_and(|s| s.has_working()))
    }

    pub(super) fn scroll_to_row(&self, row: usize) {
        let item = row + self.rows_above();
        self.scroll.scroll_to_item(item, ScrollStrategy::Nearest);
    }

    /// Has the texts of the rows on screen, and has the ones around read in the background.
    pub(super) fn ready_texts(&mut self, shown: Range<usize>, cx: &App) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let commits = &snapshot.commits;
        commits.load(shown.clone());
        let first = shown.start.saturating_sub(TEXTS_AROUND) / TEXTS_AROUND * TEXTS_AROUND;
        let around = first..shown.end.next_multiple_of(TEXTS_AROUND) + TEXTS_AROUND;
        if self.texts_around.as_ref() == Some(&around) {
            return;
        }
        if !commits.has(around.clone()) {
            let (commits, around) = (commits.clone(), around.clone());
            let read = cx.background_spawn(async move { commits.load(around) });
            read.detach();
        }
        self.texts_around = Some(around);
    }

    fn set_snapshot(&mut self, snapshot: RepoSnapshot, cx: &mut Context<Self>) {
        let around = usize::from(snapshot.has_working()) + incomplete::rows(&snapshot);
        let rows = snapshot.commits.len() + around;
        self.row_sizes = row_sizes(rows, self.row_height());
        self.texts_around = None;
        let old = self.snapshot.replace(Arc::new(snapshot));
        free(old, cx);
    }

    /// Reads the repository again in the background, keeping the selected commit when it still exists.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.files_changed(cx);
        let reader = self.reader.clone();
        let shape = self.shape();
        let old = self.snapshot.clone();
        let (tell, mut told) = unbounded();
        let mut task = cx.background_spawn(async move {
            RepoSnapshot::load_shaped(reader.as_ref(), &shape, old.as_deref(), &mut |first| {
                // The view may be closed: nobody listens then.
                let _ = tell.unbounded_send(first);
            })
        });
        self._load = Some(cx.spawn(async move |this, cx| {
            while let Some(first) = told.next().await {
                let _ = this.update(cx, |view, cx| {
                    view.apply(Ok(first), cx);
                    // The files that changed may have been read meanwhile.
                    view.reshape(cx);
                });
            }
            loop {
                let result = task.await;
                let left = this.update(cx, |view, cx| view.apply_shaped(result, cx));
                // What is to be shown changed during the reading.
                let Ok(Some((snapshot, shape))) = left else {
                    return;
                };
                task = cx.background_spawn(async move { Ok(snapshot.shaped(&shape)) });
            }
        }));
    }

    /// What the graph is to show now.
    fn shape(&self) -> Shape {
        Shape {
            hidden: self.hidden_keys.clone(),
            working: !self.working.is_empty(),
            pinned: self.pinned.clone(),
        }
    }

    /// Applies what was read, or gives it back with the shape it lacks.
    fn apply_shaped(
        &mut self,
        result: Result<RepoSnapshot, ReadError>,
        cx: &mut Context<Self>,
    ) -> Option<(RepoSnapshot, Shape)> {
        let shape = self.shape();
        match result {
            Ok(snapshot) if !snapshot.has_shape(&shape) => Some((snapshot, shape)),
            result => {
                self.apply(result, cx);
                None
            }
        }
    }

    /// Lays the graph out again in the background when it is to show something else; the one on
    /// screen stays until then.
    pub(super) fn reshape(&mut self, cx: &mut Context<Self>) {
        if self._reshape.is_some() || self.wanted_shape().is_none() {
            return;
        }
        self._reshape = Some(cx.spawn(async move |this, cx| {
            loop {
                let wanted = this.update(cx, |view, cx| {
                    let wanted = view.wanted_shape();
                    if wanted.is_none() {
                        view._reshape = None;
                        view.reveal_waiting(cx);
                    }
                    wanted
                });
                let Ok(Some((base, shape))) = wanted else {
                    return;
                };
                let from = base.clone();
                let shaped = cx
                    .background_spawn(async move { from.shaped(&shape) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.show_shaped(&base, shaped, cx);
                    free(base, cx);
                });
            }
        }));
    }

    /// Whether the commit may be among those still to be read.
    fn is_to_come(&self, id: &CommitId) -> bool {
        self.snapshot()
            .is_some_and(|s| s.is_partial() && !s.knows(id))
    }

    /// Selects the ref that was asked for before the graph could show it.
    fn reveal_waiting(&mut self, cx: &mut Context<Self>) {
        let is_to_come = |r: &GitRef| self.is_to_come(&r.target);
        if self.reveal_next.as_ref().is_some_and(is_to_come) {
            return;
        }
        if let Some(git_ref) = self.reveal_next.take() {
            self.select_ref(&git_ref, cx);
        }
    }

    /// The graph on screen and what it is to show, unless it does already.
    fn wanted_shape(&self) -> Option<(Arc<RepoSnapshot>, Shape)> {
        let (snapshot, shape) = (self.snapshot.as_ref()?, self.shape());
        (!snapshot.has_shape(&shape)).then(|| (snapshot.clone(), shape))
    }

    /// Replaces `base` on screen, keeping the selected commit when it stays.
    fn show_shaped(
        &mut self,
        base: &Arc<RepoSnapshot>,
        shaped: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        // The repository was read again meanwhile.
        if !self.snapshot.as_ref().is_some_and(|s| Arc::ptr_eq(s, base)) {
            return free(shaped, cx);
        }
        cx.notify();
        let refs_changed = base.hidden_names() != shaped.hidden_names();
        let previous = self.selected_commit_id();
        let row = self.row_kept(&shaped, previous.as_ref());
        self.selection.retain_shown(&shaped);
        self.stop_hover(cx);
        let found = self.found_commit();
        self.set_snapshot(shaped, cx);
        self.place_search(found);
        self.follow_working_row(base.has_working());
        // A commit may be moving HEAD.
        self.leave_empty_panel(cx);
        if self.on_working() || !refs_changed {
            return;
        }
        self.selected = row;
        if self.selected_commit_id() != previous {
            self.close_diff(cx);
            self.load_detail(cx);
        }
        if let Some(row) = row {
            self.scroll_to_row(row);
        }
    }

    /// Hides `name` from the graph; the side panel still lists it.
    pub fn hide_ref(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut hidden = self.hidden_refs();
        hidden.insert(name.to_owned());
        self.set_hidden_refs(hidden, cx);
    }

    pub fn show_ref(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut hidden = self.hidden_refs();
        hidden.remove(name);
        self.set_hidden_refs(hidden, cx);
    }

    pub fn show_only_ref(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let hidden = snapshot.all_ref_names_except(name);
        self.set_hidden_refs(hidden, cx);
    }

    pub fn show_all_refs(&mut self, cx: &mut Context<Self>) {
        self.set_hidden_refs(HashSet::new(), cx);
    }

    /// The refs to hide, even when the graph still shows them.
    fn hidden_refs(&self) -> HashSet<String> {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or_else(HashSet::new, |s| s.names_of(&self.hidden_keys))
    }

    /// Asks for the graph without the hidden refs.
    fn set_hidden_refs(&mut self, hidden: HashSet<String>, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let keys = snapshot.keys_of(&hidden);
        self.keep_hidden_keys(keys, cx);
        self.reshape(cx);
        cx.notify();
    }

    /// Makes `mode` what the Pull button does here, from now on.
    pub(super) fn keep_pull_mode(&mut self, mode: PullMode, cx: &mut App) {
        self.change_settings(|settings| settings.set_pull_mode(&self.path, mode), cx);
        self.pull_mode = mode;
    }

    /// Lets a pull by rebase take the local merges apart here without asking, or not.
    pub(super) fn keep_flat_pulls(&mut self, flat: bool, cx: &mut App) {
        if self.flat_pulls != flat {
            self.change_settings(|settings| settings.set_pulls_flat(&self.path, flat), cx);
            self.flat_pulls = flat;
        }
    }

    /// Makes `mode` the one the merge window starts with here.
    pub(super) fn keep_merge_mode(&mut self, mode: MergeMode, cx: &mut App) {
        self.change_settings(|settings| settings.set_merge_mode(&self.path, mode), cx);
        self.merge_mode = mode;
    }

    /// Remembers the refs hidden from this repository's graph.
    fn keep_hidden_keys(&mut self, keys: BTreeSet<String>, cx: &mut App) {
        if keys == self.hidden_keys {
            return;
        }
        self.hidden_keys = keys.clone();
        self.change_settings(|settings| settings.hide_refs(&self.path, keys), cx);
    }

    fn apply(&mut self, result: Result<RepoSnapshot, ReadError>, cx: &mut Context<Self>) {
        match result {
            Ok(snapshot) => {
                // Refs gone from git leave the filter.
                self.keep_hidden_keys(snapshot.hidden_keys(), cx);
                // A branch gone from git takes its pin along.
                self.keep_pinned(snapshot.pinned().map(str::to_owned), cx);
                self.stop_hover(cx);
                let head_moved = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|old| old.head.target() != snapshot.head.target());
                let is_first = self.snapshot.is_none();
                let had_row = self.snapshot().is_some_and(|old| old.has_working());
                // HEAD may come with the rest of a long history.
                let head_came = self
                    .snapshot()
                    .is_some_and(|old| old.is_partial() && old.head_row().is_none());
                let follows_head =
                    (head_moved || head_came) && std::mem::take(&mut self.follow_head);
                let waiting = self.reveal_next.take();
                let previous = self.selected_commit_id().filter(|_| !follows_head);
                let row = self.row_kept(&snapshot, previous.as_ref());
                self.selection.retain_shown(&snapshot);
                if self.snapshot.is_none() {
                    self.expand_head_folder(&snapshot.head);
                }
                let found = self.found_commit();
                self.set_snapshot(snapshot, cx);
                self.follow_working_row(had_row);
                // Only once the history is read again: the old one says that nothing has moved.
                self.settle_undoable();
                self.recheck_conflict(cx);
                self.read_conflict_list(cx);
                self.place_search(found);
                self.search_new_commits(head_moved, cx);
                self.state = LoadState::Ready;
                self.refresh_error = None;
                self.load_reflog(cx);
                if let Some(news) = self.news.take() {
                    self.announce_news(news, cx);
                }
                self.push_commit(cx);
                self.keep_picked_branches();
                self.read_template(cx);
                self.go_on_after_checkout(cx);
                self.check_submodules(cx);
                self.look_at_commit_graph(cx);
                self.follow_pulls(cx);
                if is_first {
                    self.wake_auto_fetch(cx);
                }
                if is_first || head_moved {
                    self.check_shared_hooks(cx);
                }
                if head_moved {
                    self.load_history(cx);
                    let head = self.snapshot().and_then(|s| s.head.target().cloned());
                    self.check_amend(head.as_ref(), cx);
                }
                if self.on_working() {
                    self.selected = None;
                    // A conflict opens the panel before its files are read.
                    if had_row {
                        self.leave_empty_panel(cx);
                    }
                } else if previous.is_none() {
                    self.selected = None;
                    if let Some(row) = row {
                        self.select_row(row, cx);
                    }
                } else {
                    // A refresh keeps the scroll position; only a vanished commit moves the selection.
                    self.selected = row;
                    if self.selected_commit_id() != previous {
                        self.close_diff(cx);
                        self.load_detail(cx);
                    }
                }
                let snapshot = self.snapshot();
                if is_first && snapshot.is_some_and(|s| s.is_partial() && s.head_row().is_none()) {
                    self.follow_head = true;
                }
                self.reveal_next = waiting;
                self.reveal_waiting(cx);
            }
            // Once a history is shown, a failed refresh keeps it and reports the error above it.
            Err(err) if self.snapshot.is_some() => {
                self.refresh_error = Some(explain_read_error(&err))
            }
            Err(err) => self.state = LoadState::Failed(explain_read_error(&err)),
        }
        cx.notify();
    }

    /// Loads the selected commit's details in the background; a newer selection wins.
    pub(super) fn load_detail(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_commit_id() else {
            return;
        };
        self.detail_wanted = Some(id.clone());
        let reader = self.reader.clone();
        let wanted = id.clone();
        let task = cx.background_spawn(async move { reader.commit_details(&wanted) });
        self._detail_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                if view.selected_commit_id() == Some(id) {
                    view.detail = result.ok();
                    view.check_signature(cx);
                    cx.notify();
                }
            });
        }));
    }

    /// Asks git what the signature of the shown commit is worth.
    fn check_signature(&mut self, cx: &mut Context<Self>) {
        self._signature = None;
        let Some(details) = &self.detail else {
            return;
        };
        let (id, Some(kind)) = (details.commit.id.clone(), details.signed) else {
            return;
        };
        let git = ready_git(cx);
        let (root, keys) = (self.path().to_path_buf(), ssh_folder(cx));
        self._signature = Some(cx.spawn(async move |this, cx| {
            let checked = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let git = UserConfig { program, env };
                    let commit = id.clone();
                    let check = cx.background_spawn(async move {
                        let home = host::home();
                        git.check_signature(&root, &commit, kind, keys.as_deref(), home.as_deref())
                    });
                    check.await
                }
                None => None,
            };
            let checked = checked.unwrap_or_else(Checked::unknown);
            let _ = this.update(cx, |view, cx| {
                view.signature = Some((id, checked));
                cx.notify();
            });
        }));
    }

    /// Opens the folders leading to the checked-out branch.
    fn expand_head_folder(&mut self, head: &Head) {
        let Head::Branch { name, .. } = head else {
            return;
        };
        let segments: Vec<&str> = name.split('/').collect();
        for depth in 1..segments.len() {
            let path = segments[..depth].join("/");
            self.expanded_folders
                .insert(folder_key(SectionKind::Local, &path));
        }
    }

    pub fn comparison(&self) -> Option<&Comparison> {
        self.comparison.as_ref()
    }

    /// Files listed in the side panel: the comparison's, else the selected commit's.
    pub fn listed_changes(&self) -> Option<&[FileChange]> {
        match &self.comparison {
            Some(comparison) => comparison.changes.as_deref(),
            None => self.detail.as_ref().map(|d| d.changes.as_slice()),
        }
    }

    /// Order of the listed files: those the search found come first.
    pub(super) fn file_order(&self) -> Vec<usize> {
        let changes = self.listed_changes().unwrap_or_default();
        found_first(changes, self.found_files())
    }

    /// A row's first branch or tag, else its short SHA.
    pub(super) fn row_label(&self, row: usize) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let label = snapshot.labels(row).first().map(|l| l.text.clone());
        label.or_else(|| {
            (row < snapshot.commits.len()).then(|| snapshot.commits.id(row).short().to_owned())
        })
    }

    /// Keeps the selection made before a right click on `row`, to offer comparing with it.
    pub(super) fn remember_compare_base(&mut self, row: usize) {
        self.compare_base = self.selected.filter(|selected| *selected != row);
    }

    /// Name of the commit the right-clicked one can be compared with.
    pub fn compare_base_label(&self) -> Option<String> {
        self.row_label(self.compare_base?)
    }

    /// Compares the commit selected before the right click with the commit of `row`.
    pub fn compare_with_previous(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(base_row) = self.compare_base else {
            return;
        };
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if base_row.max(row) >= snapshot.commits.len() {
            return;
        }
        let (base, target) = (snapshot.commits.id(base_row), snapshot.commits.id(row));
        let (Some(base_label), Some(target_label)) =
            (self.row_label(base_row), self.row_label(row))
        else {
            return;
        };
        self.start_comparison(Some(base), base_label, Some(target), target_label, cx);
    }

    /// Compares the checked-out commit with the ref named `full_name`.
    pub fn compare_with_head(&mut self, full_name: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(git_ref) = snapshot.refs.iter().find(|r| r.full_name == full_name) else {
            return;
        };
        let Some(head) = snapshot.head.target() else {
            return;
        };
        let head_label = match &snapshot.head {
            Head::Branch { name, .. } => name.clone(),
            _ => head.short().to_owned(),
        };
        let (base, target, target_label) =
            (head.clone(), git_ref.target.clone(), git_ref.name.clone());
        self.start_comparison(Some(base), head_label, Some(target), target_label, cx);
    }

    /// Compares two commits given by id, with the names shown above the changes.
    pub(super) fn compare_commits(
        &mut self,
        base: CommitId,
        base_label: String,
        target: CommitId,
        target_label: String,
        cx: &mut Context<Self>,
    ) {
        self.start_comparison(Some(base), base_label, Some(target), target_label, cx);
    }

    /// Compares a commit with the files on disk, staged or not.
    pub fn compare_with_now(&mut self, from: CommitId, label: String, cx: &mut Context<Self>) {
        let now = t!("working.title").into_owned();
        self.start_comparison(Some(from), label, None, now, cx);
    }

    /// The same, for the commit of a row.
    pub(super) fn compare_row_with_now(&mut self, row: usize, cx: &mut Context<Self>) {
        let snapshot = self.snapshot.as_ref();
        let id = snapshot.filter(|s| row < s.commits.len());
        let id = id.map(|s| s.commits.id(row));
        if let (Some(id), Some(label)) = (id, self.row_label(row)) {
            self.compare_with_now(id, label, cx);
        }
    }

    fn start_comparison(
        &mut self,
        base: Option<CommitId>,
        base_label: String,
        target: Option<CommitId>,
        target_label: String,
        cx: &mut Context<Self>,
    ) {
        self.close_diff(cx);
        self.history = None;
        self.comparison = Some(Comparison {
            base,
            target,
            base_label,
            target_label,
            changes: None,
        });
        self.load_comparison(cx);
    }

    /// Compares the other way round: target to base.
    pub fn swap_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(comparison) = &mut self.comparison else {
            return;
        };
        std::mem::swap(&mut comparison.base, &mut comparison.target);
        std::mem::swap(&mut comparison.base_label, &mut comparison.target_label);
        comparison.changes = None;
        self.close_diff(cx);
        self.load_comparison(cx);
    }

    pub fn close_comparison(&mut self, cx: &mut Context<Self>) {
        if self.comparison.take().is_some() {
            self.close_diff(cx);
            cx.notify();
        }
    }

    /// Loads the changed files in the background; an unreadable comparison is closed.
    pub(super) fn load_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.comparison.as_ref().and_then(Comparison::source) else {
            return;
        };
        let (reader, wanted) = (self.reader.clone(), source.clone());
        let task = cx.background_spawn(async move {
            match &wanted {
                DiffSource::Between(base, target) => reader.compare(base, target),
                DiffSource::Now { from, backwards } => reader.compare_with_now(from, *backwards),
                DiffSource::Commit(_) | DiffSource::Working(_) => Ok(Vec::new()),
            }
        });
        self._compare_load = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let shown = view.comparison.as_ref().and_then(Comparison::source);
                if shown.as_ref() != Some(&source) {
                    return;
                }
                match result {
                    Ok(changes) => {
                        if let Some(comparison) = &mut view.comparison {
                            comparison.changes = Some(changes);
                        }
                    }
                    Err(_) => view.comparison = None,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn on_toggle_refs(&mut self, _: &ToggleRefsPanel, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_refs_panel(cx);
    }

    pub(super) fn toggle_refs_panel(&mut self, cx: &mut Context<Self>) {
        self.refs_visible = !self.refs_visible;
        cx.notify();
    }

    fn on_focus_refs_filter(
        &mut self,
        _: &FocusRefsFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.leave_file(cx) {
            return;
        }
        self.close_conflict_list(cx);
        // The field takes the keyboard, not what was behind the file.
        self.refocus = false;
        self.refs_visible = true;
        self.refs_filter
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub(super) fn selected_commit_id(&self) -> Option<CommitId> {
        let snapshot = self.snapshot.as_ref()?;
        let row = self.selected.filter(|row| *row < snapshot.commits.len())?;
        Some(snapshot.commits.id(row))
    }

    fn on_select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.on_working() {
            self.pass_row(0, cx);
        } else if let Some(row) = self.selected {
            self.pass_row(row + 1, cx);
        }
    }

    fn on_select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        match self.selected {
            Some(0) => self.select_working(cx),
            Some(row) => self.pass_row(row - 1, cx),
            None => {}
        }
    }

    fn report_timing(&mut self) {
        if self.timing_reported || std::env::var_os("FLUXIO_TIMING").is_none() {
            return;
        }
        self.timing_reported = true;
        if let Some(start) = LAUNCHED_AT.get() {
            eprintln!("first_rows={}ms", start.elapsed().as_millis());
        }
    }
}

/// Whether a repository has nothing to show yet.
fn is_blank(snapshot: &RepoSnapshot) -> bool {
    snapshot.commits.is_empty() && !snapshot.has_working()
}

impl Render for RepoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_zoom(window);
        self.follow_skin(cx);
        self.read_files(cx);
        self.follow_commit_files(window, cx);
        self.sync_form(window, cx);
        sync_placeholder(&self.refs_filter, "refs.filter_placeholder", window, cx);
        self.rebuild_diff(cx);
        self.drop_old_images(window, cx);
        self.recolor_blame(cx.theme().is_dark(), cx);
        history_search::sync_placeholders(self, window, cx);
        self.follow_bar();
        self.follow_file_search();
        let mut notifications = notifications::render(self, cx);
        let muted = cx.theme().muted_foreground;
        let message = |id: &'static str, text: String| {
            div()
                .id(id)
                .test_support()
                .aria_label(text.clone())
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child(text)
        };
        let body = match (&self.state, &self.snapshot) {
            (LoadState::Loading, _) => {
                message("loading", t!("status.loading").into_owned()).into_any_element()
            }
            (LoadState::Failed(err), _) => message(
                "load-error",
                t!("status.load_error", error = err).into_owned(),
            )
            .into_any_element(),
            (LoadState::Ready, Some(snapshot)) if is_blank(snapshot) => {
                let add = branch_actions::button(
                    "empty-add-remote",
                    t!("remote.add.menu"),
                    branch_actions::Look::Plain,
                    cx,
                    |view: &mut Self, window, cx| view.ask_new_remote(window, cx),
                );
                message("empty-repo", t!("status.empty_repo").into_owned())
                    // Without the keyboard, no shortcut would reach the window.
                    .track_focus(&self.list_focus)
                    .flex_col()
                    .gap_3()
                    .when(snapshot.remotes.is_empty(), |page| page.child(add))
                    .into_any_element()
            }
            (LoadState::Ready, _) => {
                self.report_timing();
                let list = div()
                    .id("commit-list")
                    .test_support()
                    .size_full()
                    .track_focus(&self.list_focus)
                    .key_context(super::actions::COMMIT_LIST)
                    .on_action(cx.listener(Self::on_select_next))
                    .on_action(cx.listener(Self::on_select_previous))
                    .on_action(cx.listener(Self::on_extend_down))
                    .on_action(cx.listener(Self::on_extend_up))
                    .on_action(cx.listener(Self::on_scroll_left))
                    .on_action(cx.listener(Self::on_scroll_right))
                    // Its label may leave without a word: the pointer never moved.
                    .on_scroll(cx.listener(|view, _, _, cx| view.stop_hover(cx)))
                    .child(commit_list::render(self, window, cx));
                self.drop_stale_conflict(cx);
                if self.ask.is_none() && std::mem::take(&mut self.refocus) {
                    self.focus_center(window, cx);
                }
                let file_open = self.center.is_covered();
                let center = match self.center.shown() {
                    Shown::Plan(_) => rebase_plan::render(self, window, cx),
                    Shown::Edit => file_editor::render(self, window, cx),
                    Shown::Conflict => conflict_editor::render(self, window, cx),
                    Shown::Conflicts => conflict_list::render(self, cx),
                    Shown::Blame => blame_view::render(self, window, cx),
                    Shown::Diff => diff_view::render(self, window, cx),
                    Shown::List => div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .children(search_bar::render(self, window, cx))
                        .child(div().flex_1().min_h_0().child(list))
                        .into_any_element(),
                };
                // Each layout keeps its own panel sizes, for each zoom level.
                let layout_id = match (file_open, self.refs_visible) {
                    (true, _) => "layout-diff",
                    (false, true) => "layout-refs",
                    (false, false) => "layout-list",
                };
                let pane_id = match file_open {
                    true => "pane-diff",
                    false => "pane-list",
                };
                let bare_left = !file_open && !self.refs_visible;
                let zoom = self.zoom;
                let level = (zoom * 10.0).round() as usize;
                let look = skin(cx);
                let sizes = window
                    .use_keyed_state((layout_id, level), cx, |_, _| ResizableState::default());
                let left = (!file_open && self.refs_visible).then(|| {
                    let chosen = sizes.read(cx).sizes().first();
                    chosen.map_or(REFS_PANEL_WIDTH * zoom, |width| width.as_f32())
                });
                let sides = if bare_left { 2.0 } else { 1.0 };
                let room = window.viewport_size().width.as_f32() - look.gutter * zoom * sides;
                let rail = if file_open { RAIL_WIDTH * zoom } else { 0.0 };
                let widths = PanelWidths::fit(room - rail, left, zoom);
                let mut layout = h_resizable((layout_id, level))
                    .with_state(&sizes)
                    .with_handle_appearance(shell::quiet_handle());
                if file_open {
                    layout = layout.child(
                        resizable_panel()
                            .size(px(RAIL_WIDTH * zoom))
                            .size_range(px(RAIL_WIDTH * zoom)..px(RAIL_WIDTH * zoom + 1.))
                            .child(div().id("refs-rail").test_support().size_full()),
                    );
                } else if self.refs_visible {
                    layout = layout.child(
                        resizable_panel()
                            .size(px(REFS_PANEL_WIDTH * zoom))
                            .size_range(px(widths.refs.start)..px(widths.refs.end))
                            .fixed()
                            .child(refs_panel::render(self, window, cx)),
                    );
                }
                // Over the graph or the diff, never over the commit button.
                let center = div()
                    .relative()
                    .size_full()
                    .child(center)
                    .children(notifications.take());
                let center = div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(center))
                    .children(terminal_panel::render(self, cx));
                let gutter = zoomed(look.gutter);
                // The panel is a card laid on the pane.
                let detail = div()
                    .size_full()
                    .map(|detail| match look.panel_gap > 0.0 {
                        true => detail.py(zoomed(look.panel_gap)).pr(zoomed(look.panel_gap)),
                        false => detail.border_l_1().border_color(cx.theme().border),
                    })
                    .child(detail_panel::render(self, window, cx));
                let pane = h_resizable((pane_id, level))
                    .with_handle_appearance(shell::quiet_handle())
                    .child(
                        resizable_panel()
                            .size_range(px(widths.min_center)..Pixels::MAX)
                            .child(center),
                    )
                    .child(
                        resizable_panel()
                            .size(px(DETAIL_PANEL_WIDTH * zoom))
                            .size_range(px(widths.detail.start)..px(widths.detail.end))
                            .fixed()
                            .child(detail),
                    );
                let pane = div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(zoomed(look.pane_radius))
                    .when(look.gutter > 0.0, |pane| {
                        pane.border_1().border_color(cx.theme().border)
                    })
                    .bg(cx.theme().background)
                    .child(pane);
                let layout = layout.child(
                    resizable_panel()
                        .size_range(px(widths.min_pane)..Pixels::MAX)
                        .child(pane),
                );
                let hidden = self.snapshot.as_ref().map_or(0, |s| s.hidden_count());
                let (muted, link) = (cx.theme().muted_foreground, cx.theme().link);
                let filter_banner = (hidden > 0).then(|| {
                    let form = if hidden == 1 { "one" } else { "other" };
                    let text = t!(format!("filter.hidden.{form}"), count = hidden).into_owned();
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(muted)
                        .child(
                            div()
                                .id("graph-filter")
                                .test_support()
                                .aria_label(text.clone())
                                .child(text),
                        )
                        .child(
                            div()
                                .id("show-all-refs")
                                .test_support()
                                .cursor_pointer()
                                .text_color(link)
                                .on_click(cx.listener(|view, _, _, cx| view.show_all_refs(cx)))
                                .child(t!("filter.show_all")),
                        )
                });
                let error = self.refresh_error.as_ref().or(self.working.error.as_ref());
                let banner = error.map(|err| {
                    let text = t!("status.refresh_error", error = err).into_owned();
                    shell::failure_line("refresh-error", text, cx)
                });
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(toolbar::render(self, cx))
                    .children(operation_banner::render(self, cx))
                    .children(shell::unsaved_settings(cx))
                    .children(banner)
                    .children(filter_banner)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .pr(gutter)
                            .pb(gutter)
                            .when(bare_left, |frame| frame.pl(gutter))
                            .child(layout),
                    )
                    .into_any_element()
            }
        };
        div()
            .size_full()
            .key_context(REPO_VIEW)
            .on_action(cx.listener(Self::on_close_overlay))
            // What git asks comes first: the shortcuts of what it covers wait too.
            .when(self.ask.is_none(), |view| {
                view.on_action(cx.listener(Self::on_toggle_refs))
                    .on_action(cx.listener(Self::on_run_command))
                    .on_action(cx.listener(Self::on_undo_last))
                    .on_action(cx.listener(Self::on_redo_last))
                    .on_action(cx.listener(Self::on_extend_files_down))
                    .on_action(cx.listener(Self::on_extend_files_up))
                    .on_action(cx.listener(Self::on_next_file))
                    .on_action(cx.listener(Self::on_previous_file))
                    .on_action(cx.listener(Self::on_fold_folder))
                    .on_action(cx.listener(Self::on_unfold_folder))
                    .on_action(cx.listener(Self::on_show_reflog))
                    .on_action(cx.listener(Self::on_toggle_terminal))
                    .on_action(cx.listener(Self::on_show_journal))
                    .on_action(cx.listener(Self::on_show_hooks))
                    .on_action(cx.listener(Self::on_show_flow))
                    .on_action(cx.listener(Self::on_show_template))
                    .on_action(cx.listener(Self::on_open_patch))
                    .on_drop(cx.listener(Self::on_drop_files))
                    .on_action(cx.listener(Self::on_show_folders))
                    .on_action(cx.listener(Self::on_show_commit_graph))
                    .on_action(cx.listener(Self::on_search))
                    .on_action(cx.listener(Self::on_focus_refs_filter))
                    .on_action(cx.listener(Self::on_toggle_author))
                    .on_action(cx.listener(Self::on_toggle_date))
                    .on_action(cx.listener(Self::on_toggle_sha))
            })
            .text_color(cx.theme().foreground)
            .relative()
            .child(body)
            .children(notifications)
            .children(self.hooks.as_ref().map(OpenHooks::window))
            .children(self.render_drop_menu())
            .children(branch_actions::render_prompt(self, window, cx))
            .children(self.pulls.card.as_ref().map(|(card, _)| card.clone()))
            .children(self.ask.clone())
    }
}
