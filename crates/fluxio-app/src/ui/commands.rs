//! What can be asked from the command palette, the toolbar and the menus of the sections.

use fluxio_core::{ChangeArea, ChangeStatus, FlowKind, GitRef, RebaseAction};
use fluxio_git::actions::{GitAction, PullMode};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{Action, App, Context, WeakEntity, Window};
use rust_i18n::t;

use super::actions::{
    CheckForUpdates, ChooseTheme, CloneRepo, CloseTab, CloseWindow, NewRepo, NewTab, OpenAbout,
    OpenPatch, OpenRepo, OpenSettings, Quit, RedoLast, RunCommand, ShowCommitGraph, ShowFlow,
    ShowFolders, ShowHooks, ShowJournal, ShowReflog, ShowShortcuts, ShowTemplate,
    ToggleAuthorColumn, ToggleDateColumn, ToggleRefsPanel, ToggleShaColumn, ToggleTerminal,
    UndoLast, ZoomIn, ZoomOut, ZoomReset,
};
use super::app_menu::named_item;
use super::favorites::FavoriteCommand;
use super::file_commands::FileAction;
use super::operation_banner::{can_skip, skip_label};
use super::picking::{Pick, PickEntry};
use super::ref_commands::{BranchChoice, RefAction};
use super::repo_view::RepoView;
use super::shortcuts::written_for;
use super::toolbar::counts_of;
use super::worktree_actions::WorktreeSource;
use crate::i18n::current_language;
use crate::settings::{Column, Language, SkinName};

/// Something the application does, with or without a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    OpenRepo,
    CloneRepo,
    NewRepo,
    NewTab,
    CloseTab,
    CloseWindow,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    About,
    Updates,
    Settings,
    Shortcuts,
    Theme(SkinName),
    Quit,
}

/// Something done to the repository on screen, or to how it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoCommand {
    Continue,
    Skip,
    KeepEmpty,
    Abort,
    /// Opens the first file in conflict.
    Resolve,
    Fetch,
    FetchFrom(String),
    /// As the Pull button does.
    Pull,
    PullBy(PullMode),
    Push,
    ForcePush,
    NewBranch,
    NewTag,
    NewWorktree,
    Stash,
    Pop,
    StageAll,
    UnstageAll,
    DiscardAll,
    /// Goes to the message of the next commit.
    Message,
    Amend,
    Undo,
    Redo,
    Reflog,
    PushTags(String),
    AddRemote,
    AddSubmodule,
    UpdateSubmodules,
    SyncSubmodules,
    PruneWorktrees,
    /// Lists what Git LFS keeps.
    LargeFiles,
    /// Shows the hooks of the repository.
    Hooks,
    /// Prepares GitFlow, or changes its settings.
    Flow,
    /// Starts a branch of GitFlow.
    StartFlow(FlowKind),
    MessageTemplate,
    /// Chooses the folders that are on the disk.
    Folders,
    CommitGraph,
    /// Asks for the file of a patch.
    ApplyPatch,
    /// Shows the terminal, or closes it.
    Terminal,
    Journal,
    RefsPanel,
    Column(Column),
    ShowAllRefs,
    /// Reduces the graph to the current branch and its base, or shows it whole.
    FocusGraph(bool),
    /// An entry of the menu of the selected commit.
    Pick(Pick),
    /// Something done with a branch or a tag.
    Ref(GitRef, RefAction),
    /// Something done with a file, by its path.
    File(String, FileAction),
    /// Asks for the branch, in the palette.
    AskBranch(BranchChoice),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandId {
    App(AppCommand),
    Repo(RepoCommand),
    Favorite(FavoriteCommand),
}

/// A command as it can be asked now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: CommandId,
    pub label: String,
    /// The label in the other language: it is found by both.
    pub other_name: String,
    /// What it applies to, when the label does not say it.
    pub note: Option<String>,
    /// Why it cannot be used, when it cannot.
    pub reason: Option<String>,
}

impl AppCommand {
    const ALL: [AppCommand; 14] = [
        AppCommand::OpenRepo,
        AppCommand::CloneRepo,
        AppCommand::NewRepo,
        AppCommand::NewTab,
        AppCommand::CloseTab,
        AppCommand::CloseWindow,
        AppCommand::ZoomIn,
        AppCommand::ZoomOut,
        AppCommand::ZoomReset,
        AppCommand::About,
        AppCommand::Updates,
        AppCommand::Settings,
        AppCommand::Shortcuts,
        AppCommand::Quit,
    ];

