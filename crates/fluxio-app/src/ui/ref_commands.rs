//! What can be asked about a branch or a tag, from its menu or from the command palette.

use fluxio_core::{GitRef, Head, RefKind};
use fluxio_git::actions::GitAction;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{App, ClipboardItem, Context, WeakEntity, Window};
use rust_i18n::t;

use super::commands::{Command, CommandId, RepoCommand, command_item, names};
use super::file_commands::FileAction;
use super::finish_prompt::finish_command;
use super::picking::{Pick, PickEntry, pick_menu};
use super::repo_view::RepoView;
use super::toolbar::counts_of;

/// Something done with one branch or tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefAction {
    /// Selects its commit in the graph.
    Reveal,
    Checkout,
    /// Opens the worktree that has the branch.
    GoToWorktree,
    NewBranch,
    NewTag,
    NewWorktree,
    Rename,
    Delete,
    /// Deletes a branch on its remote.
    DeleteOnRemote,
    PushBranch,
    /// Sends a branch where the user says.
    PushTo,
    /// Chooses the remote branch it follows.
    SetUpstream,
    /// Sends a tag to this remote.
    Push(String),
    Hide,
    Show,
    ShowOnly,
    /// Keeps the branch in the first column of the graph.
    Pin,
    Unpin,
    Compare,
    CompareWithNow,
    Reflog,
    /// Puts the current branch back before one of its rebases.
    BeforeRebase,
    CopyName,
    /// Finishes a branch of GitFlow.
    Finish,
}

/// An action that asks for a branch first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchChoice {
    Checkout,
    Merge,
    Rebase,
}

impl BranchChoice {
    pub const ALL: [BranchChoice; 3] = [
        BranchChoice::Checkout,
        BranchChoice::Merge,
        BranchChoice::Rebase,
    ];

    pub(super) fn name(self, head: &str, language: &str) -> String {
        match self {
            BranchChoice::Checkout => t!("palette.ask.checkout", locale = language),
            BranchChoice::Merge => t!("palette.ask.merge", locale = language, head = head),
            BranchChoice::Rebase => t!("palette.ask.rebase", locale = language, head = head),
        }
        .into_owned()
    }
}

/// Whether a ref is a branch the user can act on: not a stash, nor the HEAD of a remote.
pub(super) fn is_branch(git_ref: &GitRef) -> bool {
    match git_ref.kind {
        RefKind::LocalBranch => true,
        RefKind::RemoteBranch { .. } => !git_ref.name.ends_with("/HEAD"),
        _ => false,
    }
}

impl RefAction {
    pub(super) fn name(&self, git_ref: &GitRef, language: &str) -> String {
        let name = git_ref.name.as_str();
        let is_tag = git_ref.kind == RefKind::Tag;
        match self {
            RefAction::Reveal => return name.to_owned(),
            RefAction::Checkout if is_tag => {
                t!("tag.checkout.menu", locale = language, name = name)
            }
            RefAction::Checkout => t!("refs_menu.switch", locale = language),
            // Named after the folder: `ref_command` knows it.
            RefAction::GoToWorktree => t!("worktree.go_to", locale = language, name = name),
            RefAction::NewBranch => t!("branch.create.menu", locale = language),
            RefAction::NewTag => t!("tag.create.menu", locale = language),
            RefAction::NewWorktree => {
                t!(
                    "worktree.create.menu_branch",
                    locale = language,
                    name = name
                )
            }
            RefAction::Rename => t!("refs_menu.rename", locale = language),
            RefAction::Delete if is_tag => t!("tag.delete.menu", locale = language, name = name),
            RefAction::Delete => t!("refs_menu.delete", locale = language),
            RefAction::DeleteOnRemote => {
                let remote = match &git_ref.kind {
                    RefKind::RemoteBranch { remote } => remote.as_str(),
                    _ => "",
                };
                t!("branch.remote.menu", locale = language, remote = remote)
            }
            RefAction::PushBranch => t!("push.button", locale = language),
            RefAction::PushTo => t!("push.to.menu", locale = language),
            // With the followed branch: `ref_command` knows it.
            RefAction::SetUpstream => t!("upstream.menu", locale = language),
            RefAction::Push(remote) => {
                t!(
                    "tag.push.menu",
                    locale = language,
                    name = name,
                    remote = remote
                )
            }
            RefAction::Hide => t!("refs_menu.hide", locale = language),
            RefAction::Show => t!("refs_menu.show", locale = language),
            RefAction::ShowOnly => t!("refs_menu.show_only", locale = language),
            RefAction::Pin => t!("refs_menu.pin", locale = language),
            RefAction::Unpin => t!("refs_menu.unpin", locale = language),
            RefAction::Compare => t!("refs_menu.compare_with_head", locale = language),
            RefAction::CompareWithNow => t!("compare.with_now", locale = language),
            RefAction::Reflog => t!("reflog.menu_branch", locale = language, name = name),
            RefAction::BeforeRebase => t!("before_rebase.menu", locale = language),
            RefAction::CopyName => t!("tag.copy_name", locale = language),
            // With the kind of branch: `ref_command` knows it.
            RefAction::Finish => t!("flow.finish.button", locale = language),
        }
        .into_owned()
    }

