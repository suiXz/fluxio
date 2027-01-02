//! Messages stacked over the graph: what was done leaves by itself, what failed waits to be closed.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use fluxio_core::OperationKind;
use fluxio_core::{CommitId, GitRef, PushTarget, RefKind};
use fluxio_git::actions::{GitAction, GitFailure, GitProblem, MergeMode, PullMode};
use fluxio_git::hook_run::{FailedHook, HookTrouble};
use fluxio_git::patch::PatchTo;
use fluxio_git::rules::RuleChange;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, Context, ElementId, SharedString, Task, TestSupportExt, Window, div, prelude::*,
    relative,
};
use rust_i18n::t;

use super::ask_card::{copyable, forget_key};
use super::branch_actions::{Look, button};
use super::commit_graph::GraphNotice;
use super::discarding::{discarded_message, discarded_part};
use super::hook_cards::{self, late_title, running_card};
use super::hooks_window::Shown;
use super::line_reverting::reverted_message;
use super::move_commit::Swap;
use super::profile::ProfileOffer;
use super::repo_view::RepoView;
use super::settings_window::{open_connections, open_git_settings};
use super::signs::{Sign, sign_button};
use super::stash_files::taken_message;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::host::{System, home};
use crate::i18n::explain_git_problem;
use crate::model::snapshot::RepoSnapshot;
use crate::profiles::DEFAULT;

const WIDTH: f32 = 340.0;
const TIME: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(100);
const MAX_SHOWN: usize = 4;
/// More names than this are counted, not listed.
const MAX_FILES: usize = 12;
const MAX_REFS: usize = 3;

struct Notification {
    id: usize,
    title: String,
    body: Body,
    /// Offers to undo what was just done.
    undo: bool,
    /// Offers to do again what was just undone.
    redo: bool,
    /// Offers to force push the commits just rewritten.
    force_push: bool,
    /// Offers to bring submodules to the commit the parent expects.
    submodules: Option<SubmoduleOffer>,
    /// Offers to bring back the files of this stash.
    pop: Option<CommitId>,
    /// Offers to take back this line of `.gitignore`.
    rule: Option<(RuleChange, RuleKind)>,
    /// Offers to open this file, still in conflict, in the merge tool again.
    reopen: Option<String>,
    /// Offers to show this file as it is now, and the words of the button.
    show: Option<(String, Cow<'static, str>)>,
    /// Offers to open the plan of a rebase with these commits swapped.
    plan: Option<Swap>,
    /// What was asked was not done, for a reason that is no error.
    refused: bool,
    /// Offers to put these files back in conflict; whether that drops work of the user.
    unresolve: Option<(Vec<String>, bool)>,
    /// Offers to show the hooks of the repository.
    hooks: Option<Shown>,
    /// Offers to delete this local branch, still on this commit.
    joined: Option<(String, CommitId)>,
    /// Offers another profile than the one said.
    profile: Option<ProfileOffer>,
    /// Offers to fetch by itself.
    auto_fetch: bool,
    /// Offers a commit-graph, or says that it is being written.
    commit_graph: Option<GraphNotice>,
    /// Time left on screen; `None` for an error.
    left: Option<Duration>,
    hovered: bool,
}

enum Body {
    Text(String),
    Failure(Box<Failure>),
}

#[derive(Default)]
pub(super) struct Failure {
    /// What is said of the files git names.
    pub files_text: String,
    /// `None` when there is no git to run.
    pub failure: Option<GitFailure>,
    /// The words of git, when Fluxio says something else in their place.
    pub said: String,
    pub again: Option<Again>,
    /// The branch a push was about, and where it went.
    pub pushed: Option<(String, PushTarget)>,
    /// Git's words are shown too.
    pub details: bool,
    /// Its place in the journal.
    pub journal: Option<usize>,
}

/// What a rule was changed for.
#[derive(Clone, Copy)]
pub(super) enum RuleKind {
    Ignored,
    LargeFiles,
}

/// Offers to do again what failed.
#[derive(Clone)]
pub(super) enum Again {
    Retry(GitAction),
    /// Sends the large files that a push went without.
    Send(GitAction),
    /// Once git has forgotten its login for the repository at this address.
    OtherLogin(GitAction, String),
    /// Without the signature that could not be made.
    Unsigned(GitAction),
    /// Without the hook that refused.
    WithoutHooks(GitAction),
    /// Once the user has a key the server knows.
    Keys,
}

/// A button that runs `git submodule update` on some submodules.
#[derive(Clone)]
pub(super) enum SubmoduleOffer {
    Update(Vec<String>),
    Initialize(String),
}

impl SubmoduleOffer {
    fn paths(&self) -> Vec<String> {
        match self {
            SubmoduleOffer::Update(paths) => paths.clone(),
            SubmoduleOffer::Initialize(path) => vec![path.clone()],
        }
    }
}

/// What was there before an action that has just ended.
pub(super) enum News {
    /// Remote branches and tags.
    Fetched(HashMap<String, CommitId>),
    /// The repository as it was.
    Pulled(Arc<RepoSnapshot>),
}

/// The messages of one repository, the oldest first.
#[derive(Default)]
pub struct Notifications {
    items: Vec<Notification>,
    next_id: usize,
    /// Drawn since the last tick: time stops while another tab is shown.
    drawn: bool,
    _clock: Option<Task<()>>,
}

impl Notifications {
    fn push(&mut self, title: String, body: Body) {
        let left = matches!(body, Body::Text(_)).then_some(TIME);
        self.items.push(Notification {
            id: self.next_id,
            title,
            body,
            undo: false,
            redo: false,
            force_push: false,
            submodules: None,
            pop: None,
            rule: None,
            reopen: None,
            show: None,
            plan: None,
            refused: false,
            unresolve: None,
            hooks: None,
            joined: None,
            profile: None,
            auto_fetch: false,
            commit_graph: None,
            left,
            hovered: false,
        });
        self.next_id += 1;
        if self.items.len() > MAX_SHOWN {
            let oldest = self.items.iter().position(|item| item.left.is_some());
            self.items.remove(oldest.unwrap_or(0));
        }
    }

    fn get_mut(&mut self, id: usize) -> Option<&mut Notification> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    fn is_counting(&self) -> bool {
        let counts = |item: &Notification| item.left.is_some() && !item.hovered;
        self.items.iter().any(counts)
    }