    pub fn action(self) -> Box<dyn Action> {
        match self {
            AppCommand::OpenRepo => Box::new(OpenRepo),
            AppCommand::CloneRepo => Box::new(CloneRepo),
            AppCommand::NewRepo => Box::new(NewRepo),
            AppCommand::NewTab => Box::new(NewTab),
            AppCommand::CloseTab => Box::new(CloseTab),
            AppCommand::CloseWindow => Box::new(CloseWindow),
            AppCommand::ZoomIn => Box::new(ZoomIn),
            AppCommand::ZoomOut => Box::new(ZoomOut),
            AppCommand::ZoomReset => Box::new(ZoomReset),
            AppCommand::About => Box::new(OpenAbout),
            AppCommand::Updates => Box::new(CheckForUpdates),
            AppCommand::Settings => Box::new(OpenSettings),
            AppCommand::Shortcuts => Box::new(ShowShortcuts),
            AppCommand::Theme(name) => Box::new(ChooseTheme(name)),
            AppCommand::Quit => Box::new(Quit),
        }
    }

    fn name(self, language: &str) -> String {
        match self {
            AppCommand::OpenRepo => t!("menu.file.open_repo", locale = language),
            AppCommand::CloneRepo => t!("menu.file.clone_repo", locale = language),
            AppCommand::NewRepo => t!("menu.file.new_repo", locale = language),
            AppCommand::NewTab => t!("menu.file.new_tab", locale = language),
            AppCommand::CloseTab => t!("menu.file.close_tab", locale = language),
            AppCommand::CloseWindow => t!("menu.file.close_window", locale = language),
            AppCommand::ZoomIn => t!("menu.view.zoom_in", locale = language),
            AppCommand::ZoomOut => t!("menu.view.zoom_out", locale = language),
            AppCommand::ZoomReset => t!("menu.view.actual_size", locale = language),
            AppCommand::About => t!("about.title", locale = language),
            AppCommand::Updates => t!("update.menu", locale = language),
            AppCommand::Settings => t!("menu.app.settings", locale = language),
            AppCommand::Shortcuts => t!("shortcuts.title", locale = language),
            AppCommand::Theme(name) => {
                t!("command.theme", name = name.skin().name, locale = language)
            }
            AppCommand::Quit => t!("menu.app.quit", locale = language),
        }
        .into_owned()
    }
}

/// The commands that need no repository.
pub fn app_commands() -> Vec<Command> {
    let command = |id: AppCommand| {
        let (label, other_name) = names(|language| id.name(language));
        Command {
            id: CommandId::App(id),
            label,
            other_name,
            note: None,
            reason: None,
        }
    };
    let themes = SkinName::ALL.map(AppCommand::Theme);
    AppCommand::ALL
        .into_iter()
        .chain(themes)
        .map(command)
        .collect()
}

/// A text in the current language, then in the other one.
pub(super) fn names(text: impl Fn(&str) -> String) -> (String, String) {
    let current = current_language();
    let other = Language::ALL.into_iter().find(|l| *l != current);
    (text(current.code()), text(other.unwrap_or(current).code()))
}

impl RepoCommand {
    /// Everyday words that find a command named as git names it.
    fn plain_words(&self, language: &str) -> Option<String> {
        let words = match self {
            RepoCommand::StageAll => t!("palette.also.stage", locale = language),
            RepoCommand::UnstageAll => t!("palette.also.unstage", locale = language),
            RepoCommand::DiscardAll | RepoCommand::File(_, FileAction::Discard) => {
                t!("palette.also.discard", locale = language)
            }
            RepoCommand::Folders => t!("palette.also.folders", locale = language),
            RepoCommand::CommitGraph => t!("palette.also.commit_graph", locale = language),
            RepoCommand::MessageTemplate => t!("palette.also.template", locale = language),
            RepoCommand::Ref(_, RefAction::SetUpstream) => {
                t!("palette.also.upstream", locale = language)
            }
            RepoCommand::AddSubmodule
            | RepoCommand::UpdateSubmodules
            | RepoCommand::SyncSubmodules => t!("palette.also.submodules", locale = language),
            _ => return None,
        };
        Some(words.into_owned())
    }