    /// Whether git runs at once, or as soon as a question is answered for a tag.
    pub(super) fn runs_git(&self, git_ref: &GitRef) -> bool {
        match self {
            RefAction::Checkout | RefAction::Push(_) | RefAction::PushBranch => true,
            RefAction::Delete => git_ref.kind == RefKind::Tag,
            _ => false,
        }
    }
}

impl RepoView {
    pub fn ref_command(&self, git_ref: &GitRef, action: RefAction) -> Command {
        let folder = self.busy_worktree(git_ref);
        let folder = folder.as_ref().and_then(|path| path.file_name());
        let goes = action == RefAction::GoToWorktree;
        let mut command = self.command(RepoCommand::Ref(git_ref.clone(), action.clone()));
        if let Some(folder) = folder.filter(|_| goes) {
            let folder = folder.to_string_lossy();
            let name = |language: &str| {
                t!("worktree.go_to", locale = language, name = folder).into_owned()
            };
            (command.label, command.other_name) = names(name);
        }
        if let Some((kind, name)) = self.flow_part(git_ref)
            && action == RefAction::Finish
        {
            (command.label, command.other_name) =
                names(|language: &str| finish_command(kind, &name, language));
        }
        if action == RefAction::PushBranch {
            let state = self.snapshot().and_then(|s| s.branch_state(&git_ref.name));
            let ahead = state.map_or(0, |state| state.ahead);
            let name = |language: &str| counts_of(t!("push.button", locale = language), "↑", ahead);
            (command.label, command.other_name) = names(name);
        }
        let followed = self.followed_name(&git_ref.name);
        if let Some(followed) = followed.filter(|_| action == RefAction::SetUpstream) {
            let name = |language: &str| {
                t!("upstream.menu_with", locale = language, name = followed).into_owned()
            };
            (command.label, command.other_name) = names(name);
        }
        command
    }

    /// The commands of the menu of a branch or a tag, in groups.
    pub fn ref_commands(&self, git_ref: &GitRef) -> Vec<Vec<Command>> {
        let mut groups = match git_ref.kind {
            RefKind::Tag => self.tag_commands(git_ref),
            _ => self.branch_commands(git_ref),
        };
        let hidden = self.snapshot().is_some_and(|s| s.is_hidden(&git_ref.name));
        let hide = match hidden {
            true => RefAction::Show,
            false => RefAction::Hide,
        };
        let mut last = vec![RefAction::Compare, RefAction::CompareWithNow];
        if matches!(
            git_ref.kind,
            RefKind::LocalBranch | RefKind::RemoteBranch { .. }
        ) {
            last.push(RefAction::Reflog);
        }
        if git_ref.kind == RefKind::LocalBranch && self.is_current_ref(git_ref) {
            last.push(RefAction::BeforeRebase);
        }
        let pin = is_branch(git_ref).then(|| match self.is_pinned(git_ref) {
            true => RefAction::Unpin,
            false => RefAction::Pin,
        });
        let shown = pin.into_iter().chain([hide, RefAction::ShowOnly]);
        groups.push(self.all_of(git_ref, shown));
        groups.push(self.all_of(git_ref, last));
        groups
    }

    fn all_of(
        &self,
        git_ref: &GitRef,
        actions: impl IntoIterator<Item = RefAction>,
    ) -> Vec<Command> {
        let actions = actions.into_iter();
        actions.map(|a| self.ref_command(git_ref, a)).collect()
    }

