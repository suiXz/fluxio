//! Actions on branches: the questions they ask, their running, and what git answers when it refuses.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fluxio_core::{CommitId, GitRef, OperationKind, RefKind, has_password, safe_to_copy};
use fluxio_git::actions::{
    Git, GitAction, GitFailure, GitProblem, MergeMode, PushReport, is_branch_name,
};
use fluxio_git::ask::Work;
use fluxio_git::hook_run::{FailedHook, HookRun, HookTrouble, RunningHook};
use fluxio_git::journal::Journal;
use fluxio_git::large_files::LargeFile;
use fluxio_git::reset::Kept;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, ElementId, Entity, SharedString,
    Subscription, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::action_names::action_name;
use super::ask_card::{self, AskCard, Asks, asker, reason};
use super::auto_fetch;
use super::before_rebase::{BeforeRebasePrompt, before_rebase_card};
use super::branch_picks::{self, DeletePrompt};
use super::commit_form::CommitPush;
use super::commit_graph;
use super::discarding::{self, DiscardedPrompt};
use super::file_editor::{Then, UnsavedPrompt, unsaved_card};
use super::file_picks::StashFiles;
use super::finish_prompt::{FinishPrompt, finish_card};
use super::folders_prompt::{FoldersPrompt, folders_card};
use super::gitflow::{FlowPrompt, StartPrompt, flow_card, start_card};
use super::hook_cards::{self, HookOutput, late_title, refusal_title, stopped_message};
use super::lfs_prompts::{PatternsPrompt, TrackPrompt, patterns_card, track_card};
use super::marks::Mark;
use super::merges_prompt::{MergesPrompt, merges_card};
use super::movable::{handle, movable};
use super::move_commit::{MovePrompt, move_card};
use super::notifications::{Again, Failure};
use super::open_branch::{Twins, twins_buttons, twins_text};
use super::open_commit::{Landing, branch_button, landing_choice, landing_text, look_button};
use super::patch_apply::{ApplyPrompt, apply_card};
use super::patch_export::{ExportPrompt, export_card};
use super::push_actions::{DestinationPrompt, PushToPrompt, destination_card, push_to_card};
use super::remote_actions::{RemotePrompt, remote_card};
use super::repo_view::{RepoEvent, RepoView};
use super::reset_prompt::{ResetPrompt, reset_card};
use super::signs::Sign;
use super::squash_prompt::{Gathered, SquashMessage};
use super::submodule_actions::{SubmodulePrompt, submodule_card};
use super::tag_actions::{TagPrompt, is_reported, tag_card, tag_push_message};
use super::template_prompt::{TemplatePrompt, template_card};
use super::terminal_panel::{RunningPrompt, running_card};
use super::theme::{code_font, skin};
use super::undo::MessageMove;
use super::upstream_prompt::{UpstreamPrompt, upstream_card};
use super::working::files_label;
use super::worktree_actions::{WorktreePrompt, worktree_card};
use super::worktree_prompts::{self, LockPrompt, RemoveWorktreePrompt};
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::{edit_menu, explain_git_problem};
use crate::keeping::forget_logins;
use crate::model::commits::Picked;
use crate::model::git_journal::ActionEnd;
use crate::model::snapshot::{LabelKind, RefLabel, RepoSnapshot};
use crate::settings::Draft;

const CARD_WIDTH: f32 = 440.0;
/// Of a card with three buttons.
const WIDE_CARD: f32 = 540.0;
/// Of a card with four buttons.
const WIDEST_CARD: f32 = 720.0;
/// More commits than this are counted, not listed.
const MAX_LISTED: usize = 20;
/// An action shorter than this is not announced.
const SLOW: Duration = Duration::from_millis(400);

/// What is shown over the repository, waiting for the user.
pub enum Prompt {
    Name(NamePrompt),
    Confirm(Confirm),
    Tag(TagPrompt),
    Worktree(WorktreePrompt),
    Submodule(SubmodulePrompt),
    Remote(RemotePrompt),
    Reset(ResetPrompt),
    Merges(MergesPrompt),
    Destination(DestinationPrompt),
    PushTo(PushToPrompt),
    Upstream(UpstreamPrompt),
    Flow(FlowPrompt),
    StartFlow(StartPrompt),
    Finish(FinishPrompt),
    Move(MovePrompt),
    BeforeRebase(BeforeRebasePrompt),
    Track(TrackPrompt),
    Patterns(PatternsPrompt),
    Discarded(DiscardedPrompt),
    HookOutput(HookOutput),
    Template(TemplatePrompt),
    Export(ExportPrompt),
    Apply(ApplyPrompt),
    DeleteBranches(DeletePrompt),
    LockWorktree(LockPrompt),
    RemoveWorktree(RemoveWorktreePrompt),
    Folders(FoldersPrompt),
    Unsaved(UnsavedPrompt),
    Running(RunningPrompt),
    /// The automatic fetch does not start any more, and why.
    FetchPaused,
    /// The commit-graph of the repository, and what can be done with it.
    CommitGraph,
}

/// Asks before something that is hard to undo.
pub struct Confirm {
    pub(super) title: String,
    pub(super) text: String,
    /// Shown in red under the text: what will be lost.
    pub(super) warning: Option<String>,
    pub(super) button: String,
    /// Shown under the text, as git writes them.
    pub(super) lines: Vec<String>,
    /// Done one after the other; a failure stops them.
    pub(super) actions: Vec<GitAction>,
    /// A second answer, with its own button and actions.
    pub(super) other: Option<(String, Vec<GitAction>)>,
}

/// Asks for the name of a branch, new or renamed.
pub struct NamePrompt {
    purpose: Purpose,
    input: Entity<InputState>,
    /// The message of a merge that makes a single commit, next to the one of a merge commit.
    pub(super) squash: Option<SquashMessage>,
    _events: Subscription,
}

impl NamePrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.squash() {
            Some(squash) => squash.focus(window, cx),
            None => self.input.update(cx, |input, cx| input.focus(window, cx)),
        }
    }

    /// The message of the single commit, when that is what the merge is to make.
    pub(super) fn squash(&self) -> Option<&SquashMessage> {
        let squashes = matches!(
            self.purpose,
            Purpose::Merge {
                mode: MergeMode::Squash,
                ..
            }
        );
        self.squash.as_ref().filter(|_| squashes)
    }

    fn twins(&self) -> Option<&Twins> {
        match &self.purpose {
            Purpose::Create {
                asked: Asked::Twins(twins),
                ..
            } => Some(twins),
            _ => None,
        }
    }

    pub(super) fn landing(&self) -> Option<&Landing> {
        match &self.purpose {
            Purpose::Create {
                asked: Asked::Commit(landing),
                ..
            } => Some(landing),
            _ => None,
        }
    }
}

#[derive(Clone)]
enum Purpose {
    Create {
        at: CommitId,
        switch: bool,
        asked: Asked,
    },
    Rename {
        from: String,
    },
    /// Every uncommitted file, or only these ones.
    Stash(StashFiles),
    RenameStash {
        stash: CommitId,
        from: String,
    },
    /// The text is the message of the merge commit.
    Merge {
        commit: CommitId,
        name: String,
        count: usize,
        mode: MergeMode,
    },
}

/// Where the question of a new branch came from: it offers other answers there.
#[derive(Clone)]
enum Asked {
    /// The entry of a menu, which offers nothing else.
    Menu,
    /// The branches of the same name.
    Twins(Twins),
    /// The checkout of a commit.
    Commit(Landing),
}

/// What git gave when an action went well.
enum Outcome {
    Pushed(PushReport),
    Done(Box<Kept>),
}

/// The first commits, one per line, then how many others there are.
pub(super) fn listed(commits: &Picked) -> Vec<String> {
    let first = commits.first(MAX_LISTED);
    let mut lines: Vec<String> = first
        .iter()
        .map(|c| format!("{} {}", c.id.short(), c.summary))
        .collect();
    if commits.len() > MAX_LISTED {
        lines.push(format!("+{}", commits.len() - MAX_LISTED));
    }
    lines
}