    /// The action whose keys do the same.
    pub fn action(&self) -> Option<Box<dyn Action>> {
        Some(match self {
            RepoCommand::Fetch
            | RepoCommand::Pull
            | RepoCommand::Push
            | RepoCommand::NewBranch
            | RepoCommand::Stash
            | RepoCommand::StageAll
            | RepoCommand::Message => Box::new(RunCommand(self.clone())),
            RepoCommand::Undo => Box::new(UndoLast),
            RepoCommand::Redo => Box::new(RedoLast),
            RepoCommand::Reflog => Box::new(ShowReflog),
            RepoCommand::Hooks => Box::new(ShowHooks),
            RepoCommand::Flow => Box::new(ShowFlow),
            RepoCommand::MessageTemplate => Box::new(ShowTemplate),
            RepoCommand::Folders => Box::new(ShowFolders),
            RepoCommand::CommitGraph => Box::new(ShowCommitGraph),
            RepoCommand::ApplyPatch => Box::new(OpenPatch),
            RepoCommand::Terminal => Box::new(ToggleTerminal),
            RepoCommand::Journal => Box::new(ShowJournal),
            RepoCommand::RefsPanel => Box::new(ToggleRefsPanel),
            RepoCommand::Column(Column::Author) => Box::new(ToggleAuthorColumn),
            RepoCommand::Column(Column::Date) => Box::new(ToggleDateColumn),
            RepoCommand::Column(Column::Sha) => Box::new(ToggleShaColumn),
            _ => return None,
        })
    }

    /// Whether git runs at once: it only does one thing at a time.
    fn runs_git(&self) -> bool {
        if let RepoCommand::Ref(git_ref, action) = self {
            return action.runs_git(git_ref);
        }
        !matches!(
            self,
            RepoCommand::Resolve
                | RepoCommand::ForcePush
                | RepoCommand::NewBranch
                | RepoCommand::NewTag
                | RepoCommand::NewWorktree
                | RepoCommand::Stash
                | RepoCommand::DiscardAll
                | RepoCommand::Message
                | RepoCommand::Amend
                | RepoCommand::Reflog
                | RepoCommand::Hooks
                | RepoCommand::Flow
                | RepoCommand::StartFlow(_)
                | RepoCommand::MessageTemplate
                | RepoCommand::Folders
                | RepoCommand::CommitGraph
                | RepoCommand::ApplyPatch
                | RepoCommand::AddRemote
                | RepoCommand::AddSubmodule
                | RepoCommand::Terminal
                | RepoCommand::Journal
                | RepoCommand::RefsPanel
                | RepoCommand::Column(_)
                | RepoCommand::ShowAllRefs
                | RepoCommand::FocusGraph(_)
                | RepoCommand::File(..)
                | RepoCommand::AskBranch(_)
        )
    }

    /// Whether it still means something later: not what an operation or a commit offered.
    pub(super) fn can_come_back(&self) -> bool {
        !matches!(
            self,
            RepoCommand::Continue
                | RepoCommand::Skip
                | RepoCommand::KeepEmpty
                | RepoCommand::Abort
                | RepoCommand::Resolve
                | RepoCommand::ShowAllRefs
                | RepoCommand::FocusGraph(false)
                | RepoCommand::Pick(_)
        )
    }
}

impl CommandId {
    pub fn action(&self) -> Option<Box<dyn Action>> {
        match self {
            CommandId::App(command) => Some(command.action()),
            CommandId::Repo(command) => command.action(),
            CommandId::Favorite(_) => None,
        }
    }
}

/// Entry of the Pull menu.
pub(super) fn pull_mode_name(mode: PullMode, language: &str) -> String {
    match mode {
        PullMode::Merge => t!("pull.mode.merge", locale = language),
        PullMode::FastForward => t!("pull.mode.ff", locale = language),
        PullMode::Rebase => t!("pull.mode.rebase", locale = language),
        PullMode::RebaseMerges => t!("pull.mode.rebase_merges", locale = language),
    }
    .into_owned()
}

impl RepoView {
    /// Commands of the operation git stopped in; none without one.
    pub fn operation_commands(&self) -> Vec<Command> {
        let Some(operation) = self.operation() else {
            return Vec::new();
        };
        let conflicts = self.conflicts().len();
        let empty = self.is_empty_pick(&operation, conflicts);
        let mut ids = Vec::new();
        if conflicts > 0 {
            ids.push(RepoCommand::Resolve);
        }
        if empty {
            ids.push(RepoCommand::KeepEmpty);
        } else if self.can_continue(&operation, conflicts) {
            ids.push(RepoCommand::Continue);
        }
        if can_skip(&operation, conflicts) {
            ids.push(RepoCommand::Skip);
        }
        ids.push(RepoCommand::Abort);
        ids.into_iter().map(|id| self.command(id)).collect()
    }