    fn branch_commands(&self, git_ref: &GitRef) -> Vec<Vec<Command>> {
        let mut actions = vec![
            self.main_ref_action(git_ref),
            RefAction::NewBranch,
            RefAction::NewTag,
        ];
        if self.worktree_source(git_ref).is_some() {
            actions.push(RefAction::NewWorktree);
        }
        let mut groups = vec![self.all_of(git_ref, actions)];
        if self.flow_part(git_ref).is_some() {
            groups.push(self.all_of(git_ref, [RefAction::Finish]));
        }
        if git_ref.kind == RefKind::LocalBranch {
            groups.push(self.all_of(
                git_ref,
                [
                    RefAction::PushBranch,
                    RefAction::PushTo,
                    RefAction::SetUpstream,
                ],
            ));
            groups.push(self.all_of(git_ref, [RefAction::Rename, RefAction::Delete]));
        } else {
            groups.push(self.all_of(git_ref, [RefAction::DeleteOnRemote]));
        }
        if !self.is_current_ref(git_ref) {
            let merge = self.merge_entry(&git_ref.target, Some(git_ref.name.clone()));
            let picks = [merge].into_iter().chain(self.rebase_onto_entries(git_ref));
            groups.push(picks.map(|entry| self.pick_command(entry)).collect());
        }
        groups
    }

    /// The commands about a tag itself: checkout, a branch on it, push, delete and copy.
    pub(super) fn tag_commands(&self, git_ref: &GitRef) -> Vec<Vec<Command>> {
        let push = self.remotes().into_iter().map(RefAction::Push);
        vec![
            self.all_of(git_ref, [RefAction::Checkout, RefAction::NewBranch]),
            self.all_of(git_ref, push),
            self.all_of(git_ref, [RefAction::Delete]),
            self.all_of(git_ref, [RefAction::CopyName]),
        ]
    }

    /// What a double click does: git refuses a branch another worktree has, which is shown instead.
    pub fn main_ref_action(&self, git_ref: &GitRef) -> RefAction {
        match self.busy_worktree(git_ref) {
            Some(_) => RefAction::GoToWorktree,
            None => RefAction::Checkout,
        }
    }

    pub(super) fn is_current_ref(&self, git_ref: &GitRef) -> bool {
        let head = self.snapshot().map(|s| &s.head);
        git_ref.kind == RefKind::LocalBranch
            && matches!(head, Some(Head::Branch { name, .. }) if *name == git_ref.name)
    }

    /// Why nothing can be done with this ref; a git already at work is told apart.
    pub(super) fn ref_reason(&self, git_ref: &GitRef, action: &RefAction) -> Option<String> {
        let current = || {
            let current = self.is_current_ref(git_ref);
            current.then(|| t!("palette.why.current").into_owned())
        };
        let elsewhere = || {
            let elsewhere = self.busy_worktree(git_ref).is_some();
            elsewhere.then(|| t!("palette.why.other_worktree").into_owned())
        };
        match action {
            RefAction::Reveal => self.plan_reason(),
            RefAction::Checkout if git_ref.kind != RefKind::Tag => current(),
            RefAction::Rename => elsewhere(),
            RefAction::Finish => self.finish_reason(),
            RefAction::PushBranch | RefAction::PushTo => {
                let none = self.remotes().is_empty();
                none.then(|| t!("palette.why.no_remote").into_owned())
            }
            RefAction::SetUpstream => {
                let none = !self.can_change_upstream(&git_ref.name);
                none.then(|| t!("palette.why.no_remote_branch").into_owned())
            }
            RefAction::DeleteOnRemote => {
                let is_default = self.is_default_on_remote(git_ref);
                is_default.then(|| t!("palette.why.default_branch").into_owned())
            }
            RefAction::Delete if git_ref.kind != RefKind::Tag => current().or_else(elsewhere),
            _ => None,
        }
    }