    fn count_down(&mut self) {
        for item in self.items.iter_mut().filter(|item| !item.hovered) {
            item.left = item.left.map(|left| left.saturating_sub(TICK));
        }
        self.items.retain(|item| item.left != Some(Duration::ZERO));
    }
}

impl RepoView {
    /// Says that something was done, for a few seconds.
    pub fn announce(&mut self, title: String, text: String, cx: &mut Context<Self>) {
        self.notifications.push(title, Body::Text(text));
        cx.notify();
    }

    /// The same, unless it is what was said last: a key can be held down.
    pub(super) fn announce_once(&mut self, title: String, text: String, cx: &mut Context<Self>) {
        let last = self.notifications.items.last();
        let is_said = last.is_some_and(|last| {
            last.title == title && matches!(&last.body, Body::Text(said) if *said == text)
        });
        if !is_said {
            self.announce(title, text, cx);
        }
    }

    /// Says that something was done, with a button to undo it.
    pub(super) fn announce_undoable(
        &mut self,
        title: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.undo = true;
        }
        cx.notify();
    }

    /// Says why nothing was done, with a button to see the file it is about.
    pub(super) fn announce_refused(
        &mut self,
        title: String,
        text: String,
        file: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.refused = true;
            item.show = file.map(|path| (path, t!("lines.see_file_now")));
        }
        cx.notify();
    }

    /// Adds a button that opens the plan of a rebase to the last message.
    pub(super) fn offer_plan_on_last(&mut self, swap: Swap) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.plan = Some(swap);
        }
    }

    /// Adds a button that shows the changes of a file to the last message.
    pub(super) fn offer_changes_on_last(&mut self, path: String) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.show = Some((path, t!("lines.see_changes")));
        }
    }

    /// Says something about submodules, with a button to update them.
    pub(super) fn announce_submodules(
        &mut self,
        title: String,
        text: String,
        offer: SubmoduleOffer,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.submodules = Some(offer);
        }
        cx.notify();
    }

    /// Says something about the hooks that the repository brings, until it is closed.
    pub(super) fn announce_hooks(
        &mut self,
        title: String,
        text: String,
        shown: Shown,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.hooks = Some(shown);
            item.left = None;
        }
        cx.notify();
    }

    /// Says that a file is still in conflict, with a button to open it again.
    pub(super) fn announce_reopening(
        &mut self,
        title: String,
        text: String,
        path: String,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.reopen = Some(path);
            item.left = None;
        }
        cx.notify();
    }

    /// Adds a button that puts files back in conflict to the last message.
    pub(super) fn offer_unresolve_on_last(&mut self, paths: Vec<String>, is_own: bool) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.unresolve = Some((paths, is_own));
        }
    }

    /// Adds a button that does again what was just undone to the last message.
    pub(super) fn offer_redo_on_last(&mut self) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.redo = true;
        }
    }

    /// Says something about the profile of the repository, until it is closed.
    pub(super) fn announce_profile(
        &mut self,
        title: String,
        text: String,
        offer: ProfileOffer,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.profile = Some(offer);
            item.left = None;
        }
        cx.notify();
    }

    /// Offers the automatic fetch, until it is answered.
    pub(super) fn announce_auto_fetch(
        &mut self,
        title: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.auto_fetch = true;
            item.left = None;
        }
        cx.notify();
    }

    /// Tells of the commit-graph; an offer stays until it is answered.
    pub(super) fn announce_commit_graph(
        &mut self,
        title: String,
        text: String,
        notice: GraphNotice,
        cx: &mut Context<Self>,
    ) {
        self.notifications.push(title, Body::Text(text));
        if let Some(item) = self.notifications.items.last_mut() {
            item.commit_graph = Some(notice);
            item.left = item.left.filter(|_| notice == GraphNotice::Writing);
        }
        cx.notify();
    }

    /// Takes away what was said of the commit-graph, now out of date.
    pub(super) fn close_graph_notices(&mut self, cx: &mut Context<Self>) {
        let items = &mut self.notifications.items;
        items.retain(|item| item.commit_graph.is_none());
        cx.notify();
    }

    pub(super) fn close_profile_offers(&mut self, cx: &mut Context<Self>) {
        self.notifications
            .items
            .retain(|item| item.profile.is_none());
        cx.notify();
    }

    /// Adds a Force push button to the last message.
    pub(super) fn offer_force_push_on_last(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.force_push = true;
        }
        cx.notify();
    }

    /// Adds a button that deletes a branch, whose changes are kept elsewhere, to the last message.
    pub(super) fn offer_delete_on_last(&mut self, branch: String, at: CommitId) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.joined = Some((branch, at));
        }
    }

    /// Adds a button that brings the files of `stash` back to the last message.
    pub(super) fn offer_pop_on_last(&mut self, stash: CommitId) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.pop = Some(stash);
        }
    }

    /// Adds a button that undoes a change of the rules to the last message.
    pub(super) fn offer_rule_back_on_last(&mut self, change: RuleChange, kind: RuleKind) {
        if let Some(item) = self.notifications.items.last_mut() {
            item.rule = Some((change, kind));
        }
    }

    /// What a success of `action` says; several commits also say where they went.
    pub(super) fn done_message(&self, action: &GitAction) -> Option<(String, String)> {
        if matches!(action, GitAction::TakeVersion { .. }) {
            return self.taken_message();
        }
        if matches!(action, GitAction::DeleteBranches { .. }) {
            return self.branches_deleted();
        }
        if let Some(finished) = self.finished_flow().filter(|_| action.ends_flow()) {
            return Some(self.finished_message(finished));
        }
        if let GitAction::Create {
            branch,
            at,
            switch: true,
        } = action
            && let Some(started) = self.started_message(branch, at)
        {
            return Some(started);
        }
        let (title, text) = done_message(action)?;
        if let (GitAction::Delete { .. }, Some(remote)) = (action, self.deleted_on()) {
            let title = t!("branch.remote.done_both", remote = remote).into_owned();
            return Some((title, text));
        }
        if let GitAction::StashPush { message, paths } = action
            && !paths.is_empty()
        {
            let count = self.working.stashing;
            let form = if count == 1 { "one" } else { "other" };
            let text = match first_line(message) {
                name if name.is_empty() => t!(format!("stash.files.done.{form}"), count = count),
                name => t!(
                    format!("stash.files.done_named.{form}"),
                    count = count,
                    name = name
                ),
            };
            return Some((title, text.into_owned()));
        }
        let text = match action.is_series() {
            true => t!("pick.series.on", name = self.head_name()).into_owned(),
            false => text,
        };
        Some((title, text))
    }

    pub fn show_failure(&mut self, title: String, message: String, cx: &mut Context<Self>) {
        let failure = GitFailure {
            message,
            ..Default::default()
        };
        let failure = Failure {
            failure: Some(failure),
            ..Default::default()
        };
        self.notify_failure(title, failure, cx);
    }

    pub(super) fn notify_failure(
        &mut self,
        title: String,
        failure: Failure,
        cx: &mut Context<Self>,
    ) {
        self.notifications
            .push(title, Body::Failure(Box::new(failure)));
        cx.notify();
    }

    /// Tells of the large files that git went on without.
    pub(super) fn tell_left_out(
        &mut self,
        title: String,
        problem: GitProblem,
        cx: &mut Context<Self>,
    ) {
        let again = match &problem {
            GitProblem::LargeFilesNotSent {
                remote,
                files,
                can_add,
                ..
            } => Again::Send(GitAction::SendLargeFiles {
                remote: remote.clone(),
                ids: files.iter().map(|(id, _)| id.clone()).collect(),
                in_hook: *can_add,
            }),
            _ => Again::Retry(GitAction::PullLargeFiles),
        };
        let failure = GitFailure {
            message: explain_git_problem(&problem),
            problem: Some(problem),
            ..Default::default()
        };
        let failure = Failure {
            failure: Some(failure),
            again: Some(again),
            ..Default::default()
        };
        self.notify_failure(title, failure, cx);
    }

    /// Tells of a hook that failed once the work was done: git says nothing of it.
    pub(super) fn tell_late_hook(
        &mut self,
        action: &GitAction,
        hook: Box<FailedHook>,
        cx: &mut Context<Self>,
    ) {
        let title = late_title(&hook, action);
        if hook.why == HookTrouble::Stopped {
            return self.announce(title, String::new(), cx);
        }
        let failure = GitFailure {
            problem: Some(GitProblem::Hook(hook)),
            done: true,
            ..Default::default()
        };
        let failure = Failure {
            failure: Some(failure),
            ..Default::default()
        };
        self.notify_failure(title, failure, cx);
    }

    fn close_notification(&mut self, id: usize, cx: &mut Context<Self>) {
        let offer = Some(GraphNotice::Offer);
        let is_offer = |item: &mut Notification| item.commit_graph == offer;
        if self.notifications.get_mut(id).is_some_and(is_offer) {
            self.remember_graph_answer(cx);
        }
        self.notifications.items.retain(|item| item.id != id);
        cx.notify();
    }

    /// The last message shown.
    pub(super) fn last_notification(&self) -> Option<usize> {
        self.notifications.items.last().map(|item| item.id)
    }

    /// Closes the message of a commit, once another one tells of its push too.
    pub(super) fn close_commit_note(&mut self, note: Option<usize>, cx: &mut Context<Self>) {
        if let Some(note) = note {
            self.close_notification(note, cx);
        }
    }

    pub(super) fn close_last_notification(&mut self, cx: &mut Context<Self>) {
        if let Some(last) = self.last_notification() {
            self.close_notification(last, cx);
        }
    }

    /// Counts the time while a message is on screen; called at each render.
    fn run_clock(&mut self, cx: &mut Context<Self>) {
        self.notifications.drawn = true;
        if self.notifications._clock.is_some() || !self.notifications.is_counting() {
            return;
        }
        self.notifications._clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |view, cx| {
                    let shown = std::mem::take(&mut view.notifications.drawn);
                    if shown && view.notifications.is_counting() {
                        view.notifications.count_down();
                        cx.notify();
                        return true;
                    }
                    view.notifications._clock = None;
                    false
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// Remote branches and tags, to tell what a fetch changes.
    fn fetched_refs(&self) -> HashMap<String, CommitId> {
        let refs = self.snapshot().map_or(&[][..], |s| &s.refs);
        let fetched = |r: &&GitRef| matches!(r.kind, RefKind::RemoteBranch { .. } | RefKind::Tag);
        refs.iter()
            .filter(fetched)
            .map(|r| (r.name.clone(), r.target.clone()))
            .collect()
    }

    /// What to remember before an action whose result shows once the repository is read again.
    pub(super) fn news_of(&self, action: &GitAction) -> Option<News> {
        match action {
            GitAction::Fetch { .. } => Some(News::Fetched(self.fetched_refs())),
            GitAction::Pull { .. } => self.shared_snapshot().map(News::Pulled),
            _ => None,
        }
    }

    pub(super) fn announce_news(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Fetched(before) => self.announce_fetch(&before, cx),
            News::Pulled(before) => self.announce_pull(&before, cx),
        }
    }

    fn announce_pull(&mut self, before: &RepoSnapshot, cx: &mut Context<Self>) {
        // Counted on the followed branch: a merge or a rebase also makes commits here.
        let upstream = self
            .head_state()
            .and_then(|state| state.tracking.upstream.as_ref());
        let upstream = upstream.map(|upstream| upstream.full_name.clone());
        let added = self
            .snapshot()
            .map_or(0, |s| s.added_since(before, upstream.as_deref()));
        let (title, text) = match added {
            0 => (t!("pull.nothing"), t!("pull.up_to_date")),
            1 => (t!("pull.done"), t!("pull.added.one", count = added)),
            _ => (t!("pull.done"), t!("pull.added.other", count = added)),
        };
        let mut text = text.into_owned();
        if added > 0
            && let Some(merges) = self.merges_message(before)
        {
            text = format!("{text} {merges}");
        }
        self.announce(title.into_owned(), text, cx);
    }

    /// What became of the local merges in the pull that has just ended.
    fn merges_message(&self, before: &RepoSnapshot) -> Option<String> {
        let message = match self.last_pull.0 {
            PullMode::Merge | PullMode::FastForward => return None,
            PullMode::RebaseMerges => match self.snapshot()?.own_merges() {
                0 => return None,
                1 => t!("pull.kept.one"),
                count => t!("pull.kept.other", count = count),
            },
            PullMode::Rebase => match before.own_merges() {
                0 => return None,
                1 => t!("pull.flat.one"),
                _ => t!("pull.flat.other"),
            },
        };
        Some(message.into_owned())
    }

    /// Says what a fetch changed since `before`.
    fn announce_fetch(&mut self, before: &HashMap<String, CommitId>, cx: &mut Context<Self>) {
        let after = self.fetched_refs();
        let changed = after
            .iter()
            .filter(|(name, id)| before.get(*name) != Some(id));
        let changed = names(changed.map(|(name, _)| name));
        let gone = names(before.keys().filter(|name| !after.contains_key(*name)));
        let parts = [
            changed.map(|names| t!("fetch.updated", names = names)),
            gone.map(|names| t!("fetch.removed", names = names)),
        ];
        let text: Vec<_> = parts.into_iter().flatten().collect();
        let text = match text.is_empty() {
            true => t!("fetch.nothing").into_owned(),
            false => text.join("\n"),
        };
        self.announce(t!("fetch.done").into_owned(), text, cx);
    }
}