    /// Commands of the toolbar.
    pub fn toolbar_commands(&self) -> Vec<Command> {
        let ids = [
            RepoCommand::Fetch,
            RepoCommand::Pull,
            RepoCommand::Push,
            RepoCommand::NewBranch,
            RepoCommand::Stash,
            RepoCommand::Pop,
        ];
        ids.into_iter().map(|id| self.command(id)).collect()
    }

    /// Everything that can be asked about this repository, the operation in progress left out.
    pub fn commands(&self) -> Vec<Command> {
        let mut commands = self.toolbar_commands();
        let remotes = self.remotes();
        let mut ids = PullMode::ALL.map(RepoCommand::PullBy).to_vec();
        if remotes.len() > 1 {
            ids.extend(remotes.iter().cloned().map(RepoCommand::FetchFrom));
        }
        ids.extend([
            RepoCommand::ForcePush,
            RepoCommand::NewTag,
            RepoCommand::NewWorktree,
            RepoCommand::StageAll,
            RepoCommand::UnstageAll,
            RepoCommand::DiscardAll,
            RepoCommand::Message,
            RepoCommand::Amend,
            RepoCommand::Undo,
            RepoCommand::Redo,
            RepoCommand::Reflog,
        ]);
        ids.extend(remotes.into_iter().map(RepoCommand::PushTags));
        ids.extend([
            RepoCommand::AddRemote,
            RepoCommand::AddSubmodule,
            RepoCommand::UpdateSubmodules,
            RepoCommand::SyncSubmodules,
            RepoCommand::PruneWorktrees,
            RepoCommand::LargeFiles,
            RepoCommand::Hooks,
            RepoCommand::Flow,
            RepoCommand::MessageTemplate,
            RepoCommand::Folders,
            RepoCommand::CommitGraph,
            RepoCommand::ApplyPatch,
            RepoCommand::Terminal,
            RepoCommand::Journal,
            RepoCommand::RefsPanel,
            RepoCommand::Column(Column::Author),
            RepoCommand::Column(Column::Date),
            RepoCommand::Column(Column::Sha),
        ]);
        if self.flow().is_some() {
            ids.extend(FlowKind::ALL.map(RepoCommand::StartFlow));
            let refs = self.snapshot().map_or(&[][..], |s| &s.refs).iter();
            let ends = refs.filter(|r| self.flow_part(r).is_some());
            ids.extend(ends.map(|r| RepoCommand::Ref(r.clone(), RefAction::Finish)));
        }
        let is_focused = self.graph_focus.on;
        ids.push(RepoCommand::FocusGraph(!is_focused));
        if !is_focused && self.snapshot().is_some_and(|s| s.hidden_count() > 0) {
            ids.push(RepoCommand::ShowAllRefs);
        }
        ids.extend(BranchChoice::ALL.map(RepoCommand::AskBranch));
        commands.extend(ids.into_iter().map(|id| self.command(id)));
        commands.extend(self.selected_commit_commands());
        commands
    }

    /// The entries of the menu of the selected commit, or of the selected commits.
    fn selected_commit_commands(&self) -> Vec<Command> {
        if self.has_several() {
            let entries = self.selection_entries().into_iter();
            return entries.map(|entry| self.pick_command(entry)).collect();
        }
        let Some(commit) = self.selected_commit_id() else {
            return Vec::new();
        };
        let sha = commit.short();
        let entries = self.pick_entries(&commit).into_iter();
        let command = |entry| {
            let command = self.pick_command(entry);
            Command {
                // The commit can be typed too.
                other_name: format!("{} {sha}", command.other_name),
                note: Some(sha.to_owned()),
                ..command
            }
        };
        entries.map(command).collect()
    }

    /// The command of an entry about a commit or a branch.
    pub(super) fn pick_command(&self, entry: PickEntry) -> Command {
        let head = self.head_name();
        let (_, other_name) = names(|language| pick_name(&entry.pick, &head, language));
        let rebases = matches!(
            entry.pick,
            Pick::Rebase(_)
                | Pick::RebaseAll { .. }
                | Pick::RebaseWith { .. }
                | Pick::RebaseOnto { .. }
        );
        let plan = rebases.then(|| self.plan_reason()).flatten();
        Command {
            reason: entry.reason.or(plan).or_else(|| self.acting_reason()),
            label: entry.label,
            other_name,
            note: None,
            id: CommandId::Repo(RepoCommand::Pick(entry.pick)),
        }
    }