    pub(super) fn run_ref_action(
        &mut self,
        git_ref: &GitRef,
        action: &RefAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, at) = (git_ref.name.as_str(), git_ref.target.clone());
        let is_tag = git_ref.kind == RefKind::Tag;
        match action {
            RefAction::Reveal => self.bring_ref(git_ref, window, cx),
            RefAction::Checkout if is_tag => self.ask_checkout_tag(name, at, window, cx),
            // The worktree opens instead of a branch it has.
            RefAction::Checkout | RefAction::GoToWorktree => self.open_branch(git_ref, window, cx),
            RefAction::NewBranch => self.ask_new_branch(at, window, cx),
            RefAction::NewTag => self.ask_new_tag(at, window, cx),
            RefAction::NewWorktree => {
                if let Some(source) = self.worktree_source(git_ref) {
                    self.ask_new_worktree(source, window, cx);
                }
            }
            RefAction::Rename => self.ask_rename(name, window, cx),
            RefAction::Finish => self.ask_finish_flow(name, window, cx),
            RefAction::Delete if is_tag => self.ask_delete_tag(name, window, cx),
            RefAction::Delete => self.ask_delete(name, window, cx),
            RefAction::DeleteOnRemote => self.ask_delete_on_remote(git_ref, window, cx),
            RefAction::PushBranch => self.push_branch(name, cx),
            RefAction::PushTo => self.ask_push_to(name, window, cx),
            RefAction::SetUpstream => self.ask_upstream(name, window, cx),
            RefAction::Push(remote) => {
                let push = GitAction::PushTag {
                    name: name.to_owned(),
                    remote: remote.clone(),
                };
                self.run_action(push, cx);
            }
            RefAction::Hide => self.hide_ref(name, cx),
            RefAction::Show => self.show_ref(name, cx),
            RefAction::ShowOnly => self.show_only_ref(name, cx),
            RefAction::Pin => self.pin(Some(git_ref.full_name.clone()), cx),
            RefAction::Unpin => self.pin(None, cx),
            RefAction::Compare => self.compare_with_head(&git_ref.full_name, cx),
            RefAction::CompareWithNow => {
                self.compare_with_now(git_ref.target.clone(), git_ref.name.clone(), cx)
            }
            RefAction::Reflog => self.open_reflog(name, window, cx),
            RefAction::BeforeRebase => self.ask_before_rebase(None, window, cx),
            RefAction::CopyName => {
                cx.write_to_clipboard(ClipboardItem::new_string(name.to_owned()));
            }
        }
    }

    /// Shows a ref in the graph from anywhere: hidden, or behind an open file.
    fn bring_ref(&mut self, git_ref: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        if !self.free_graph(cx) {
            return;
        }
        if self.snapshot().is_some_and(|s| s.is_hidden(&git_ref.name)) {
            self.show_ref(&git_ref.name, cx);
        }
        self.reveal_ref(git_ref, window, cx);
    }

    /// Every branch and tag, to be shown in the graph; what sets it apart is its note.
    pub fn reveal_commands(&self) -> Vec<Command> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let refs = snapshot.refs.iter();
        let refs = refs.filter(|r| is_branch(r) || r.kind == RefKind::Tag);
        refs.map(|r| Command {
            note: Some(self.ref_note(r)),
            ..self.command(RepoCommand::Ref(r.clone(), RefAction::Reveal))
        })
        .collect()
    }

    fn ref_note(&self, git_ref: &GitRef) -> String {
        let hidden = self.snapshot().is_some_and(|s| s.is_hidden(&git_ref.name));
        let note = match git_ref.kind {
            _ if self.is_current_ref(git_ref) => t!("palette.ref.current"),
            _ if hidden => t!("palette.ref.hidden"),
            RefKind::LocalBranch => t!("palette.ref.local"),
            RefKind::RemoteBranch { .. } => t!("palette.ref.remote"),
            _ => t!("palette.ref.tag"),
        };
        note.into_owned()
    }

    /// Why no branch at all can be chosen for this.
    pub(super) fn choice_reason(&self, choice: BranchChoice) -> Option<String> {
        let snapshot = self.snapshot()?;
        let reason = match (choice, &snapshot.head) {
            (BranchChoice::Checkout, _) => return None,
            _ if snapshot.operation.is_some() => t!("pick.busy"),
            (_, Head::Unborn { .. }) => t!("pick.no_commit"),
            (BranchChoice::Rebase, Head::Detached { .. }) => t!("rebase.detached"),
            (BranchChoice::Rebase, _) => return self.plan_reason(),
            _ => return None,
        };
        Some(reason.into_owned())
    }

    /// The branches to choose from; each does the action with itself.
    pub fn branch_choices(&self, choice: BranchChoice) -> Vec<Command> {
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let head = self.head_name();
        // Read once: every branch is looked for in it.
        let history = snapshot.head.target().map(|id| snapshot.history_of(id));
        let refs = snapshot.refs.iter().filter(|r| is_branch(r));
        let command = |r: &GitRef| {
            let has = history.as_ref().is_some_and(|h| h.contains(&r.target));
            let (pick, reason) = match choice {
                BranchChoice::Checkout => {
                    let action = self.main_ref_action(r);
                    let command = self.command(RepoCommand::Ref(r.clone(), action));
                    return Command {
                        label: r.name.clone(),
                        other_name: r.name.clone(),
                        ..command
                    };
                }
                BranchChoice::Merge => (
                    Pick::Merge {
                        commit: r.target.clone(),
                        name: Some(r.name.clone()),
                    },
                    t!("pick.already_in", name = head),
                ),
                BranchChoice::Rebase => (
                    Pick::RebaseOnto {
                        onto: r.target.clone(),
                        name: r.name.clone(),
                        interactive: false,
                    },
                    t!("rebase.already_on", head = head, name = r.name),
                ),
            };
            Command {
                id: CommandId::Repo(RepoCommand::Pick(pick)),
                label: r.name.clone(),
                other_name: r.name.clone(),
                note: None,
                reason: has
                    .then(|| reason.into_owned())
                    .or_else(|| self.acting_reason()),
            }
        };
        refs.filter(|r| choice == BranchChoice::Checkout || !self.is_current_ref(r))
            .map(command)
            .collect()
    }

    /// Why a branch chosen for a rebase will not do; too long to read for every branch.
    pub fn late_reason(&self, id: &CommandId) -> Option<String> {
        let CommandId::Repo(RepoCommand::Pick(pick @ Pick::RebaseOnto { onto, name, .. })) = id
        else {
            return None;
        };
        let refs = &self.snapshot()?.refs;
        let git_ref = refs.iter().find(|r| &r.target == onto && &r.name == name)?;
        let entries = self.rebase_onto_entries(git_ref);
        entries.into_iter().find(|e| &e.pick == pick)?.reason
    }

    /// A command chosen before, if it can still be used.
    pub fn command_again(&self, id: &RepoCommand) -> Option<Command> {
        let snapshot = self.snapshot()?;
        let command = match id {
            RepoCommand::Ref(old, action) => {
                // It may have moved since.
                let mut refs = snapshot.refs.iter();
                let now = refs.find(|r| r.full_name == old.full_name)?;
                Command {
                    note: Some(match action {
                        RefAction::Reveal => self.ref_note(now),
                        _ => now.name.clone(),
                    }),
                    ..self.ref_command(now, action.clone())
                }
            }
            RepoCommand::File(path, _) if !self.path().join(path).exists() => return None,
            RepoCommand::File(path, FileAction::Show) => self.file_command(path, FileAction::Show),
            RepoCommand::File(path, _) => Command {
                note: Some(path.clone()),
                ..self.command(id.clone())
            },
            RepoCommand::FetchFrom(remote) | RepoCommand::PushTags(remote)
                if !self.remotes().contains(remote) =>
            {
                return None;
            }
            _ if !id.can_come_back() => return None,
            _ => self.command(id.clone()),
        };
        command.reason.is_none().then_some(command)
    }
}

