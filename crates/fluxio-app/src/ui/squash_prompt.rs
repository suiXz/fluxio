//! The message of a merge that makes a single commit, and the branch it leaves behind.

use fluxio_core::{Commit, CommitId, OperationKind, RefKind};
use fluxio_git::actions::{GitAction, MergeMode};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::{App, Context, Entity, IntoElement, Subscription, Task, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::Prompt;
use super::repo_view::RepoView;
use crate::i18n::edit_menu;
use crate::settings::Draft;

/// How the commit of a merge is worded.
pub struct Gathered {
    /// Of a commit that joins both branches.
    pub message: String,
    /// Of a single commit in place of the ones brought.
    draft: Draft,
    /// The only commit brought, whose whole message is to be read.
    only: Option<CommitId>,
}

impl Gathered {
    /// Worded from the commits brought, newest first; the merges among them say nothing.
    pub fn new(commits: &[&Commit]) -> Self {
        let own = |commit: &&&Commit| commit.parents.len() < 2;
        let mut told: Vec<&Commit> = commits.iter().filter(own).copied().collect();
        if told.is_empty() {
            told = commits.to_vec();
        }
        told.reverse();
        let title = told.first().map(|commit| commit.summary.clone());
        let title = title.unwrap_or_default();
        if let [only] = told.as_slice() {
            return Self {
                message: String::new(),
                draft: Draft {
                    title,
                    body: String::new(),
                },
                only: Some(only.id.clone()),
            };
        }
        let lines: Vec<String> = told.iter().map(|c| format!("- {}", c.summary)).collect();
        Self {
            message: String::new(),
            draft: Draft {
                title,
                body: lines.join("\n"),
            },
            only: None,
        }
    }
}

/// The title and the description, both ready to be changed.
pub struct SquashMessage {
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    _events: [Subscription; 2],
    _whole: Option<Task<()>>,
}

impl SquashMessage {
    pub(super) fn new(gathered: Gathered, window: &mut Window, cx: &mut Context<RepoView>) -> Self {
        let Gathered { draft, only, .. } = gathered;
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("commit.title"))
                .default_value(draft.title)
        });
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t!("commit.body"))
                .default_value(draft.body)
        });
        let events =
            [
                cx.subscribe_in(&title, window, |view, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => view.confirm_prompt(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.subscribe(&body, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ];
        Self {
            title,
            body,
            _events: events,
            _whole: only.map(|only| read_whole(only, window, cx)),
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.title.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The message typed; nothing without a title.
    pub(super) fn message(&self, cx: &App) -> Option<String> {
        let draft = Draft {
            title: self.title.read(cx).value().to_string(),
            body: self.body.read(cx).value().to_string(),
        };
        (!draft.title.trim().is_empty()).then(|| draft.message())
    }

    pub(super) fn fields(&self) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Input::new(&self.title)
                    .id("squash-title")
                    .aria_label(t!("commit.title"))
                    .context_menu(edit_menu),
            )
            .child(
                Textarea::new(&self.body)
                    .aria_label(t!("commit.body"))
                    .context_menu(edit_menu),
            )
    }
}

/// Brings the description of the only commit, unless one is typed meanwhile.
fn read_whole(only: CommitId, window: &Window, cx: &mut Context<RepoView>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let Ok(reader) = this.read_with(cx, |view, _| view.reader.clone()) else {
            return;
        };
        let task = cx.background_spawn(async move { reader.commit_details(&only) });
        let Ok(details) = task.await else {
            return;
        };
        let _ = this.update_in(cx, |view, window, cx| {
            let squash = match &view.prompt {
                Some(Prompt::Name(prompt)) => prompt.squash.as_ref(),
                Some(Prompt::Finish(prompt)) => prompt.squash.as_ref(),
                _ => None,
            };
            if let Some(squash) = squash
                && squash.body.read(cx).value().is_empty()
            {
                let whole = Draft::from_message(&details.message);
                let body = squash.body.clone();
                body.update(cx, |body, cx| body.set_value(whole.body, window, cx));
            }
        });
    })
}

impl RepoView {
    /// The branch whose changes `action` puts in a single commit.
    pub(super) fn squashed_by(&self, action: &GitAction) -> Option<CommitId> {
        match action {
            GitAction::Merge {
                commit,
                mode: MergeMode::Squash,
                ..
            } => Some(commit.clone()),
            GitAction::Continue(OperationKind::Squash) => self.operation()?.commit,
            _ => None,
        }
    }

    /// Offers to delete the local branch on `commit`: git would refuse, not seeing it as merged.
    pub(super) fn offer_delete_squashed(&mut self, commit: CommitId) {
        let head = self.head_name();
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let mut there = snapshot.refs.iter().filter(|r| {
            matches!(r.kind, RefKind::LocalBranch) && r.target == commit && r.name != head
        });
        // Among several, which one was meant is not known.
        if let (Some(branch), None) = (there.next(), there.next()) {
            let branch = branch.name.clone();
            self.offer_delete_on_last(branch, commit);
        }
    }
}