    /// A command by its id, with why it cannot be used now.
    pub fn command(&self, id: RepoCommand) -> Command {
        let (label, mut other_name) = names(|language| self.command_name(&id, language));
        let words = |language: Language| id.plain_words(language.code());
        for words in Language::ALL.into_iter().filter_map(words) {
            other_name = format!("{other_name} {words}");
        }
        let acting = || id.runs_git().then(|| self.acting_reason()).flatten();
        let reason = self.command_reason(&id).or_else(acting);
        Command {
            id: CommandId::Repo(id),
            label,
            other_name,
            note: None,
            reason,
        }
    }

    pub(super) fn acting_reason(&self) -> Option<String> {
        self.is_acting().then(|| t!("branch.running").into_owned())
    }

    /// Why nothing may take the place of the graph.
    pub(super) fn plan_reason(&self) -> Option<String> {
        self.rebase_plan()
            .is_some()
            .then(|| t!("palette.why.plan_open").into_owned())
    }

    fn command_name(&self, id: &RepoCommand, language: &str) -> String {
        let (ahead, behind) = self.head_state().map_or((0, 0), |s| (s.ahead, s.behind));
        let button = match id {
            RepoCommand::Pull => {
                return counts_of(t!("pull.button", locale = language), "↓", behind);
            }
            RepoCommand::Push => {
                return counts_of(t!("push.button", locale = language), "↑", ahead);
            }
            RepoCommand::PullBy(mode) => return pull_mode_name(*mode, language),
            RepoCommand::Pick(pick) => return pick_name(pick, &self.head_name(), language),
            RepoCommand::Ref(git_ref, action) => return action.name(git_ref, language),
            RepoCommand::File(path, action) => return action.name(path, language),
            RepoCommand::AskBranch(choice) => return choice.name(&self.head_name(), language),
            other => other,
        };
        match button {
            RepoCommand::Continue => t!("operation.continue", locale = language),
            RepoCommand::Skip => skip_label(self.operation().as_ref(), language).into(),
            RepoCommand::KeepEmpty => t!("operation.keep_empty", locale = language),
            RepoCommand::Abort => t!("operation.abort", locale = language),
            RepoCommand::Resolve => t!("conflict.resolve", locale = language),
            RepoCommand::Fetch => t!("fetch.menu", locale = language),
            RepoCommand::FetchFrom(name) => t!("remote.fetch", locale = language, name = name),
            RepoCommand::ForcePush => t!("push.force.menu", locale = language),
            RepoCommand::NewBranch => t!("branch.create.menu", locale = language),
            RepoCommand::NewTag => t!("tag.create.on_head", locale = language),
            RepoCommand::NewWorktree => t!("worktree.create.menu", locale = language),
            RepoCommand::Stash => t!("stash.push.confirm", locale = language),
            RepoCommand::Pop => t!("toolbar.pop", locale = language),
            RepoCommand::StageAll => t!("stage.all", locale = language),
            RepoCommand::UnstageAll => t!("unstage.all", locale = language),
            RepoCommand::DiscardAll => t!("discard.all.button", locale = language),
            RepoCommand::Message => t!("commit.message.go", locale = language),
            RepoCommand::Amend => t!("commit.amend.choice", locale = language),
            RepoCommand::Undo => t!("menu.repo.undo", locale = language),
            RepoCommand::Redo => t!("menu.repo.redo", locale = language),
            RepoCommand::Reflog => t!("reflog.menu", locale = language),
            RepoCommand::PushTags(remote) => {
                t!("tag.push.all_menu", locale = language, remote = remote)
            }
            RepoCommand::AddRemote => t!("remote.add.menu", locale = language),
            RepoCommand::AddSubmodule => t!("submodule.add.menu", locale = language),
            RepoCommand::UpdateSubmodules => t!("submodule.update_all", locale = language),
            RepoCommand::SyncSubmodules => t!("submodule.sync", locale = language),
            RepoCommand::PruneWorktrees => t!("worktree.prune.section", locale = language),
            RepoCommand::LargeFiles => t!("lfs.patterns.menu", locale = language),
            RepoCommand::Hooks => t!("hook.window.menu", locale = language),
            RepoCommand::Flow if self.flow().is_some() => {
                t!("flow.settings.menu", locale = language)
            }
            RepoCommand::Flow => t!("flow.prepare.menu", locale = language),
            RepoCommand::StartFlow(FlowKind::Feature) => {
                t!("flow.command.feature", locale = language)
            }
            RepoCommand::StartFlow(FlowKind::Release) => {
                t!("flow.command.release", locale = language)
            }
            RepoCommand::StartFlow(FlowKind::Hotfix) => {
                t!("flow.command.hotfix", locale = language)
            }
            RepoCommand::MessageTemplate => t!("template.menu", locale = language),
            RepoCommand::Folders => t!("folders.menu", locale = language),
            RepoCommand::CommitGraph => t!("commit_graph.menu", locale = language),
            RepoCommand::ApplyPatch => t!("patch.apply.menu", locale = language),
            RepoCommand::Terminal => t!("terminal.menu", locale = language),
            RepoCommand::Journal => t!("journal.title", locale = language),
            RepoCommand::RefsPanel => t!("palette.refs_panel", locale = language),
            RepoCommand::Column(Column::Author) => t!("menu.view.author_column", locale = language),
            RepoCommand::Column(Column::Date) => t!("menu.view.date_column", locale = language),
            RepoCommand::Column(Column::Sha) => t!("menu.view.sha_column", locale = language),
            RepoCommand::ShowAllRefs => t!("palette.show_all_refs", locale = language),
            RepoCommand::FocusGraph(true) => t!("focus.reduce", locale = language),
            RepoCommand::FocusGraph(false) => t!("focus.whole", locale = language),
            RepoCommand::Pull
            | RepoCommand::Push
            | RepoCommand::PullBy(_)
            | RepoCommand::Pick(_)
            | RepoCommand::Ref(..)
            | RepoCommand::File(..)
            | RepoCommand::AskBranch(_) => return String::new(),
        }
        .into_owned()
    }