/// Adds groups of commands to a menu, with a line between them.
pub(super) fn command_menu(
    menu: PopupMenu,
    groups: Vec<Vec<Command>>,
    view: &WeakEntity<RepoView>,
) -> PopupMenu {
    let groups = groups.into_iter().filter(|group| !group.is_empty());
    groups.enumerate().fold(menu, |menu, (index, group)| {
        let picks: Vec<PickEntry> = group.iter().filter_map(pick_entry).collect();
        // They say in the menu why they are greyed.
        if picks.len() == group.len() {
            return pick_menu(menu, picks, view);
        }
        let menu = match index {
            0 => menu,
            _ => menu.separator(),
        };
        let items = group.into_iter().map(|command| command_item(view, command));
        items.fold(menu, PopupMenu::item)
    })
}

fn pick_entry(command: &Command) -> Option<PickEntry> {
    let CommandId::Repo(RepoCommand::Pick(pick)) = &command.id else {
        return None;
    };
    Some(PickEntry {
        label: command.label.clone(),
        reason: command.reason.clone(),
        pick: pick.clone(),
    })
}

/// Entries of the menu of a branch or a tag.
pub(super) fn ref_menu(
    menu: PopupMenu,
    git_ref: &GitRef,
    view: &WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let groups = view.upgrade().map(|v| v.read(cx).ref_commands(git_ref));
    command_menu(menu, groups.unwrap_or_default(), view)
}