/// The first names in order, then how many are left.
fn names<'a>(names: impl Iterator<Item = &'a String>) -> Option<String> {
    let mut names: Vec<&str> = names.map(String::as_str).collect();
    names.sort_unstable();
    let shown = names.get(..MAX_REFS).unwrap_or(&names).join(", ");
    match names.len() {
        0 => None,
        count if count > MAX_REFS => Some(format!("{shown} +{}", count - MAX_REFS)),
        _ => Some(shown),
    }
}

/// Title and text for an action that went well, unless it shows by itself.
fn done_message(action: &GitAction) -> Option<(String, String)> {
    let (title, text) = match action {
        GitAction::Switch { branch } | GitAction::Track { branch, .. } => {
            (t!("branch.done.switch"), branch.clone())
        }
        GitAction::Create { branch, .. } => (t!("branch.done.create"), branch.clone()),
        GitAction::Rename { from, to } => (t!("branch.done.rename"), format!("{from} → {to}")),
        GitAction::Delete { branch, .. } => (t!("branch.done.delete"), branch.clone()),
        GitAction::FinishFlow(_) => (finished(OperationKind::Flow), String::new()),
        GitAction::PrepareFlow { .. } => (
            t!("flow.done.prepare"),
            t!("flow.done.prepare_text").into_owned(),
        ),
        GitAction::SetUpstream { branch, upstream } => {
            let name = |name: &String| name.trim_start_matches("refs/remotes/").to_owned();
            let text = match upstream.as_ref().map(name) {
                Some(name) => t!("upstream.done.follows", branch = branch, name = name),
                None => t!("upstream.done.none", branch = branch),
            };
            (t!("upstream.done.title"), text.into_owned())
        }
        GitAction::RestoreRemoteBranch { name, remote, at } => (
            t!("branch.remote.restored", remote = remote),
            t!(
                "branch.remote.back",
                name = format!("{remote}/{name}"),
                sha = at.short()
            )
            .into_owned(),
        ),
        GitAction::Commit { message } => (t!("commit.done"), first_line(message)),
        GitAction::Amend { message, .. } => (t!("commit.amend.done"), first_line(message)),
        GitAction::StashPush { message, .. } => (t!("stash.push.done"), first_line(message)),
        GitAction::StashApply { .. } => (t!("stash.apply.done"), String::new()),
        GitAction::StashPop { .. } => (t!("stash.pop.done"), String::new()),
        GitAction::ApplyPatch { commits: 0, .. } => (
            t!("patch.apply.done"),
            t!("patch.apply.done_files").into_owned(),
        ),
        GitAction::ApplyPatch { commits, .. } => (
            t!("patch.apply.done"),
            match commits {
                1 => t!("patch.apply.done_commits.one"),
                _ => t!("patch.apply.done_commits.other", count = commits),
            }
            .into_owned(),
        ),
        GitAction::ExportPatch { to, .. } => match to {
            PatchTo::File(file) => (t!("patch.export.saved"), home_path(file)),
            PatchTo::Folder(folder) => (t!("patch.export.saved_all"), home_path(folder)),
            PatchTo::Clipboard => (t!("patch.export.copied"), String::new()),
        },
        GitAction::SaveCopy { to, .. } => (t!("version.save.done"), home_path(to)),
        GitAction::TakeFromStash { paths, .. } => return Some(taken_message(paths)),
        GitAction::RenameStash { name, .. } => (t!("stash.rename.done"), name.clone()),
        GitAction::StashDrop { .. } => (t!("stash.drop.done"), String::new()),
        GitAction::Abort(kind) => (aborted(*kind), String::new()),
        GitAction::Continue(kind) => (finished(*kind), String::new()),
        GitAction::KeepEmpty => (finished(OperationKind::CherryPick), String::new()),
        GitAction::SkipCommit(_) => (t!("operation.skipped"), String::new()),
        GitAction::CherryPick { commits, .. } => match commits.as_slice() {
            [commit] => (t!("pick.cherry_pick_done"), commit.short().to_owned()),
            _ => (
                t!("pick.cherry_picks_done", count = commits.len()),
                String::new(),
            ),
        },
        GitAction::Revert { commits, .. } => match commits.as_slice() {
            [commit] => (t!("pick.revert_done"), commit.short().to_owned()),
            _ => (
                t!("pick.reverts_done", count = commits.len()),
                String::new(),
            ),
        },
        GitAction::Merge {
            mode: MergeMode::Squash,
            message,
            ..
        } => (t!("operation.squash.done"), first_line(message)),
        GitAction::Merge { message, .. } => (t!("merge.done"), first_line(message)),
        GitAction::ResolveWhole { keep, delete, .. } => {
            match (keep.as_slice(), delete.as_slice()) {
                ([path], []) => (t!("conflict.kept"), path.clone()),
                ([], [path]) => (t!("conflict.deleted"), path.clone()),
                _ => (
                    t!("conflict.list.taken", count = keep.len() + delete.len()),
                    String::new(),
                ),
            }
        }
        GitAction::Unresolve { paths } => (t!("conflict.unresolved"), paths.join("\n")),
        GitAction::CreateTag { name, .. } => (t!("tag.done.create"), name.clone()),
        GitAction::DeleteTag { name, .. } => (t!("tag.done.delete"), name.clone()),
        GitAction::RestoreTag { name, .. } => (t!("tag.done.restore"), name.clone()),
        GitAction::Detach { tag, .. } => (t!("branch.done.switch"), tag.clone()),
        GitAction::AddWorktree { path, .. } => (t!("worktree.done.add"), home_path(path)),
        GitAction::RemoveWorktree { path, .. } => (t!("worktree.done.remove"), home_path(path)),
        GitAction::Discard {
            changed,
            new,
            unkept,
        } => return Some(discarded_message(changed, new, unkept)),
        GitAction::DiscardLines { path, part, .. } => {
            return Some((discarded_part(*part), path.clone()));
        }
        GitAction::RevertLines { path, part, .. } => return Some(reverted_message(path, *part)),
        GitAction::LockWorktree { path, .. } => (t!("worktree.done.lock"), home_path(path)),
        GitAction::UnlockWorktree { path } => (t!("worktree.done.unlock"), home_path(path)),
        GitAction::PruneWorktrees => (t!("worktree.done.prune"), String::new()),
        GitAction::UpdateSubmodules { .. } => (t!("submodule.done.update"), String::new()),
        GitAction::SendLargeFiles { .. } => (t!("lfs.sent"), String::new()),
        GitAction::PullLargeFiles => (t!("lfs.done"), String::new()),
        // The diff that asked for it shows it.
        GitAction::DeleteBranches { .. }
        | GitAction::RestoreBranches { .. }
        | GitAction::DownloadLargeFile { .. } => return None,
        GitAction::SyncSubmodules => (t!("submodule.done.sync"), String::new()),
        GitAction::AddSubmodule { path, .. } => (
            t!("submodule.done.add"),
            t!("submodule.to_commit", path = path).into_owned(),
        ),
        GitAction::RemoveSubmodule { path, .. } => (
            t!("submodule.done.remove"),
            t!("submodule.to_commit", path = path).into_owned(),
        ),
        GitAction::ResolveSubmodule { path, .. } => (t!("submodule.done.resolve"), path.clone()),
        GitAction::RestoreSubmodule { path } => (t!("submodule.done.restore"), path.clone()),
        GitAction::Deepen { whole: true, .. } => (t!("incomplete.done"), String::new()),
        GitAction::ChooseFolders { .. } => (t!("folders.done"), String::new()),
        GitAction::AddRemote { name, .. } => (t!("remote.done.add"), name.clone()),
        GitAction::RenameRemote { from, to } => {
            (t!("remote.done.rename"), format!("{from} → {to}"))
        }
        GitAction::SetRemoteAddress { name, push, .. } => match push {
            true => (t!("remote.done.push_address"), name.clone()),
            false => (t!("remote.done.address"), name.clone()),
        },
        GitAction::RemoveRemote { name } => (t!("remote.done.remove"), name.clone()),
        GitAction::MoveHead { from, .. } => {
            let sha = from.as_ref().map(|from| from.short().to_owned());
            (t!("uncommit.done"), sha.unwrap_or_default())
        }
        GitAction::ResetBranch { from, to, .. } if from == to => {
            (t!("reset.erased_done"), String::new())
        }
        GitAction::ResetBranch { branch, to, .. } => {
            (t!("reflog.back.done"), format!("{branch} → {}", to.short()))
        }
        // Announced once the repository is read again, or by the caller.
        GitAction::Deepen { whole: false, .. }
        | GitAction::Fetch { .. }
        | GitAction::Pull { .. }
        | GitAction::Push { .. }
        | GitAction::ForcePush { .. }
        | GitAction::PushTag { .. }
        | GitAction::PushTags { .. }
        | GitAction::DeleteRemoteTag { .. }
        | GitAction::DeleteRemoteBranch { .. }
        | GitAction::TakeVersion { .. }
        | GitAction::UndoTo { .. }
        | GitAction::UndoFlow(_)
        | GitAction::UndoReset { .. }
        | GitAction::BringBack { .. }
        | GitAction::TakePatchBack { .. }
        | GitAction::RestoreBranch { .. }
        | GitAction::RestoreStash { .. }
        | GitAction::MoveBranch { .. }
        | GitAction::Rebase { .. }
        | GitAction::RebaseInteractive { .. } => return None,
        // These show in the lists of files.
        GitAction::Stage { .. } | GitAction::Unstage { .. } | GitAction::Patch { .. } => {
            return None;
        }
    };
    Some((title.into_owned(), text))
}