    /// Why a command has nothing to do; a git already at work is told apart.
    pub(super) fn command_reason(&self, id: &RepoCommand) -> Option<String> {
        match id {
            RepoCommand::Ref(git_ref, action) => return self.ref_reason(git_ref, action),
            RepoCommand::File(path, action) => return self.file_reason(path, action),
            RepoCommand::AskBranch(choice) => return self.choice_reason(*choice),
            RepoCommand::Flow => return self.flow_reason(),
            RepoCommand::StartFlow(_) => return self.start_reason(),
            _ => {}
        }
        let snapshot = self.snapshot()?;
        let head = snapshot.head.target();
        let no_commit = || head.is_none().then(|| t!("pick.no_commit"));
        let no_remote = || {
            let none = snapshot.remotes.is_empty();
            none.then(|| t!("palette.why.no_remote"))
        };
        let no_branch = || {
            let none = self.head_state().is_none();
            no_commit().or(none.then(|| t!("palette.why.no_branch")))
        };
        let no_submodule = || {
            let none = snapshot.submodules.is_empty();
            none.then(|| t!("palette.why.no_submodule"))
        };
        let holds = |area, conflicts: bool| {
            let mut files = self.working.files(area).iter();
            files.any(|f| conflicts || f.status != ChangeStatus::Conflicted)
        };
        let reason =
            match id {
                RepoCommand::Continue => match self.conflicts().len() {
                    0 => None,
                    1 => Some(t!("operation.conflicts.one", count = 1)),
                    count => Some(t!("operation.conflicts.other", count = count)),
                },
                RepoCommand::Fetch | RepoCommand::FetchFrom(_) | RepoCommand::PushTags(_) => {
                    no_remote()
                }
                RepoCommand::Pull | RepoCommand::PullBy(_) | RepoCommand::Push => no_branch(),
                RepoCommand::ForcePush => no_branch().or_else(no_remote),
                RepoCommand::NewBranch
                | RepoCommand::NewTag
                | RepoCommand::NewWorktree
                | RepoCommand::Amend => no_commit(),
                RepoCommand::Stash => {
                    let none = self.working.is_empty();
                    no_commit().or(none.then(|| t!("palette.why.no_file")))
                }
                RepoCommand::Message => {
                    let none = self.working.is_empty() && !self.is_amending();
                    none.then(|| t!("palette.why.no_file"))
                }
                RepoCommand::Pop => {
                    let none = self.newest_stash().is_none();
                    none.then(|| t!("palette.why.no_stash"))
                }
                RepoCommand::StageAll => (!holds(ChangeArea::Unstaged, false))
                    .then(|| t!("palette.why.nothing_to_stage")),
                RepoCommand::UnstageAll => {
                    (!holds(ChangeArea::Staged, true)).then(|| t!("palette.why.nothing_staged"))
                }
                RepoCommand::DiscardAll => (!holds(ChangeArea::Unstaged, false))
                    .then(|| t!("palette.why.nothing_to_discard")),
                RepoCommand::Undo => (!self.can_undo()).then(|| t!("palette.why.nothing_to_undo")),
                RepoCommand::Redo => (!self.can_redo()).then(|| t!("palette.why.nothing_to_redo")),
                RepoCommand::UpdateSubmodules | RepoCommand::SyncSubmodules => no_submodule(),
                RepoCommand::PruneWorktrees => {
                    (!self.has_prunable_worktree()).then(|| t!("palette.why.no_missing_worktree"))
                }
                _ => None,
            };
        reason.map(|reason| reason.into_owned())
    }