/// Title of the message shown when git refuses an action.
fn failure_title(action: &GitAction) -> String {
    match action {
        GitAction::Switch { branch } | GitAction::Track { branch, .. } => {
            t!("branch.failed.switch", name = branch)
        }
        GitAction::Create { branch, .. } => t!("branch.failed.create", name = branch),
        GitAction::Rename { from, .. } => t!("branch.failed.rename", name = from),
        GitAction::Delete { branch, .. } => t!("branch.failed.delete", name = branch),
        GitAction::SetUpstream { .. } => t!("upstream.failed"),
        GitAction::PrepareFlow { .. } => t!("flow.failed.prepare"),
        GitAction::FinishFlow(_) => t!("flow.failed.finish"),
        GitAction::UndoFlow(_) => t!("undo.failed"),
        GitAction::DeleteRemoteBranch { name, remote, .. } => {
            t!("branch.failed.delete", name = format!("{remote}/{name}"))
        }
        GitAction::DeleteBranches { .. } => t!("branches.failed"),
        GitAction::RestoreRemoteBranch { .. } | GitAction::RestoreBranches { .. } => {
            t!("undo.failed")
        }
        GitAction::AddRemote { name, .. } => t!("remote.failed.add", name = name),
        GitAction::RenameRemote { from: name, .. } | GitAction::SetRemoteAddress { name, .. } => {
            t!("remote.failed.edit", name = name)
        }
        GitAction::RemoveRemote { name } => t!("remote.failed.remove", name = name),
        GitAction::Fetch { .. } => t!("fetch.failed"),
        GitAction::Deepen { .. } => t!("incomplete.failed"),
        GitAction::ChooseFolders { .. } => t!("folders.failed"),
        GitAction::Pull { .. } => t!("pull.failed"),
        GitAction::Push { .. }
        | GitAction::ForcePush { .. }
        | GitAction::PushTag { .. }
        | GitAction::PushTags { .. }
        | GitAction::DeleteRemoteTag { .. } => t!("push.failed"),
        GitAction::CreateTag { name, .. } => t!("tag.failed.create", name = name),
        GitAction::DeleteTag { name, .. } => t!("tag.failed.delete", name = name),
        GitAction::RestoreTag { name, .. } => t!("tag.failed.restore", name = name),
        GitAction::Detach { tag, .. } => t!("branch.failed.switch", name = tag),
        GitAction::Stage { .. } | GitAction::Patch { reverse: false, .. } => t!("stage.failed"),
        GitAction::Unstage { .. } | GitAction::Patch { .. } => t!("unstage.failed"),
        GitAction::Discard { .. } | GitAction::DiscardLines { .. } => t!("discard.failed"),
        GitAction::RevertLines { .. } => t!("pick.revert_failed"),
        GitAction::Commit { .. } => t!("commit.failed"),
        GitAction::Amend { .. } => t!("commit.amend.failed"),
        GitAction::StashPush { .. } => t!("stash.push.failed"),
        GitAction::TakeVersion { .. } => t!("version.failed"),
        GitAction::SaveCopy { .. } => t!("version.save.failed"),
        GitAction::ApplyPatch { .. } => t!("patch.apply.failed"),
        GitAction::TakePatchBack { .. } => t!("patch.back.failed"),
        GitAction::ExportPatch { .. } => t!("patch.export.failed"),
        GitAction::TakeFromStash { .. } => t!("stash.take.failed"),
        GitAction::StashApply { .. } => t!("stash.apply.failed"),
        GitAction::StashPop { .. } => t!("stash.pop.failed"),
        GitAction::StashDrop { .. } => t!("stash.drop.failed"),
        GitAction::RenameStash { .. } => t!("stash.rename.failed"),
        GitAction::Abort(_) => t!("operation.abort_failed"),
        GitAction::Continue(_) | GitAction::SkipCommit(_) | GitAction::KeepEmpty => {
            t!("operation.continue_failed")
        }
        GitAction::ResolveWhole { keep, delete, .. } => {
            match keep.iter().chain(delete).collect::<Vec<_>>().as_slice() {
                [path] => t!("conflict.whole_failed", path = path),
                _ => t!("conflict.list.take_failed"),
            }
        }
        GitAction::Unresolve { .. } => t!("conflict.unresolve_failed"),
        GitAction::CherryPick { .. } => t!("pick.cherry_pick_failed"),
        GitAction::Revert { .. } => t!("pick.revert_failed"),
        GitAction::Merge { .. } => t!("merge.failed"),
        GitAction::UndoTo { .. } | GitAction::MoveHead { .. } | GitAction::MoveBranch { .. } => {
            t!("undo.failed")
        }
        GitAction::ResetBranch { .. } => t!("reflog.reset_failed"),
        GitAction::UndoReset { .. }
        | GitAction::BringBack { .. }
        | GitAction::RestoreBranch { .. }
        | GitAction::RestoreStash { .. } => t!("undo.failed"),
        GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => t!("rebase.failed"),
        GitAction::AddWorktree { .. } => t!("worktree.failed.add"),
        GitAction::RemoveWorktree { .. } => t!("worktree.failed.remove"),
        GitAction::PruneWorktrees => t!("worktree.failed.prune"),
        GitAction::LockWorktree { .. } => t!("worktree.failed.lock"),
        GitAction::UnlockWorktree { .. } => t!("worktree.failed.unlock"),
        GitAction::UpdateSubmodules { .. } => t!("submodule.failed.update"),
        GitAction::SendLargeFiles { .. } => t!("lfs.send_failed"),
        GitAction::PullLargeFiles | GitAction::DownloadLargeFile { .. } => t!("lfs.failed"),
        GitAction::SyncSubmodules => t!("submodule.failed.sync"),
        GitAction::AddSubmodule { .. } => t!("submodule.failed.add"),
        GitAction::RemoveSubmodule { .. } => t!("submodule.failed.remove"),
        GitAction::ResolveSubmodule { .. } => t!("submodule.failed.resolve"),
        GitAction::RestoreSubmodule { .. } => t!("submodule.failed.restore"),
    }
    .into_owned()
}