fn aborted(kind: OperationKind) -> std::borrow::Cow<'static, str> {
    match kind {
        OperationKind::Merge | OperationKind::Squash => t!("operation.merge.aborted"),
        OperationKind::Rebase => t!("operation.rebase.aborted"),
        OperationKind::CherryPick => t!("operation.cherry_pick.aborted"),
        OperationKind::Revert => t!("operation.revert.aborted"),
        OperationKind::Patch => t!("patch.back.done"),
        OperationKind::Flow => t!("flow.done.undo"),
    }
}

fn finished(kind: OperationKind) -> std::borrow::Cow<'static, str> {
    match kind {
        OperationKind::Merge => t!("operation.merge.done"),
        OperationKind::Squash => t!("operation.squash.done"),
        OperationKind::Rebase => t!("operation.rebase.done"),
        OperationKind::CherryPick => t!("operation.cherry_pick.done"),
        OperationKind::Revert => t!("operation.revert.done"),
        OperationKind::Patch => t!("patch.apply.done"),
        // With the name of the branch: `finished_message` knows it.
        OperationKind::Flow => t!("flow.done.finish"),
    }
}

/// A path with `~` for the home folder, as the user knows it.
pub(super) fn home_path(path: &std::path::Path) -> String {
    System::HERE.shown_path(path, home().as_deref())
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_owned()
}