    /// The same from the keys: says why when it cannot be done, and waits behind a question.
    pub(super) fn on_run_command(
        &mut self,
        RunCommand(id): &RunCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompt().is_some() || self.hooks.is_some() || self.snapshot().is_none() {
            return;
        }
        let command = self.command(id.clone());
        match command.reason {
            None => self.run_command(id, window, cx),
            Some(reason) => {
                let title = t!("shortcuts.refused", name = command.label).into_owned();
                self.announce_once(title, reason, cx);
            }
        }
    }

    /// Does what the command says, with the questions it always asks.
    pub fn run_command(&mut self, id: &RepoCommand, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.snapshot().and_then(|s| s.head.target().cloned());
        match id {
            RepoCommand::Continue => self.continue_operation(cx),
            RepoCommand::Skip => self.skip_commit(cx),
            RepoCommand::KeepEmpty => self.keep_empty_commit(cx),
            RepoCommand::Abort => self.abort_operation(cx),
            RepoCommand::Resolve => self.resolve_first(window, cx),
            RepoCommand::Fetch => self.fetch(cx),
            RepoCommand::FetchFrom(name) => {
                let remote = Some(name.clone());
                self.run_action(GitAction::Fetch { remote }, cx);
            }
            RepoCommand::Pull => self.pull(cx),
            RepoCommand::PullBy(mode) => self.pull_by(*mode, cx),
            RepoCommand::Push => self.push(cx),
            RepoCommand::ForcePush => self.ask_force_push(window, cx),
            RepoCommand::NewBranch => self.ask_branch_here(window, cx),
            RepoCommand::NewTag => {
                if let Some(head) = head {
                    self.ask_new_tag(head, window, cx);
                }
            }
            RepoCommand::NewWorktree => {
                if let Some(head) = head {
                    self.ask_new_worktree(WorktreeSource::Commit(head), window, cx);
                }
            }
            RepoCommand::Stash => self.ask_stash(window, cx),
            RepoCommand::Pop => self.pop_stash(cx),
            RepoCommand::StageAll => self.toggle_all_staged(ChangeArea::Unstaged, cx),
            RepoCommand::UnstageAll => self.toggle_all_staged(ChangeArea::Staged, cx),
            RepoCommand::DiscardAll => self.ask_discard(None, window, cx),
            RepoCommand::Message => self.go_to_message(window, cx),
            RepoCommand::Amend => self.amend_last_commit(cx),
            RepoCommand::Undo => self.undo_last(cx),
            RepoCommand::Redo => self.redo_last(window, cx),
            RepoCommand::Reflog => self.on_show_reflog(&ShowReflog, window, cx),
            RepoCommand::PushTags(remote) => {
                let remote = remote.clone();
                self.run_action(GitAction::PushTags { remote }, cx);
            }
            RepoCommand::AddRemote => self.ask_new_remote(window, cx),
            RepoCommand::AddSubmodule => self.ask_new_submodule(window, cx),
            RepoCommand::UpdateSubmodules => self.update_submodules(Vec::new(), cx),
            RepoCommand::SyncSubmodules => self.sync_submodules(cx),
            RepoCommand::PruneWorktrees => self.prune_worktrees(cx),
            RepoCommand::LargeFiles => self.ask_patterns(window, cx),
            RepoCommand::Hooks => self.show_hooks(None, window, cx),
            RepoCommand::Flow => self.ask_flow(window, cx),
            RepoCommand::StartFlow(kind) => self.ask_start_flow(*kind, window, cx),
            RepoCommand::MessageTemplate => self.ask_template(window, cx),
            RepoCommand::Folders => self.ask_folders(cx),
            RepoCommand::CommitGraph => self.show_commit_graph(cx),
            RepoCommand::ApplyPatch => self.ask_patch(window, cx),
            RepoCommand::Terminal => self.toggle_terminal(window, cx),
            RepoCommand::Journal => self.toggle_journal(cx),
            RepoCommand::RefsPanel => self.toggle_refs_panel(cx),
            RepoCommand::Column(column) => self.toggle_column(*column, cx),
            RepoCommand::ShowAllRefs => self.show_all_refs(cx),
            RepoCommand::FocusGraph(on) => self.focus_graph(*on, cx),
            RepoCommand::Pick(pick) => self.start_pick(pick.clone(), window, cx),
            RepoCommand::Ref(git_ref, action) => self.run_ref_action(git_ref, action, window, cx),
            RepoCommand::File(path, action) => self.run_file_action(path, action, window, cx),
            // The palette asks.
            RepoCommand::AskBranch(_) => {}
        }
    }
}