impl RepoView {
    pub fn prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref()
    }

    /// Whether git is running for this repository.
    pub fn is_acting(&self) -> bool {
        self._action.is_some()
    }

    /// Checks out a branch; a remote one gives a local branch that follows it.
    pub fn switch_to(&mut self, git_ref: &GitRef, cx: &mut Context<Self>) {
        // Git refuses a branch another worktree has: that worktree is shown instead.
        if let Some(path) = self.busy_worktree(git_ref) {
            self.open_worktree(&path, cx);
            return;
        }
        if let Some(action) = self.switch_action(git_ref) {
            self.run_action(action, cx);
        }
    }

    /// The branch behind a graph label, the local one when there is one.
    pub(super) fn label_ref(&self, label: &RefLabel) -> Option<GitRef> {
        let LabelKind::Branch { local, remote, .. } = &label.kind else {
            return None;
        };
        let (name, local) = match remote {
            Some(remote) if !local => (format!("{remote}/{}", label.text), false),
            _ => (label.text.clone(), true),
        };
        let refs = self.snapshot()?.refs.iter();
        let kind_fits = |kind: &RefKind| match kind {
            RefKind::LocalBranch => local,
            RefKind::RemoteBranch { .. } => !local,
            _ => false,
        };
        refs.filter(|r| r.name == name)
            .find(|r| kind_fits(&r.kind))
            .cloned()
    }

    /// Folder of the other worktree that has the local branch of this ref checked out.
    pub fn busy_worktree(&self, git_ref: &GitRef) -> Option<std::path::PathBuf> {
        let branch = match &git_ref.kind {
            RefKind::LocalBranch => git_ref.name.as_str(),
            RefKind::RemoteBranch { remote } => {
                let name = git_ref.name.strip_prefix(remote.as_str())?;
                name.strip_prefix('/')?
            }
            _ => return None,
        };
        let snapshot = self.snapshot()?;
        let worktree = snapshot.worktree_using(branch, self.path())?;
        let local = git_ref.kind == RefKind::LocalBranch || self.has_local_branch(branch);
        local.then(|| worktree.path.clone())
    }

    fn switch_action(&self, git_ref: &GitRef) -> Option<GitAction> {
        let branch = match &git_ref.kind {
            RefKind::LocalBranch => git_ref.name.clone(),
            RefKind::RemoteBranch { remote } => {
                let name = git_ref.name.strip_prefix(remote.as_str())?;
                name.strip_prefix('/')?.to_owned()
            }
            _ => return None,
        };
        if git_ref.kind == RefKind::LocalBranch || self.has_local_branch(&branch) {
            return (!self.is_current(&branch)).then_some(GitAction::Switch { branch });
        }
        Some(GitAction::Track {
            branch,
            remote_ref: git_ref.full_name.clone(),
        })
    }

    /// Whether the selected commit is the one checked out.
    fn on_head(&self) -> bool {
        let head = self.snapshot().and_then(|s| s.head.target());
        head.is_some() && self.selected_commit_id().as_ref() == head
    }

    fn has_local_branch(&self, name: &str) -> bool {
        let refs = self.snapshot().map(|s| s.refs.as_slice());
        let mut refs = refs.unwrap_or_default().iter();
        refs.any(|r| r.kind == RefKind::LocalBranch && r.name == name)
    }

    fn is_current(&self, branch: &str) -> bool {
        let head = self.snapshot().map(|s| &s.head);
        matches!(head, Some(fluxio_core::Head::Branch { name, .. }) if name == branch)
    }

    /// Asks for the name of a branch to create on a commit.
    pub fn ask_new_branch(&mut self, at: CommitId, window: &mut Window, cx: &mut Context<Self>) {
        let purpose = Purpose::Create {
            at,
            switch: true,
            asked: Asked::Menu,
        };
        self.ask_name(purpose, "", window, cx);
    }

    /// Asks how to go on a commit: on a branch that is there, on a new one, or on none.
    pub(super) fn ask_landing(
        &mut self,
        landing: Landing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let purpose = Purpose::Create {
            at: landing.at.clone(),
            switch: true,
            asked: Asked::Commit(landing),
        };
        self.ask_name(purpose, "", window, cx);
    }

    /// Asks between a new branch on the remote one, and the local one that has its name.
    pub(super) fn ask_twin(&mut self, twins: Twins, window: &mut Window, cx: &mut Context<Self>) {
        let purpose = Purpose::Create {
            at: twins.there.target.clone(),
            switch: true,
            asked: Asked::Twins(twins),
        };
        self.ask_name(purpose, "", window, cx);
    }

    pub fn ask_rename(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let from = branch.to_owned();
        self.ask_name(Purpose::Rename { from }, branch, window, cx);
    }

    fn ask_name(
        &mut self,
        purpose: Purpose,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let input = InputState::new(window, cx).default_value(value.to_owned());
            match &purpose {
                Purpose::Stash(files) if !files.names.is_empty() => {
                    input.placeholder(t!("stash.files.name"))
                }
                Purpose::Create {
                    asked: Asked::Twins(_) | Asked::Commit(_),
                    ..
                } => input.placeholder(t!("branch.twin.new_name")),
                _ => input,
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let events =
            cx.subscribe_in(
                &input,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            );
        self.prompt = Some(Prompt::Name(NamePrompt {
            purpose,
            input,
            squash: None,
            _events: events,
        }));
        cx.notify();
    }

    /// Asks how to merge `commit`, shown as `name`, into HEAD, with git's message to change.
    pub fn ask_merge(
        &mut self,
        commit: CommitId,
        name: String,
        count: usize,
        gathered: Gathered,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.merge_mode;
        let purpose = Purpose::Merge {
            commit,
            name,
            count,
            mode,
        };
        self.ask_name(purpose, &gathered.message, window, cx);
        let squash = SquashMessage::new(gathered, window, cx);
        if let Some(Prompt::Name(prompt)) = &mut self.prompt {
            prompt.squash = Some(squash);
            prompt.focus(window, cx);
        }
    }

    pub fn ask_drop(&mut self, stash: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        let confirm = Confirm {
            warning: None,
            other: None,
            lines: Vec::new(),
            title: t!("stash.drop.title", name = self.stash_name(stash)).into_owned(),
            text: t!("stash.drop.text").into_owned(),
            button: t!("stash.drop.confirm").into_owned(),
            actions: vec![GitAction::StashDrop {
                stash: stash.target.clone(),
            }],
        };
        self.ask(confirm, window, cx);
    }

    pub fn ask_rename_stash(
        &mut self,
        stash: &GitRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names = self.snapshot().map(RepoSnapshot::stash_names);
        let from = names.and_then(|names| names.get(&stash.target).cloned());
        let from = from.unwrap_or_default();
        let purpose = Purpose::RenameStash {
            stash: stash.target.clone(),
            from: from.clone(),
        };
        self.ask_name(purpose, &from, window, cx);
    }

    /// The name of a stash, or its number when it has none.
    fn stash_name(&self, stash: &GitRef) -> String {
        let names = self.snapshot().map(RepoSnapshot::stash_names);
        let name = names.and_then(|names| names.get(&stash.target).cloned());
        name.unwrap_or_else(|| stash.name.clone())
    }

    pub(super) fn ask(&mut self, confirm: Confirm, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Confirm(confirm));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    /// Asks for a name, which may be empty, then puts the uncommitted files aside.
    pub fn ask_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_stash_of(StashFiles::default(), window, cx);
    }

    /// Asks for the name of a stash of these files, all of them when there is none.
    pub(super) fn ask_stash_of(
        &mut self,
        files: StashFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_name(Purpose::Stash(files), "", window, cx);
    }

    /// Why the name typed cannot be used; nothing while there is none.
    fn name_error(&self, name: &str, purpose: &Purpose) -> Option<String> {
        let unchanged = matches!(purpose, Purpose::Rename { from } if from == name);
        let free = matches!(
            purpose,
            Purpose::Stash(_) | Purpose::RenameStash { .. } | Purpose::Merge { .. }
        );
        if name.is_empty() || unchanged || free {
            return None;
        }
        if !is_branch_name(name) {
            return Some(t!("branch.invalid_name").into_owned());
        }
        let taken = self.has_local_branch(name);
        taken.then(|| t!("branch.name_taken", name = name).into_owned())
    }

    /// What the open question would do; nothing while its answer is not usable.
    fn prompted_action(&self, cx: &App) -> Option<GitAction> {
        match self.prompt.as_ref()? {
            Prompt::Confirm(confirm) => confirm.actions.first().cloned(),
            Prompt::Reset(prompt) => Some(prompt.action()),
            Prompt::DeleteBranches(prompt) => prompt.action(),
            Prompt::LockWorktree(prompt) => Some(prompt.action(cx)),
            Prompt::RemoveWorktree(prompt) => prompt.actions().into_iter().next(),
            // Answered by a click on one of them.
            Prompt::Destination(_) => None,
            // Its answer is also kept for the next pulls.
            Prompt::Merges(_) => None,
            // They change a file of the repository, without git.
            Prompt::Track(_)
            | Prompt::Patterns(_)
            | Prompt::Template(_)
            | Prompt::Unsaved(_)
            | Prompt::Export(_)
            | Prompt::Apply(_) => None,
            Prompt::Folders(prompt) => self.prompted_folders(prompt),
            // Only shown.
            Prompt::Discarded(_) | Prompt::HookOutput(_) => None,
            // It stops a command, not git.
            Prompt::Running(_) => None,
            // Its buttons do not wait for the other actions.
            Prompt::CommitGraph => None,
            Prompt::FetchPaused => Some(GitAction::Fetch { remote: None }),
            Prompt::PushTo(prompt) => self.prompted_push(prompt, cx),
            Prompt::Upstream(prompt) => self.prompted_upstream(prompt),
            Prompt::Flow(prompt) => self.prompted_flow(prompt, cx),
            Prompt::StartFlow(prompt) => self.prompted_start(prompt, cx),
            Prompt::Finish(prompt) => self.prompted_finish(prompt, cx),
            Prompt::Move(prompt) => Some(prompt.action()),
            Prompt::BeforeRebase(prompt) => Some(prompt.action()),
            Prompt::Tag(prompt) => self.prompted_tag(prompt, cx)?.into_iter().next(),
            Prompt::Worktree(prompt) => self.prompted_worktree(prompt, cx),
            Prompt::Submodule(prompt) => self.prompted_submodule(prompt, cx),
            Prompt::Remote(prompt) => self.prompted_remote(prompt, cx)?.into_iter().next(),
            Prompt::Name(prompt) => {
                let name = prompt.input.read(cx).value().trim().to_owned();
                if let Purpose::Stash(files) = &prompt.purpose {
                    return Some(GitAction::StashPush {
                        message: name,
                        paths: files.paths.clone(),
                    });
                }
                if let Purpose::Merge { commit, mode, .. } = &prompt.purpose {
                    let message = match prompt.squash() {
                        Some(squash) => squash.message(cx)?,
                        None => prompt.input.read(cx).value().trim().to_owned(),
                    };
                    return (!message.is_empty()).then(|| GitAction::Merge {
                        commit: commit.clone(),
                        mode: *mode,
                        message,
                    });
                }
                if name.is_empty() || self.name_error(&name, &prompt.purpose).is_some() {
                    return None;
                }
                // Git checks out nothing in the middle of a merge or a rebase.
                if prompt.landing().is_some() && self.operation().is_some() {
                    return None;
                }
                match prompt.purpose.clone() {
                    Purpose::Create { at, switch, .. } => Some(GitAction::Create {
                        branch: name,
                        at,
                        switch,
                    }),
                    Purpose::Rename { from } => {
                        (from != name).then_some(GitAction::Rename { from, to: name })
                    }
                    Purpose::RenameStash { stash, from } => {
                        (from != name).then_some(GitAction::RenameStash { stash, name })
                    }
                    Purpose::Stash(_) | Purpose::Merge { .. } => None,
                }
            }
        }
    }

    /// Without a name, Enter moves the local branch forward when that is all it needs.
    fn advance_unnamed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(Prompt::Name(prompt)) = &self.prompt else {
            return false;
        };
        let twins = prompt.twins().filter(|twins| twins.is_behind()).cloned();
        let is_empty = prompt.input.read(cx).value().trim().is_empty();
        let Some(twins) = twins.filter(|_| is_empty) else {
            return false;
        };
        self.advance_twin(&twins, window, cx);
        true
    }

    /// Which branch of the commit the question is about.
    pub(super) fn choose_landing(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Prompt::Name(prompt)) = &mut self.prompt
            && let Purpose::Create {
                asked: Asked::Commit(landing),
                ..
            } = &mut prompt.purpose
        {
            landing.choose(index);
            prompt.focus(window, cx);
            cx.notify();
        }
    }

    /// Without a name, Enter checks out the branch that is on the commit.
    fn land_unnamed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(Prompt::Name(prompt)) = &self.prompt else {
            return false;
        };
        let is_empty = prompt.input.read(cx).value().trim().is_empty();
        let landing = prompt.landing().filter(|_| is_empty);
        let Some(branch) = landing.and_then(|landing| landing.branch().cloned()) else {
            return false;
        };
        self.land_on(&branch, window, cx);
        true
    }

    pub fn confirm_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.prompt, Some(Prompt::Unsaved(_))) {
            return self.answer_unsaved(true, window, cx);
        }
        if matches!(self.prompt, Some(Prompt::Running(_))) {
            return self.stop_command(window, cx);
        }
        if self.advance_unnamed(window, cx)
            || self.land_unnamed(window, cx)
            || self.confirm_tracking(window, cx)
            || self.confirm_template(cx)
            || self.save_patch(cx)
            || self.confirm_patch(cx)
            || self.confirm_same_folders(cx)
            || self.confirm_merges(cx)
        {
            return;
        }
        if let Some(action) = self.prompted_action(cx) {
            if self.is_acting() {
                return;
            }
            if let Some(Prompt::Name(prompt)) = &self.prompt
                && let Purpose::Stash(files) = &prompt.purpose
            {
                self.working.stashing = files.names.len();
            }
            if let Some(Prompt::Confirm(confirm)) = &mut self.prompt {
                self.queue = confirm.actions.drain(..).skip(1).collect();
            }
            if let Some(Prompt::RemoveWorktree(prompt)) = &self.prompt {
                self.queue = prompt.actions().into_iter().skip(1).collect();
            }
            if let Some(Prompt::Tag(prompt)) = &self.prompt {
                let actions = self.prompted_tag(prompt, cx).unwrap_or_default();
                self.queue = actions.into_iter().skip(1).collect();
            }
            if let Some(Prompt::Remote(prompt)) = &self.prompt {
                let actions = self.prompted_remote(prompt, cx).unwrap_or_default();
                self.queue = actions.into_iter().skip(1).collect();
            }
            if let (Some(Prompt::PushTo(_)), GitAction::Push { branch, target }) =
                (&self.prompt, &action)
                && target.follow
            {
                self.keep_destination(branch, target, cx);
            }
            self.goes_back = match &self.prompt {
                Some(Prompt::BeforeRebase(prompt)) => Some(prompt.goes_to()),
                _ => None,
            };
            self.open_added = match (&self.prompt, &action) {
                (Some(Prompt::Worktree(prompt)), GitAction::AddWorktree { path, .. }) => {
                    prompt.opens_tab().then(|| path.clone())
                }
                _ => None,
            };
            if let GitAction::RemoveWorktree { path, .. } = &action {
                cx.emit(RepoEvent::CloseRepo(path.clone()));
            }
            if let GitAction::RemoveSubmodule { path, .. } = &action {
                cx.emit(RepoEvent::CloseRepo(self.submodule_folder(path)));
            }
            self.close_prompt(cx);
            self.focus_center(window, cx);
            self.run_action(action, cx);
        }
    }

    /// The merge refused for not moving forward, again with a merge commit.
    pub fn merge_with_commit(&mut self, cx: &mut Context<Self>) {
        if let Some(GitAction::Merge {
            commit, message, ..
        }) = self.last_merge.clone()
        {
            let mode = MergeMode::NoFastForward;
            let action = GitAction::Merge {
                commit,
                mode,
                message,
            };
            self.run_action(action, cx);
        }
    }

    /// Takes the second answer of a confirmation.
    pub fn confirm_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        let Some(Prompt::Confirm(confirm)) = &mut self.prompt else {
            return;
        };
        let Some((_, actions)) = confirm.other.take() else {
            return;
        };
        let mut actions = actions.into_iter();
        let Some(first) = actions.next() else {
            return;
        };
        self.queue = actions.collect();
        self.close_prompt(cx);
        self.focus_center(window, cx);
        self.run_action(first, cx);
    }

    pub fn close_prompt(&mut self, cx: &mut Context<Self>) {
        if self.prompt.take().is_some() {
            // Not sent after all: the commit stays, and its message with it.
            self.commit_push = None;
            self.refocus = true;
            cx.notify();
        }
    }

    /// Runs git in the background, one action at a time.
    pub fn run_action(&mut self, action: GitAction, cx: &mut Context<Self>) {
        self.start_action(action, Way::Usual, cx);
    }

    /// Runs `action` again once git has forgotten the login it has for the repository at `refused`.
    pub(super) fn run_with_other_login(
        &mut self,
        action: GitAction,
        refused: String,
        cx: &mut Context<Self>,
    ) {
        forget_logins(&refused, cx);
        self.start_action(action, Way::OtherLogin(refused), cx);
    }

    /// Runs `action` again without the signature that could not be made.
    pub(super) fn run_unsigned(&mut self, action: GitAction, cx: &mut Context<Self>) {
        self.start_action(action, Way::Unsigned, cx);
    }

    /// Runs `action` once without the hooks that may refuse it.
    pub(super) fn run_without_hooks(&mut self, action: GitAction, cx: &mut Context<Self>) {
        self.start_action(action, Way::WithoutHooks, cx);
    }

    fn start_action(&mut self, action: GitAction, way: Way, cx: &mut Context<Self>) {
        if action.checks_out().is_some() && !self.is_acting() && self.edit_unsaved() {
            let then: Then = Box::new(move |view, _, cx| view.start_action(action, way, cx));
            self.may_leave_edit(Some(then), cx);
            return;
        }
        if matches!(action, GitAction::Merge { .. }) && !self.is_acting() {
            self.last_merge = Some(action.clone());
        }
        if !self.is_acting() {
            let rebases = matches!(
                action,
                GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. }
            );
            if let GitAction::Pull { mode, accepted, .. } = &action {
                self.last_pull = (*mode, *accepted);
            }
            if rebases || matches!(action, GitAction::Pull { .. }) {
                self.last_rebase = rebases.then(|| action.clone());
            }
            if rebases {
                self.offer_force_push = self.rewrites_pushed(&action);
            }
        }
        if self.is_acting() {
            // Quick clicks on files follow one another; anything else waits for the user.
            let follows = matches!(action, GitAction::Commit { .. } | GitAction::Amend { .. });
            let is_usual = matches!(way, Way::Usual);
            if is_usual && self.changing_index && (action.is_index_only() || follows) {
                self.queue.push_back(action);
            }
            return;
        }
        self.changing_index = action.is_index_only();
        let after_commit = match self.commit_push {
            Some(CommitPush::Pushing { note }) => {
                self.commit_push = None;
                matches!(action, GitAction::Push { .. }).then_some(note)
            }
            _ => None,
        };
        self.before_undoable(&action);
        self.follow_moved(&action);
        self._slow = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |view, cx| {
                view.acting_slowly = view.is_acting();
                cx.notify();
            });
        }));
        // Asked before git runs: the new HEAD may be read before git has ended. A pull takes the
        // selection along when it is on HEAD: a stash can keep the old commit in the graph.
        let pulls_head = matches!(action, GitAction::Pull { .. }) && self.on_head();
        self.follow_head = action.checks_out().is_some() || pulls_head;
        let title = failure_title(&action);
        let done_title = match action.checks_out() {
            Some(branch) => t!("branch.failed.hook", name = branch),
            None if matches!(action, GitAction::ApplyPatch { .. }) => t!("patch.conflict.title"),
            None => t!("stash.conflict.title"),
        }
        .into_owned();
        let files_text = match action.may_conflict() {
            true if matches!(action, GitAction::ApplyPatch { .. }) => t!("patch.conflict.text"),
            true => t!("stash.conflict.text"),
            false => t!("branch.failed.files"),
        }
        .into_owned();
        let root = self.path().to_path_buf();
        let squashed = self.squashed_by(&action);
        let asked = action.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.network = action.uses_network().then(|| cancelled.clone());
        let news = self.news_of(&action);
        let sent = self
            .push_message(&action)
            .or_else(|| self.rebase_message(&action));
        let stop = cancelled.clone();
        let git = ready_git(cx);
        // The quick actions have nothing to ask.
        let asker = asker(cx).filter(|_| !action.is_index_only());
        let purpose = self.purpose(&action);
        let journal = Journal::default();
        let noted = journal.clone();
        let quiet = match action.is_index_only() {
            true => None,
            false => self.fetch_clock.give_way(),
        };
        self._action = Some(cx.spawn(async move |this, cx| {
            if let Some(quiet) = quiet {
                quiet.await;
            }
            let result = match git.await {
                Some((program, env)) => {
                    let reason = reason(purpose, &program.path, &env, &root);
                    let work =
                        Work::<_>::start(asker, &program.path.clone(), env, move |env, _| {
                            let (program, root) = (program.path.clone(), root.clone());
                            let mut git = Git { program, env, root };
                            git.env.journal = Some(noted.clone());
                            match &way {
                                Way::Usual => {}
                                Way::OtherLogin(refused) => git = git.forget_login(refused),
                                Way::Unsigned => git.env.unsigned = true,
                                Way::WithoutHooks => git.env.without_hooks = true,
                            }
                            match is_reported(&action) {
                                true => git.push_report(&action, &stop).map(Outcome::Pushed),
                                false => git
                                    .run_keeping(&action, &stop)
                                    .map(|kept| Outcome::Done(Box::new(kept))),
                            }
                        });
                    let result = ask_card::follow(work, &this, reason, |_, (), _| {}, cx);
                    result.await.map_err(Some)
                }
                None => Err(None),
            };
            let _ = this.update(cx, |view, cx| {
                view._action = None;
                view._slow = None;
                view.acting_slowly = false;
                view.large_file = None;
                view.hook = None;
                let left_out = view.left_out.take();
                let late_hook = view.late_hook.take();
                view.network = None;
                let gave_up = std::mem::take(&mut view.gave_up);
                let is_stopped = |failure: &GitFailure| {
                    let is_silent = failure.message.is_empty() && failure.problem.is_none();
                    gave_up && !failure.done || cancelled.load(Ordering::Relaxed) && is_silent
                };
                let end = match &result {
                    Ok(_) => ActionEnd::Done,
                    Err(Some(failure)) if is_stopped(failure) => ActionEnd::Stopped,
                    Err(Some(failure))
                        if matches!(failure.problem, Some(GitProblem::MergesAtStake(_))) =>
                    {
                        ActionEnd::Stopped
                    }
                    Err(_) => ActionEnd::Failed,
                };
                let journal = view.note_commands(action_name(&asked), end, false, journal.take());
                view.read_files_now(cx);
                if result.is_ok() && news.is_some() {
                    view.news = news;
                }
                if result.is_ok()
                    && matches!(asked, GitAction::Fetch { .. } | GitAction::Pull { .. })
                {
                    view.fetch_clock.resume();
                }
                if result.is_err() {
                    view.commit_push = None;
                    view.after_checkout = None;
                }
                if !asked.is_index_only() {
                    view.reload(cx);
                }
                match result {
                    Ok(outcome) => {
                        let sent = sent.map(|(title, text)| match after_commit {
                            Some(_) => (t!("commit.push.done").into_owned(), text),
                            None => (title, text),
                        });
                        let sent = sent.or_else(|| match &outcome {
                            Outcome::Pushed(report) => tag_push_message(&asked, report)
                                .or_else(|| view.remote_deleted(&asked, report)),
                            Outcome::Done(_) => None,
                        });
                        let stashed = match &outcome {
                            Outcome::Done(kept) => kept.stashed.clone(),
                            Outcome::Pushed(_) => None,
                        };
                        if let Outcome::Done(kept) = &outcome
                            && let Some(taking) = &mut view.working.taking
                        {
                            taking.same = kept.same;
                        }
                        if let (Outcome::Done(kept), GitAction::RenameStash { stash, .. }) =
                            (&outcome, &asked)
                        {
                            let new = kept.renamed.clone();
                            view.renamed_stash = new.map(|new| (stash.clone(), new));
                        }
                        if let Outcome::Done(kept) = &outcome
                            && let Some(patch) = &kept.patch
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(patch.clone()));
                        }
                        view.note_taken(&asked);
                        if let Outcome::Done(kept) = outcome {
                            view.keep_for_undo(&asked, *kept);
                        }
                        if let GitAction::Commit { message } | GitAction::Amend { message, .. } =
                            &asked
                        {
                            view.committed(message, cx);
                            view.own_commit = true;
                        }
                        let moved = matches!(asked, GitAction::MoveHead { .. });
                        match view.message_moves.take().filter(|_| moved) {
                            Some(MessageMove::ComesBack(text)) => view.give_message_back(&text, cx),
                            Some(MessageMove::Leaves(text)) => {
                                let typed = Draft::from_message(&text).message();
                                view.committed(&typed, cx)
                            }
                            None => {}
                        }
                        let ended = view.rebase_ended(&asked);
                        let force = ended && std::mem::take(&mut view.offer_force_push);
                        if matches!(asked, GitAction::Abort(OperationKind::Rebase)) {
                            view.offer_force_push = false;
                        }
                        if let Some(note) = after_commit {
                            view.close_commit_note(note, cx);
                        }
                        if let Some((title, text)) = view.redone_message() {
                            view.announce_undoable(title, text, cx);
                        } else if let Some((title, text)) = view.undone_message() {
                            view.keep_for_redo();
                            view.announce(title, text, cx);
                            if view.redo.is_some() {
                                view.offer_redo_on_last();
                            }
                        } else if let Some((title, text)) =
                            sent.or_else(|| view.done_message(&asked))
                        {
                            match view.ends_undoable(&asked) {
                                true => view.announce_undoable(title, text, cx),
                                false => view.announce(title, text, cx),
                            }
                            if let GitAction::RevertLines { path, .. } = &asked {
                                view.offer_changes_on_last(path.clone());
                            }
                            if let Some(stash) = stashed {
                                view.offer_pop_on_last(stash);
                            }
                            if let Some(commit) = squashed {
                                view.offer_delete_squashed(commit);
                            }
                            if force {
                                view.offer_force_push_on_last(cx);
                            }
                            if let GitAction::ResolveWhole { keep, delete, .. } = &asked {
                                let paths = [keep.as_slice(), delete].concat();
                                view.offer_unresolve_on_last(paths, false);
                            }
                        }
                        if matches!(asked, GitAction::DownloadLargeFile { .. }) {
                            view.load_diff(cx);
                        }
                        view.tell_conflict_saved(&asked, cx);
                        view.commit_made();
                        if let GitAction::AddWorktree { path, .. } = &asked
                            && view.open_added.as_ref() == Some(path)
                        {
                            view.open_added = None;
                            view.open_worktree(path, cx);
                        }
                        if let Some(problem) = left_out {
                            let title = match problem {
                                GitProblem::LargeFilesNotSent { .. } => t!("lfs.not_sent.title"),
                                _ => t!("lfs.incomplete"),
                            };
                            view.tell_left_out(title.into_owned(), problem, cx);
                        }
                        if let Some(hook) = late_hook {
                            view.tell_late_hook(&asked, hook, cx);
                        }
                        if let Some(next) = view.queue.pop_front() {
                            view.run_action(next, cx);
                        }
                    }
                    Err(Some(failure))
                        if cancelled.load(Ordering::Relaxed)
                            && failure.message.is_empty()
                            && failure.problem.is_none() => {}
                    // Nothing was changed: the message and the files are still there.
                    Err(Some(failure))
                        if gave_up
                            && !failure.done
                            && matches!(
                                asked,
                                GitAction::Commit { .. } | GitAction::Amend { .. }
                            ) => {}
                    Err(mut failure) => {
                        if view.ask_to_replace(&asked, failure.as_ref())
                            || view.ask_to_stash_first(&asked, failure.as_ref())
                            || view.ask_about_merges(&asked, failure.as_ref())
                        {
                            cx.notify();
                            return;
                        }
                        let (mut said, mut again) = (String::new(), None);
                        if let Some(failure) = &mut failure
                            && let Some(problem) = &failure.problem
                        {
                            let is_left_out =
                                matches!(problem, GitProblem::LargeFilesLeftOut { .. });
                            let is_unsigned = matches!(problem, GitProblem::CannotSign(_));
                            if matches!(problem, GitProblem::Hook(_)) {
                                again = view.way_again(&asked, problem);
                            }
                            if problem.server().is_some() || is_left_out || is_unsigned {
                                said = failure.said().to_owned();
                                again = view.way_again(&asked, problem);
                            }
                            failure.message = view.explain(problem);
                        } else if matches!(
                            asked,
                            GitAction::Fetch { remote: Some(_) } | GitAction::Deepen { .. }
                        ) {
                            again = Some(Again::Retry(asked.clone()));
                        }
                        view.queue.clear();
                        if view.undone.take().is_some() {
                            // What was to be undone still can be, once the way is clear.
                            view.last_action = view.undoing.take();
                        }
                        view.redo = view.redoing.take().or(view.redo.take());
                        view.message_moves = None;
                        view.keep_restorable(&asked);
                        let done = failure.as_ref().is_some_and(|failure| failure.done);
                        // The banner over the graph already says that conflicts are left.
                        let in_banner = done && asked.leaves_operation();
                        if !in_banner {
                            view.offer_force_push = false;
                        }
                        view.follow_head &= done;
                        if in_banner {
                            // The files to resolve, next to the banner that says what is left.
                            view.open_working_panel(cx);
                            return;
                        }
                        let hook = match failure.as_ref().map(|failure| &failure.problem) {
                            Some(Some(GitProblem::Hook(hook))) => Some(hook),
                            _ => None,
                        };
                        if let Some(hook) = hook
                            && hook.why == HookTrouble::Stopped
                            && !done
                        {
                            let (title, text) = stopped_message(hook, &asked);
                            view.announce(title, text, cx);
                            return;
                        }
                        let title = match after_commit {
                            _ if let Some(hook) = hook => match done {
                                true => late_title(hook, &asked),
                                false => refusal_title(hook, &asked),
                            },
                            Some(note) => {
                                view.close_commit_note(note, cx);
                                t!("commit.push.failed").into_owned()
                            }
                            None if view.is_not_back(failure.as_ref()) => {
                                t!("discard.not_back").into_owned()
                            }
                            None if done => done_title,
                            None => title,
                        };
                        let overwritten = t!("branch.failed.files").into_owned();
                        let files_text = if done { files_text } else { overwritten };
                        let pushed = match &asked {
                            GitAction::Push { branch, target } => {
                                Some((branch.clone(), target.clone()))
                            }
                            _ => None,
                        };
                        let failure = Failure {
                            pushed,
                            files_text,
                            failure,
                            said,
                            again,
                            details: false,
                            journal,
                        };
                        view.notify_failure(title, failure, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// How an action runs, when it runs again after a failure.
enum Way {
    Usual,
    /// Once git has forgotten its login for the repository at this address.
    OtherLogin(String),
    Unsigned,
    WithoutHooks,
}

impl Asks for RepoView {
    fn card(&mut self) -> &mut Option<Entity<AskCard>> {
        &mut self.ask
    }

    fn ask_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(RepoEvent::Asks);
        cx.notify();
    }

    fn large_file(&mut self, file: LargeFile, cx: &mut Context<Self>) {
        self.large_file = Some(file);
        cx.notify();
    }

    fn left_out(&mut self, problem: GitProblem) {
        self.left_out = Some(problem);
    }

    fn hook_runs(&mut self, hook: Option<RunningHook>, cx: &mut Context<Self>) {
        self.hook = hook;
        cx.notify();
    }

    fn hook_failed(&mut self, hook: Box<FailedHook>) {
        self.late_hook = Some(hook);
    }

    fn hooks_ran(&mut self, runs: Vec<HookRun>, cx: &mut Context<Self>) {
        self.remember_hooks(runs, cx);
    }

    /// An action without the network goes on without its answer: stopped, it could leave files
    /// half written.
    fn give_up(&mut self, _: &mut Context<Self>) {
        self.gave_up = true;
        self.stop_network();
    }
}

impl RepoView {
    /// What the answer to git is for.
    fn purpose(&self, action: &GitAction) -> String {
        let remotes = self.snapshot().map_or(&[][..], |s| &s.remotes);
        let only_remote = match remotes {
            [remote] => Some(&remote.name),
            _ => None,
        };
        match action {
            GitAction::Push { branch, target } | GitAction::ForcePush { branch, target, .. } => {
                t!("ask.for.push", branch = branch, remote = target.remote)
            }
            GitAction::PushTag { name, remote } => {
                t!("ask.for.push_tag", name = name, remote = remote)
            }
            GitAction::PushTags { remote } => t!("ask.for.push_tags", remote = remote),
            GitAction::DeleteRemoteBranch { name, remote, .. } => {
                t!("ask.for.delete_branch", name = name, remote = remote)
            }
            GitAction::RestoreRemoteBranch { name, remote, .. } => {
                t!("ask.for.push", branch = name, remote = remote)
            }
            GitAction::DeleteBranches { .. } => t!("ask.for.delete_branches"),
            GitAction::DeleteRemoteTag { name, remote } => {
                t!("ask.for.delete_tag", name = name, remote = remote)
            }
            GitAction::Fetch { remote } => match remote.as_ref().or(only_remote) {
                Some(remote) => t!("ask.for.fetch", remote = remote),
                None => t!("ask.for.fetch_all"),
            },
            GitAction::Deepen { remote, .. } => t!("ask.for.fetch", remote = remote),
            GitAction::Pull { branch, .. } => t!("ask.for.pull", branch = branch),
            GitAction::AddSubmodule { .. } | GitAction::UpdateSubmodules { .. } => {
                t!("ask.for.submodules")
            }
            GitAction::SendLargeFiles { .. } => t!("ask.for.send_large_files"),
            GitAction::PullLargeFiles | GitAction::DownloadLargeFile { .. } => {
                t!("ask.for.large_files")
            }
            GitAction::Commit { .. } | GitAction::Amend { .. } => t!("ask.for.commit"),
            _ => t!("ask.for.action"),
        }
        .into_owned()
    }

    /// Whether the address of the repository at `address` holds its password: git never asks then.
    fn is_login_written(&self, address: &str) -> bool {
        let remotes = self.snapshot().map_or(&[][..], |s| &s.remotes);
        let mut written = remotes
            .iter()
            .flat_map(|remote| remote.addresses.iter().chain(&remote.push_addresses));
        written.any(|written| has_password(written) && safe_to_copy(written) == address)
    }

    pub(super) fn explain(&self, problem: &GitProblem) -> String {
        let text = explain_git_problem(problem);
        match problem.refusing_server() {
            Some(server) if self.is_login_written(&server.address) => {
                format!("{text} {}", t!("server.login_in_address"))
            }
            _ => text,
        }
    }

    fn is_not_back(&self, failure: Option<&GitFailure>) -> bool {
        let problem = failure.and_then(|failure| failure.problem.as_ref());
        matches!(problem, Some(GitProblem::DiscardedSince(_)))
    }

    /// How to do again an action that a server refused, or could not hear.
    fn way_again(&self, action: &GitAction, problem: &GitProblem) -> Option<Again> {
        if let GitProblem::Unreachable(_)
        | GitProblem::KeyChanged(_)
        | GitProblem::LargeFilesLeftOut { .. } = problem
        {
            return Some(Again::Retry(action.clone()));
        }
        if let GitProblem::Hook(hook) = problem {
            return action.despite(&hook.name).map(Again::WithoutHooks);
        }
        if let GitProblem::CannotSign(_) = problem {
            let unsigned = || Again::Unsigned(action.clone());
            return action.can_go_unsigned().then(unsigned);
        }
        if let GitProblem::KeyRefused { .. } = problem {
            return Some(Again::Keys);
        }
        let address = &problem.refusing_server()?.address;
        let can_change = !address.is_empty() && !self.is_login_written(address);
        can_change.then(|| Again::OtherLogin(action.clone(), address.clone()))
    }
}

/// The open question, over everything else.
pub(super) fn render_prompt(
    view: &RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    let prompt = view.prompt.as_ref()?;
    // A confirmation takes the keyboard when it is first shown.
    let needs_keyboard = matches!(
        prompt,
        Prompt::Confirm(_)
            | Prompt::Reset(_)
            | Prompt::Move(_)
            | Prompt::BeforeRebase(_)
            | Prompt::Merges(_)
            | Prompt::Destination(_)
            | Prompt::Track(_)
            | Prompt::Export(_)
            | Prompt::Apply(_)
            | Prompt::Discarded(_)
            | Prompt::HookOutput(_)
            | Prompt::Folders(_)
            | Prompt::Unsaved(_)
            | Prompt::Running(_)
            | Prompt::FetchPaused
            | Prompt::CommitGraph
    ) || matches!(prompt, Prompt::Finish(prompt) if !prompt.is_typed());
    if needs_keyboard && !view.is_asking() && !view.prompt_focus.is_focused(window) {
        view.prompt_focus.focus(window, cx);
    }
    let width = match prompt {
        Prompt::Confirm(confirm) if confirm.other.is_some() => WIDE_CARD,
        Prompt::Name(prompt) if prompt.landing().is_some_and(Landing::has_branches) => WIDEST_CARD,
        Prompt::Name(prompt) if prompt.twins().is_some() || prompt.landing().is_some() => WIDE_CARD,
        Prompt::Discarded(_)
        | Prompt::HookOutput(_)
        | Prompt::Finish(_)
        | Prompt::Unsaved(_)
        | Prompt::BeforeRebase(_)
        | Prompt::Merges(_) => WIDE_CARD,
        _ => CARD_WIDTH,
    };
    let theme = cx.theme();
    let card = div()
        .id("prompt")
        .test_support()
        .track_focus(&view.prompt_focus)
        .w(zoomed(width))
        .max_h_full()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .rounded(zoomed(skin(cx).card_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_sm()
        .on_key_down(
            cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                let typed = matches!(
                    view.prompt,
                    Some(
                        Prompt::Name(_)
                            | Prompt::Tag(_)
                            | Prompt::Worktree(_)
                            | Prompt::LockWorktree(_)
                            | Prompt::Submodule(_)
                            | Prompt::Remote(_)
                            | Prompt::PushTo(_)
                            | Prompt::Upstream(_)
                            | Prompt::Flow(_)
                            | Prompt::StartFlow(_)
                            | Prompt::Template(_)
                    )
                );
                let typed = typed
                    || matches!(&view.prompt, Some(Prompt::Patterns(prompt)) if prompt.is_typed())
                    || matches!(&view.prompt, Some(Prompt::Finish(prompt)) if prompt.is_typed());
                let erases = match &view.prompt {
                    Some(Prompt::Reset(prompt)) => prompt.erases(),
                    Some(Prompt::Folders(prompt)) => prompt.erases(),
                    _ => false,
                };
                if event.keystroke.key == "enter" && !typed && !erases {
                    view.confirm_prompt(window, cx);
                }
            }),
        );
    let card = match prompt {
        Prompt::Name(prompt) => name_card(view, prompt, card, cx).into_any_element(),
        Prompt::Tag(prompt) => tag_card(view, prompt, card, cx).into_any_element(),
        Prompt::Worktree(prompt) => worktree_card(view, prompt, card, cx).into_any_element(),
        Prompt::Submodule(prompt) => submodule_card(view, prompt, card, cx).into_any_element(),
        Prompt::Remote(prompt) => remote_card(view, prompt, card, cx).into_any_element(),
        Prompt::Reset(prompt) => reset_card(view, prompt, card, cx).into_any_element(),
        Prompt::Merges(prompt) => merges_card(view, prompt, card, cx),
        Prompt::Destination(prompt) => destination_card(view, prompt, card, cx).into_any_element(),
        Prompt::PushTo(prompt) => push_to_card(view, prompt, card, cx).into_any_element(),
        Prompt::Upstream(prompt) => upstream_card(view, prompt, card, cx).into_any_element(),
        Prompt::Flow(prompt) => flow_card(view, prompt, card, cx).into_any_element(),
        Prompt::StartFlow(prompt) => start_card(view, prompt, card, cx).into_any_element(),
        Prompt::Finish(prompt) => finish_card(view, prompt, card, cx),
        Prompt::Move(prompt) => move_card(prompt, card, cx),
        Prompt::BeforeRebase(prompt) => before_rebase_card(prompt, card, cx),
        Prompt::Track(prompt) => track_card(view, prompt, card, cx).into_any_element(),
        Prompt::Discarded(prompt) => {
            discarding::discarded_card(prompt, card, cx).into_any_element()
        }
        Prompt::Template(prompt) => template_card(prompt, view.path(), card, cx).into_any_element(),
        Prompt::Export(prompt) => export_card(view, prompt, card, cx).into_any_element(),
        Prompt::Apply(prompt) => apply_card(view, prompt, card, cx),
        Prompt::DeleteBranches(prompt) => {
            branch_picks::card(view, prompt, card, cx).into_any_element()
        }
        Prompt::LockWorktree(prompt) => {
            worktree_prompts::lock_card(prompt, card, cx).into_any_element()
        }
        Prompt::RemoveWorktree(prompt) => {
            worktree_prompts::remove_card(view, prompt, card, cx).into_any_element()
        }
        Prompt::Folders(prompt) => folders_card(view, prompt, card, cx).into_any_element(),
        Prompt::Unsaved(prompt) => unsaved_card(prompt, card, cx).into_any_element(),
        Prompt::Running(_) => running_card(card, cx).into_any_element(),
        Prompt::FetchPaused => auto_fetch::paused_card(view, card, cx),
        Prompt::CommitGraph => commit_graph::card(view, card, cx),
        Prompt::HookOutput(output) => hook_cards::output_card(output, card, cx),
        Prompt::Patterns(prompt) => patterns_card(view, prompt, card, cx).into_any_element(),
        Prompt::Confirm(confirm) => card
            .child(title(confirm.title.clone()))
            .child(
                div()
                    .id("prompt-text")
                    .test_support()
                    .aria_label(confirm.text.clone())
                    .child(confirm.text.clone()),
            )
            .when_some(confirm.warning.clone(), |card, warning| {
                card.child(
                    div()
                        .id("prompt-warning")
                        .test_support()
                        .aria_label(warning.clone())
                        .text_color(cx.theme().danger)
                        .child(warning),
                )
            })
            .when(!confirm.lines.is_empty(), |card| {
                card.child(
                    div()
                        .id("prompt-list")
                        .test_support()
                        .aria_label(confirm.lines.join("\n"))
                        .max_h(zoomed(180.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(zoomed(skin(cx).row_radius))
                        .bg(cx.theme().muted)
                        .font_family(code_font(cx))
                        .text_xs()
                        .children(confirm.lines.clone()),
                )
            })
            .child(buttons(
                [button(
                    "prompt-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |view, _, cx| view.close_prompt(cx),
                )]
                .into_iter()
                .chain(confirm.other.as_ref().map(|(text, actions)| {
                    button(
                        "prompt-other",
                        text.clone(),
                        match actions.first() {
                            Some(GitAction::TakeVersion { .. }) => Look::Danger,
                            _ => Look::Plain,
                        },
                        cx,
                        |view, window, cx| view.confirm_other(window, cx),
                    )
                }))
                .chain([button(
                    "prompt-confirm",
                    confirm.button.clone(),
                    match confirm.actions.first() {
                        Some(
                            GitAction::Push { .. }
                            | GitAction::Detach { .. }
                            | GitAction::StashPush { .. }
                            | GitAction::MoveHead { .. }
                            | GitAction::CherryPick { .. }
                            | GitAction::Revert { .. },
                        ) => Look::Main,
                        _ => Look::Danger,
                    },
                    cx,
                    |view, window, cx| view.confirm_prompt(window, cx),
                )]),
            ))
            .into_any_element(),
    };
    let question = std::mem::discriminant(prompt);
    Some(movable("prompt-backdrop", question, card, window, cx).into_any_element())
}

/// A card over the whole window, that its title moves.
pub(super) fn dialog(
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let theme = cx.theme();
    let card = div()
        .id("dialog")
        .test_support()
        .w(zoomed(CARD_WIDTH))
        .max_h_full()
        .p_4()
        .rounded(zoomed(skin(cx).card_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_sm()
        .child(content);
    movable("dialog-backdrop", (), card, window, cx)
}

/// Color over what a window hides.
pub(super) fn backdrop(cx: &App) -> gpui_kit::Hsla {
    gpui_kit::black().opacity(if cx.theme().is_dark() { 0.5 } else { 0.25 })
}

/// The title of a card, which moves it.
pub(super) fn title(text: impl Into<SharedString>) -> impl IntoElement {
    handle("prompt-handle", fixed_title(text))
}

/// The title of a card that stays where it is.
pub(super) fn fixed_title(text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id("prompt-title")
        .test_support()
        .aria_label(text.clone())
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(text)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Look {
    Plain,
    Main,
    Danger,
    /// Cannot be used yet.
    Off,
}

pub(super) fn button<V: 'static>(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    look: Look,
    cx: &Context<V>,
    action: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> AnyElement {
    button_with(None, id, text, look, cx, action)
}

/// The same, with a sign before its text.
pub(super) fn button_with<V: 'static>(
    sign: Option<Sign>,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    look: Look,
    cx: &Context<V>,
    action: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let hover = theme.accent;
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .px_3()
        .py_1()
        .rounded(zoomed(skin(cx).button_radius))
        .map(|button| match look {
            Look::Plain => button
                .cursor_pointer()
                .bg(theme.muted)
                .hover(move |d| d.bg(hover)),
            Look::Main => button
                .cursor_pointer()
                .bg(theme.primary)
                .text_color(theme.primary_foreground),
            Look::Danger => button
                .cursor_pointer()
                .bg(theme.danger)
                // The theme gives danger buttons a text of nearly the same red.
                .text_color(theme.background),
            Look::Off => button.bg(theme.muted).text_color(theme.muted_foreground),
        })
        .when(look != Look::Off, |button| {
            // The second click of a double click is not a second press.
            button.on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1 {
                    action(view, window, cx)
                }
            }))
        })
        .when(sign.is_some(), |button| {
            button.flex().items_center().gap_1()
        })
        .children(sign)
        .child(div().min_w_0().truncate().child(text))
        .into_any_element()
}

pub(super) fn buttons(buttons: impl IntoIterator<Item = AnyElement>) -> impl IntoElement {
    let row = div().pt_1().flex().flex_wrap().justify_end().gap_2();
    row.children(buttons)
}

fn name_card(
    view: &RepoView,
    prompt: &NamePrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let name = prompt.input.read(cx).value().trim().to_owned();
    let error = view.name_error(&name, &prompt.purpose);
    let ready = view.prompted_action(cx).is_some();
    let (heading, confirm) = match &prompt.purpose {
        Purpose::Create {
            asked: Asked::Twins(twins),
            ..
        } => (
            t!("branch.twin.title", name = twins.here.name),
            t!("branch.twin.create"),
        ),
        Purpose::Create {
            at,
            asked: Asked::Commit(_),
            ..
        } => (
            t!("reflog.checkout_title", sha = at.short()),
            t!("branch.twin.create"),
        ),
        Purpose::Create { at, .. } => (
            t!("branch.create.title", sha = at.short()),
            t!("branch.create.confirm"),
        ),
        Purpose::Rename { from } => (
            t!("branch.rename.title", name = from),
            t!("branch.rename.confirm"),
        ),
        Purpose::RenameStash { .. } => (t!("stash.rename.title"), t!("branch.rename.confirm")),
        Purpose::Stash(files) if files.names.is_empty() => {
            (t!("stash.push.title"), t!("stash.push.confirm"))
        }
        Purpose::Stash(files) => {
            let label = files_label(files.names.len());
            (
                t!("stash.files.title", files = label),
                t!("stash.files.confirm", files = label),
            )
        }
        Purpose::Merge { name, .. } => (
            t!("merge.title", name = name, head = view.head_name()),
            t!("merge.confirm"),
        ),
    };
    let danger = cx.theme().danger;
    let twins = prompt.twins();
    let landing = prompt.landing();
    let has_name = !name.is_empty();
    card.child(title(heading))
        .children(twins.map(twins_text))
        .children(landing.map(|landing| landing_text(view, landing, cx)))
        .children(landing.and_then(|landing| landing_choice(landing, cx)))
        .child(match prompt.squash() {
            Some(squash) => squash.fields().into_any_element(),
            None => Input::new(&prompt.input)
                .id("branch-name")
                .context_menu(edit_menu)
                .into_any_element(),
        })
        .children(error.map(|error| {
            div()
                .id("branch-name-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .when(
            matches!(prompt.purpose, Purpose::RenameStash { .. }),
            |card| {
                let muted = cx.theme().muted_foreground;
                card.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("stash.rename.text")),
                )
            },
        )
        .when_some(stashed_files(prompt, cx), |card, files| card.child(files))
        .when_some(switch_choice(prompt, cx), |card, choice| card.child(choice))
        .when_some(merge_choice(prompt, cx), |card, choice| card.child(choice))
        .child(buttons(
            [button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            )]
            .into_iter()
            .chain(twins.map_or(Vec::new(), |twins| twins_buttons(view, twins, ready, cx)))
            .chain(landing.and_then(|landing| look_button(view, landing, cx)))
            .chain([button(
                "prompt-confirm",
                confirm,
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            )])
            .chain(landing.and_then(|landing| branch_button(view, landing, has_name, cx))),
        ))
}

/// The files a stash takes, and what becomes of the others.
fn stashed_files(prompt: &NamePrompt, cx: &Context<RepoView>) -> Option<impl IntoElement> {
    let Purpose::Stash(files) = &prompt.purpose else {
        return None;
    };
    if files.names.is_empty() {
        return None;
    }
    let notes = files.notes();
    let list = div()
        .id("prompt-list")
        .test_support()
        .aria_label(files.names.join("\n"))
        .max_h(zoomed(180.))
        .overflow_y_scroll()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().muted)
        .font_family(code_font(cx))
        .text_xs()
        .children(files.names.clone());
    let notes = div()
        .id("prompt-text")
        .test_support()
        .aria_label(notes.join("\n"))
        .flex()
        .flex_col()
        .gap_1()
        .text_color(cx.theme().muted_foreground)
        .children(notes);
    Some(div().flex().flex_col().gap_3().child(list).child(notes))
}

/// How many commits come, then how to join them.
fn merge_choice(prompt: &NamePrompt, cx: &mut Context<RepoView>) -> Option<impl IntoElement> {
    let Purpose::Merge { count, mode, .. } = prompt.purpose else {
        return None;
    };
    let brought = match count {
        1 => t!("merge.count.one", count = count),
        _ => t!("merge.count.other", count = count),
    };
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().list_hover;
    let choices = MergeMode::ALL.into_iter().map(|choice| {
        let (label, hint) = match choice {
            MergeMode::Auto => (t!("merge.mode.auto"), t!("merge.mode.auto_hint")),
            MergeMode::NoFastForward => (t!("merge.mode.no_ff"), t!("merge.mode.no_ff_hint")),
            MergeMode::FastForwardOnly => (t!("merge.mode.ff_only"), t!("merge.mode.ff_only_hint")),
            MergeMode::Squash => (t!("merge.mode.squash"), t!("merge.mode.squash_hint")),
        };
        let mark = Mark::choice(choice == mode);
        div()
            .id(("merge-mode", choice as usize))
            .test_support()
            .aria_label(format!("{mark} {label}"))
            .flex()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(zoomed(skin(cx).row_radius))
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .on_click(cx.listener(move |view, _, window, cx| {
                if let Some(Prompt::Name(prompt)) = &mut view.prompt
                    && let Purpose::Merge { mode, .. } = &mut prompt.purpose
                {
                    *mode = choice;
                    prompt.focus(window, cx);
                    view.keep_merge_mode(choice, cx);
                    cx.notify();
                }
            }))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(label.into_owned())
                    .child(div().text_xs().text_color(muted).child(hint.into_owned())),
            )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id("merge-count")
                    .test_support()
                    .aria_label(brought.clone())
                    .text_color(muted)
                    .child(brought.into_owned()),
            )
            .children(choices),
    )
}

/// Whether to check out the new branch at once.
fn switch_choice(prompt: &NamePrompt, cx: &mut Context<RepoView>) -> Option<impl IntoElement> {
    // The checkout of a commit is what is asked: there is nothing to choose.
    let Purpose::Create { switch, .. } = prompt.purpose else {
        return None;
    };
    if prompt.landing().is_some() {
        return None;
    }
    let mark = Mark::tick(switch);
    let text = t!("branch.create.switch");
    Some(
        div()
            .id("branch-switch")
            .test_support()
            .aria_label(format!("{mark} {text}"))
            .flex()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(Prompt::Name(prompt)) = &mut view.prompt
                    && let Purpose::Create { switch, .. } = &mut prompt.purpose
                {
                    *switch = !*switch;
                    cx.notify();
                }
            }))
            .child(mark)
            .child(text),
    )
}