/// The messages, at the bottom right of what they are put in.
pub(super) fn render(view: &mut RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    // Git LFS says better how far it is than the hook that starts it.
    let hook = view.hook.clone().filter(|_| view.large_file.is_none());
    if view.notifications.items.is_empty() && hook.is_none() {
        return None;
    }
    view.run_clock(cx);
    let view = &*view;
    let cards: Vec<_> = view
        .notifications
        .items
        .iter()
        .map(|item| card(item, view, cx))
        .collect();
    Some(
        div()
            .id("notifications")
            .test_support()
            .absolute()
            .bottom_3()
            .right_4()
            .w(zoomed(WIDTH))
            .max_w(relative(0.9))
            .max_h(relative(0.95))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .children(cards)
            .children(hook.map(|hook| running_card(&hook, cx)))
            .into_any_element(),
    )
}

fn card(item: &Notification, view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let id = item.id;
    let (mark, color) = match item.body {
        Body::Text(_) if matches!(item.profile, Some(ProfileOffer::Commit(..))) => {
            (Sign::Alert, theme.warning)
        }
        Body::Text(_)
            if item.hooks.is_some()
                || item.profile.is_some()
                || item.auto_fetch
                || item.commit_graph.is_some() =>
        {
            (Sign::Info, theme.link)
        }
        Body::Text(_) if item.refused => (Sign::Alert, theme.warning),
        Body::Text(_) if item.reopen.is_some() => (Sign::Alert, theme.danger),
        Body::Text(_) => (Sign::Check, theme.success),
        Body::Failure(_) => (Sign::Alert, theme.danger),
    };
    let heading = div()
        .flex()
        .items_start()
        .gap_2()
        .child(div().flex_none().text_color(color).child(mark.leading()))
        .child(
            div()
                .id(("notification-title", id))
                .test_support()
                .aria_label(item.title.clone())
                .flex_1()
                .min_w_0()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(item.title.clone()),
        )
        .child(
            sign_button(
                ("notification-close", id),
                Sign::Close,
                t!("branch.close"),
                cx,
            )
            .on_click(cx.listener(move |view, _, _, cx| view.close_notification(id, cx))),
        );
    let left = item
        .left
        .map(|left| left.as_secs_f32() / TIME.as_secs_f32());
    div()
        .id(("notification", id))
        .test_support()
        .relative()
        .flex_none()
        .occlude()
        .overflow_hidden()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(zoomed(skin(cx).card_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_sm()
        .on_hover(cx.listener(move |view, hovered, _, cx| {
            if let Some(item) = view.notifications.get_mut(id) {
                item.hovered = *hovered;
                cx.notify();
            }
        }))
        .child(heading)
        .children(match &item.body {
            Body::Text(text) if text.is_empty() => vec![],
            Body::Text(text) => vec![plain_text(id, text.clone().into(), cx)],
            Body::Failure(failure) => failure_body(id, failure, view, cx),
        })
        .children(first_answers(item, cx))
        .children(profile_answers(item, view, cx))
        .children(item.auto_fetch.then(|| auto_fetch_answers(id, cx)))
        .children(
            (item.commit_graph == Some(GraphNotice::Offer)).then(|| commit_graph_answers(id, cx)),
        )
        .children(item.force_push.then(|| {
            button_row(button(
                ("notification-force-push", id),
                t!("push.force.offer"),
                Look::Plain,
                cx,
                move |view, window, cx| {
                    view.close_notification(id, cx);
                    view.ask_force_push(window, cx);
                },
            ))
        }))
        .children(item.pop.clone().map(|stash| {
            button_row(button(
                ("notification-pop", id),
                t!("stash.pop.menu"),
                Look::Plain,
                cx,
                move |view, _, cx| {
                    view.close_notification(id, cx);
                    let stash = stash.clone();
                    view.run_action(GitAction::StashPop { stash }, cx);
                },
            ))
        }))
        .children(item.rule.clone().map(|(change, kind)| {
            button_row(button(
                ("notification-rule-back", id),
                t!("undo.button"),
                Look::Plain,
                cx,
                move |view, _, cx| {
                    view.close_notification(id, cx);
                    view.take_rule_back(change.clone(), kind, cx);
                },
            ))
        }))
        .children(item.reopen.clone().map(|path| {
            button_row(button(
                ("notification-reopen", id),
                t!("outside.reopen"),
                Look::Plain,
                cx,
                move |view, _, cx| {
                    view.close_notification(id, cx);
                    view.open_merge_outside(&path, cx);
                },
            ))
        }))
        .children(item.unresolve.clone().map(|(paths, is_own)| {
            button_row(button(
                ("notification-unresolve", id),
                t!("conflict.unresolve"),
                Look::Plain,
                cx,
                move |view, _, cx| {
                    if view.put_back_in_conflict(paths.clone(), is_own, cx) {
                        view.close_notification(id, cx);
                    }
                },
            ))
        }))
        .children(item.hooks.clone().map(|shown| {
            button_row(button(
                ("notification-hooks", id),
                t!("hook.offer.see"),
                Look::Plain,
                cx,
                move |view, window, cx| {
                    view.close_notification(id, cx);
                    view.show_hooks(Some(shown.clone()), window, cx);
                },
            ))
        }))
        .children(item.submodules.clone().map(|offer| {
            let label = match offer {
                SubmoduleOffer::Update(_) => t!("submodule.update"),
                SubmoduleOffer::Initialize(_) => t!("submodule.initialize"),
            };
            button_row(button(
                ("notification-submodules", id),
                label,
                Look::Plain,
                cx,
                move |view, _, cx| {
                    view.close_notification(id, cx);
                    view.update_submodules(offer.paths(), cx);
                },
            ))
        }))
        .children(left.map(|left| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .h(zoomed(2.))
                .w(relative(left))
                .bg(color)
        }))
        .into_any_element()
}

/// Keeps the profile said, or takes the other one.
fn profile_answers(
    item: &Notification,
    view: &RepoView,
    cx: &Context<RepoView>,
) -> Option<AnyElement> {
    let id = item.id;
    let answers = match item.profile.clone()? {
        ProfileOffer::Taken => {
            let keep = t!("profile.keep", name = view.profile_label(DEFAULT));
            [
                button(
                    ("notification-profile-keep", id),
                    keep,
                    Look::Plain,
                    cx,
                    move |view: &mut RepoView, _, cx| {
                        view.close_notification(id, cx);
                        view.keep_default_profile(cx);
                    },
                ),
                button(
                    ("notification-profile-ok", id),
                    t!("profile.taken.ok"),
                    Look::Plain,
                    cx,
                    move |view: &mut RepoView, _, cx| view.close_notification(id, cx),
                ),
            ]
        }
        ProfileOffer::Commit(way, wanted) => {
            let take = t!("profile.other.take", name = view.profile_label(wanted));
            [
                button(
                    ("notification-profile-commit", id),
                    t!("hook.anyway.commit"),
                    Look::Plain,
                    cx,
                    move |view: &mut RepoView, _, cx| {
                        view.close_notification(id, cx);
                        view.commit_anyway(way, cx);
                    },
                ),
                button(
                    ("notification-profile-take", id),
                    take,
                    Look::Main,
                    cx,
                    move |view: &mut RepoView, _, cx| {
                        view.close_notification(id, cx);
                        view.commit_with(wanted, way, cx);
                    },
                ),
            ]
        }
    };
    let row = div().flex().flex_wrap().gap_2().text_xs();
    Some(row.children(answers).into_any_element())
}

fn auto_fetch_answers(id: usize, cx: &Context<RepoView>) -> AnyElement {
    let refuse = button(
        ("notification-auto-fetch-no", id),
        t!("auto_fetch.offer.no"),
        Look::Plain,
        cx,
        move |view: &mut RepoView, _, cx| view.close_notification(id, cx),
    );
    let accept = button(
        ("notification-auto-fetch-yes", id),
        t!("auto_fetch.offer.yes"),
        Look::Main,
        cx,
        move |view: &mut RepoView, _, cx| {
            view.close_notification(id, cx);
            view.accept_auto_fetch(cx);
        },
    );
    let row = div().flex().flex_wrap().gap_2().text_xs();
    row.children([refuse, accept]).into_any_element()
}

fn commit_graph_answers(id: usize, cx: &Context<RepoView>) -> AnyElement {
    let accept = button(
        ("notification-commit-graph-yes", id),
        t!("commit_graph.create"),
        Look::Main,
        cx,
        move |view: &mut RepoView, _, cx| {
            view.close_notification(id, cx);
            view.write_commit_graph(cx);
        },
    );
    let refuse = button(
        ("notification-commit-graph-no", id),
        t!("auto_fetch.offer.no"),
        Look::Plain,
        cx,
        move |view: &mut RepoView, _, cx| {
            view.close_notification(id, cx);
            view.refuse_commit_graph(cx);
        },
    );
    let row = div().flex().flex_wrap().gap_2().text_xs();
    row.children([accept, refuse]).into_any_element()
}

/// Undoes what the message says, and deletes the branch it leaves of no use.
fn first_answers(item: &Notification, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let id = item.id;
    let undo = item.undo.then(|| {
        button(
            ("notification-undo", id),
            t!("undo.button"),
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.close_notification(id, cx);
                view.undo_last(cx);
            },
        )
    });
    let redo = item.redo.then(|| {
        button(
            ("notification-redo", id),
            t!("redo.button"),
            Look::Plain,
            cx,
            move |view, window, cx| {
                view.close_notification(id, cx);
                view.redo_last(window, cx);
            },
        )
    });
    let delete = item.joined.clone().map(|(branch, at)| {
        button(
            ("notification-delete-branch", id),
            t!("merge.delete_branch", name = branch),
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.close_notification(id, cx);
                let (branch, at) = (branch.clone(), at.clone());
                view.run_action(GitAction::Delete { branch, at }, cx);
            },
        )
    });
    let show = item.show.clone().map(|(path, label)| {
        button(
            ("notification-show", id),
            label,
            Look::Plain,
            cx,
            move |view, window, cx| {
                view.close_notification(id, cx);
                view.show_file_now(&path, window, cx);
            },
        )
    });
    let plan = item.plan.clone().map(|swap| {
        button(
            ("notification-plan", id),
            t!("move.open_plan"),
            Look::Plain,
            cx,
            move |view, window, cx| {
                view.close_notification(id, cx);
                view.plan_swap(&swap, window, cx);
            },
        )
    });
    let row = div().flex().flex_wrap().gap_2().text_xs();
    let answers: Vec<_> = [plan, show, undo, redo, delete]
        .into_iter()
        .flatten()
        .collect();
    (!answers.is_empty()).then(|| row.children(answers).into_any_element())
}