/// The entry of the commit menu in one language, as `pick_entries` writes it.
fn pick_name(pick: &Pick, head: &str, language: &str) -> String {
    match pick {
        Pick::CherryPick(_) => t!("pick.cherry_pick", locale = language, name = head),
        Pick::Revert(_) => t!("pick.revert", locale = language),
        Pick::CherryPickAll(commits) => t!(
            "selection.cherry_pick",
            locale = language,
            count = commits.len(),
            name = head
        ),
        Pick::RevertAll(commits) => {
            t!("selection.revert", locale = language, count = commits.len())
        }
        Pick::RebaseAll {
            commits, action, ..
        } => match action {
            RebaseAction::Squash => t!("selection.squash", locale = language),
            RebaseAction::Fixup => t!("selection.fixup", locale = language),
            _ => t!("selection.drop", locale = language, count = commits.len()),
        },
        Pick::ResetHere(_) => t!("reflog.back.menu", locale = language, branch = head),
        Pick::Advance(_) => t!("branch.twin.advance", locale = language, name = head),
        Pick::EraseChanges(_) => t!("reset.stays_menu", locale = language),
        Pick::Uncommit(_) => t!("uncommit.menu", locale = language),
        Pick::Checkout(_) => t!("commit.checkout.menu", locale = language),
        Pick::Merge {
            name: Some(name), ..
        } => t!("merge.menu", locale = language, name = name, head = head),
        Pick::Merge { name: None, .. } => t!("merge.menu_commit", locale = language, head = head),
        Pick::Rebase(_) => t!("rebase.menu", locale = language, head = head),
        Pick::RebaseOnto {
            name,
            interactive: false,
            ..
        } => t!(
            "rebase.onto_menu",
            locale = language,
            head = head,
            name = name
        ),
        Pick::RebaseOnto { name, .. } => t!(
            "rebase.onto_interactive_menu",
            locale = language,
            head = head,
            name = name
        ),
        Pick::RebaseWith { action, .. } => match action {
            RebaseAction::Reword => t!("rebase.reword_menu", locale = language),
            RebaseAction::Squash => t!("rebase.squash_menu", locale = language),
            RebaseAction::Fixup => t!("rebase.fixup_menu", locale = language),
            RebaseAction::Drop => t!("rebase.drop_menu", locale = language),
            _ => t!("rebase.menu", locale = language, head = head),
        },
    }
    .into_owned()
}

/// The entry of a menu that runs a command, greyed when it cannot be used.
pub(super) fn command_item(view: &WeakEntity<RepoView>, command: Command) -> PopupMenuItem {
    keyed_item(view, command, None)
}

fn keyed_item(
    view: &WeakEntity<RepoView>,
    command: Command,
    keys: Option<String>,
) -> PopupMenuItem {
    let view = view.clone();
    let item = named_item(command.label, keys).disabled(command.reason.is_some());
    item.on_click(move |_, window, cx| {
        if let CommandId::Repo(id) = &command.id {
            let _ = view.update(cx, |view, cx| view.run_command(id, window, cx));
        }
    })
}

/// The same from the id of the command; none once the repository is closed.
pub(super) fn item_of(
    view: &WeakEntity<RepoView>,
    id: RepoCommand,
    cx: &App,
) -> Option<PopupMenuItem> {
    let command = view.upgrade()?.read(cx).command(id);
    let keys = command.id.action();
    let keys = keys.and_then(|does| written_for(&*does, cx));
    Some(keyed_item(view, command, keys))
}