pub(super) fn plain_text(id: usize, text: SharedString, cx: &Context<RepoView>) -> AnyElement {
    div()
        .id(("notification-text", id))
        .test_support()
        .aria_label(text.clone())
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// Shows the commands of what failed.
fn journal_button(id: usize, body: &Failure, cx: &Context<RepoView>) -> Option<AnyElement> {
    let entry = body.journal?;
    Some(button(
        ("notification-journal", id),
        t!("journal.see"),
        Look::Plain,
        cx,
        move |view: &mut RepoView, _, cx| view.show_in_journal(entry, cx),
    ))
}

fn failure_body(
    id: usize,
    body: &Failure,
    view: &RepoView,
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let Some(failure) = &body.failure else {
        let settings = button(
            ("notification-settings", id),
            t!("branch.open_settings"),
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.close_notification(id, cx);
                cx.defer(super::settings_window::open_settings);
            },
        );
        let text = t!("branch.failed.no_git").into_owned();
        return vec![plain_text(id, text.into(), cx), button_row(settings)];
    };
    if let Some(problem @ GitProblem::Hook(hook)) = &failure.problem {
        let again = body.again.clone().map(|again| again_button(id, again, cx));
        let more = again.into_iter().chain(journal_button(id, body, cx));
        return hook_cards::failure_body(id, hook, problem, more.collect(), cx);
    }
    let (mut shown, mut buttons) = (vec![], vec![]);
    if let Some(problem) = &failure.problem {
        shown.push(plain_text(id, failure.message.clone().into(), cx));
        if let GitProblem::ChangedFilesInSeries(files)
        | GitProblem::ChangedSince(files)
        | GitProblem::DiscardedSince(files)
        | GitProblem::FilesInTheWay(files)
        | GitProblem::CannotStash(files)
        | GitProblem::ChangedHere(files)
        | GitProblem::NotInCommit(files)
        | GitProblem::NameTaken(files)
        | GitProblem::AlreadyThere(files)
        | GitProblem::IntentToAdd(files) = problem
        {
            shown.push(code(("notification-files", id), first_files(files), cx));
        }
        if let GitProblem::LargeFilesLeftOut { files, .. } = problem
            && files.len() > 1
        {
            shown.push(code(("notification-files", id), first_files(files), cx));
        }
        if let GitProblem::LargeFilesNotSent { files, .. } = problem {
            let files: Vec<String> = files.iter().map(|(_, path)| path.clone()).collect();
            shown.push(code(("notification-files", id), first_files(&files), cx));
        }
        if let GitProblem::KeyChanged(server) = problem {
            shown.extend(forget_key(server).map(|line| copyable("forget-key", line, cx)));
        }
        if let (GitProblem::PushRejected, Some((branch, target))) = (problem, &body.pushed) {
            buttons.extend(rejected_buttons(id, branch, target, view, cx));
        }
        type Act = fn(&mut RepoView, &mut Window, &mut Context<RepoView>);
        let offers: &[(&'static str, &str, Act)] = match problem {
            GitProblem::Diverged { has_merges } => {
                let all: &[(&'static str, &str, Act)] = &[
                    ("notification-merge", "pull.merge_now", |view, _, cx| {
                        view.pull_by(PullMode::Merge, cx)
                    }),
                    ("notification-rebase", "pull.rebase_now", |view, _, cx| {
                        view.pull_by(PullMode::Rebase, cx)
                    }),
                    (
                        "notification-keep-merges",
                        "pull.keep_now",
                        |view, _, cx| view.pull_by(PullMode::RebaseMerges, cx),
                    ),
                ];
                &all[..if *has_merges { 3 } else { 2 }]
            }
            GitProblem::LocalChanges => &[(
                "notification-stash-pull",
                "pull.stash_and_rebase",
                |view, _, cx| view.retry_stashed(cx),
            )],
            GitProblem::RemoteMoved | GitProblem::DeletedMoved => {
                &[("notification-fetch", "fetch.button", |view, _, cx| {
                    view.fetch(cx)
                })]
            }
            GitProblem::DiscardedSince(_) => {
                &[("notification-discarded", "discard.show", |view, _, cx| {
                    view.show_discarded(cx)
                })]
            }
            GitProblem::CannotFastForward => &[(
                "notification-merge-commit",
                "merge.with_commit",
                |view, _, cx| view.merge_with_commit(cx),
            )],
            GitProblem::StagedChanges | GitProblem::ChangedFilesInSeries(_) => {
                &[("notification-stash", "pick.stash", |view, window, cx| {
                    view.ask_stash(window, cx)
                })]
            }
            _ => &[],
        };
        buttons.extend(offers.iter().map(|&(name, key, act)| {
            let run =
                move |view: &mut RepoView, window: &mut Window, cx: &mut Context<RepoView>| {
                    view.close_notification(id, cx);
                    act(view, window, cx);
                };
            button((name, id), t!(key), Look::Plain, cx, run)
        }));
    } else if !failure.files.is_empty() {
        let files = first_files(&failure.files);
        shown.push(plain_text(id, body.files_text.clone().into(), cx));
        shown.push(code(("notification-files", id), files, cx));
    }
    let (said, details) = match (&failure.problem, failure.files.is_empty()) {
        (Some(_), _) => (&body.said, body.details),
        (None, no_files) => (&failure.message, body.details || no_files),
    };
    if details {
        let lines = said.lines().map(str::to_owned).collect();
        shown.push(code(("notification-message", id), lines, cx));
    }
    buttons.extend(body.again.clone().map(|again| again_button(id, again, cx)));
    if let Some(GitProblem::CannotSign(_)) = failure.problem {
        let (name, label) = (("notification-signing", id), t!("signing.settings"));
        buttons.push(button(name, label, Look::Plain, cx, |_, _, cx| {
            open_git_settings(cx)
        }));
    }
    if !details && !said.is_empty() {
        buttons.push(button(
            ("notification-details", id),
            t!("branch.failed.details"),
            Look::Plain,
            cx,
            move |view, _, cx| {
                if let Some(item) = view.notifications.get_mut(id)
                    && let Body::Failure(failure) = &mut item.body
                {
                    failure.details = true;
                    cx.notify();
                }
            },
        ));
    }
    buttons.extend(journal_button(id, body, cx));
    if !buttons.is_empty() {
        let row = div().flex().flex_wrap().gap_2().text_xs();
        shown.push(row.children(buttons).into_any_element());
    }
    shown
}

/// What to do of a push the server refused: only the current branch can be pulled.
fn rejected_buttons(
    id: usize,
    branch: &str,
    target: &PushTarget,
    view: &RepoView,
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let pull = view.can_pull_for(branch, target).then(|| {
        let name = ("notification-pull", id);
        button(
            name,
            t!("pull.button"),
            Look::Plain,
            cx,
            move |view, _, cx| {
                view.close_notification(id, cx);
                view.pull(cx);
            },
        )
    });
    let (branch, target) = (branch.to_owned(), target.clone());
    let force = button(
        ("notification-force-push", id),
        t!("push.force.offer"),
        Look::Plain,
        cx,
        move |view: &mut RepoView, window, cx| {
            view.close_notification(id, cx);
            view.ask_force_push_to(branch.clone(), target.clone(), window, cx);
        },
    );
    pull.into_iter().chain([force]).collect()
}

fn again_button(id: usize, again: Again, cx: &Context<RepoView>) -> AnyElement {
    let (name, label) = match &again {
        Again::Retry(_) => ("notification-retry", t!("clone.retry")),
        Again::Send(GitAction::SendLargeFiles { in_hook: true, .. }) => {
            ("notification-lfs-line", t!("lfs.add_line"))
        }
        Again::Send(_) => ("notification-lfs-send", t!("lfs.send")),
        Again::OtherLogin(..) => ("notification-login", t!("server.other_login")),
        Again::Unsigned(GitAction::Commit { .. } | GitAction::Amend { .. }) => {
            ("notification-unsigned", t!("signing.commit_without"))
        }
        Again::WithoutHooks(action) => (
            "notification-without-hooks",
            match action {
                GitAction::Commit { .. } | GitAction::Amend { .. } => t!("hook.anyway.commit"),
                GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => {
                    t!("hook.anyway.rebase")
                }
                GitAction::Continue(_) => t!("hook.anyway.merge"),
                _ => t!("hook.anyway.push"),
            },
        ),
        Again::Unsigned(_) => ("notification-unsigned", t!("signing.go_on_without")),
        Again::Keys => ("notification-keys", t!("server.keys")),
    };
    button((name, id), label, Look::Plain, cx, move |view, _, cx| {
        if !matches!(again, Again::Keys) {
            view.close_notification(id, cx);
        }
        match again.clone() {
            Again::Keys => open_connections(cx),
            Again::Retry(action) | Again::Send(action) => view.run_action(action, cx),
            Again::Unsigned(action) => view.run_unsigned(action, cx),
            Again::WithoutHooks(action) => view.run_without_hooks(action, cx),
            Again::OtherLogin(action, refused) => view.run_with_other_login(action, refused, cx),
        }
    })
}

/// The first files, then how many others there are.
fn first_files(files: &[String]) -> Vec<String> {
    let mut shown: Vec<String> = files.iter().take(MAX_FILES).cloned().collect();
    if files.len() > MAX_FILES {
        shown.push(format!("+{}", files.len() - MAX_FILES));
    }
    shown
}

fn button_row(button: AnyElement) -> AnyElement {
    div().flex().text_xs().child(button).into_any_element()
}

/// Lines as git writes them, scrolled when there are many.
pub(super) fn code(
    id: impl Into<ElementId>,
    lines: Vec<String>,
    cx: &Context<RepoView>,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .aria_label(lines.join("\n"))
        .max_h(zoomed(140.))
        .overflow_y_scroll()
        .p_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().muted)
        .font_family(code_font(cx))
        .text_xs()
        .children(lines)
        .into_any_element()
}
