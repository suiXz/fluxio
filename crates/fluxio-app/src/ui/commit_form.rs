//! Message of the next commit, under the uncommitted files: commit, or amend the last one.

use std::time::Duration;

use fluxio_core::{ChangeArea, CommitId};
use fluxio_git::actions::GitAction;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, Subscription, Task, TestSupportExt, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::theme::skin;
use super::working::files_label;
use super::zoomed;
use crate::i18n::{edit_menu, sync_placeholder};
use crate::settings::{Draft, Settings};

/// Pause in the typing after which the draft is saved.
const SAVE_AFTER: Duration = Duration::from_millis(500);

pub struct CommitForm {
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    amend: Option<Amend>,
    _amend_load: Option<Task<()>>,
    _save: Option<Task<()>>,
    _events: [Subscription; 2],
}

/// The last commit is being rewritten.
struct Amend {
    head: CommitId,
    /// A remote branch already has it.
    pushed: bool,
    /// What was typed before, found again when the amend is given up.
    draft: Draft,
}

impl Draft {
    /// Splits a message into its first line and the rest.
    pub fn from_message(message: &str) -> Self {
        let (title, body) = message
            .trim()
            .split_once('\n')
            .unwrap_or((message.trim(), ""));
        Self {
            title: title.trim().to_owned(),
            body: body.trim().to_owned(),
        }
    }

    pub fn message(&self) -> String {
        match self.body.trim() {
            "" => self.title.trim().to_owned(),
            body => format!("{}\n\n{body}", self.title.trim()),
        }
    }
}

impl CommitForm {
    pub(super) fn new(
        draft: Option<Draft>,
        window: &mut Window,
        cx: &mut Context<RepoView>,
    ) -> Self {
        let draft = draft.unwrap_or_default();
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
        let events = [
            cx.subscribe(&title, |view, _, event: &InputEvent, cx| {
                view.on_typing(event, cx)
            }),
            cx.subscribe(&body, |view, _, event: &InputEvent, cx| {
                view.on_typing(event, cx)
            }),
        ];
        Self {
            title,
            body,
            amend: None,
            _amend_load: None,
            _save: None,
            _events: events,
        }
    }

    pub(super) fn is_amending(&self) -> bool {
        self.amend.is_some() || self._amend_load.is_some()
    }

    fn typed(&self, cx: &App) -> Draft {
        Draft {
            title: self.title.read(cx).value().to_string(),
            body: self.body.read(cx).value().to_string(),
        }
    }
}

impl RepoView {
    /// What is typed as the message of the next commit.
    pub fn commit_draft(&self, cx: &App) -> Draft {
        self.form.typed(cx)
    }

    pub fn is_amending(&self) -> bool {
        self.form.is_amending()
    }

    fn on_typing(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::PressEnter {
                secondary: true, ..
            } => self.commit(cx),
            InputEvent::Change => {
                cx.notify();
                // The message of an amend belongs to its commit, not to the next one.
                if self.form.is_amending() {
                    return;
                }
                self.form._save = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SAVE_AFTER).await;
                    let _ = this.update(cx, |view, cx| view.save_draft(view.form.typed(cx)));
                }));
            }
            _ => {}
        }
    }

    /// Keeps the message for the next launch; other settings are reloaded first.
    fn save_draft(&self, draft: Draft) {
        let mut settings = Settings::load(self.settings_dir());
        settings.keep_draft(self.path(), draft);
        let _ = settings.save(self.settings_dir());
    }

    fn set_typed(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let (title, body) = (self.form.title.clone(), self.form.body.clone());
        title.update(cx, |input, cx| input.set_value(draft.title, window, cx));
        body.update(cx, |input, cx| input.set_value(draft.body, window, cx));
    }

    /// What the button would do; nothing without a title, or without a file unless amending.
    fn commit_action(&self, cx: &App) -> Option<GitAction> {
        let typed = self.form.typed(cx);
        if typed.title.trim().is_empty() || self.form._amend_load.is_some() {
            return None;
        }
        let message = typed.message();
        match &self.form.amend {
            Some(amend) => Some(GitAction::Amend {
                message,
                head: amend.head.clone(),
            }),
            None if self.working.files(ChangeArea::Staged).is_empty() => None,
            None => Some(GitAction::Commit { message }),
        }
    }

    /// Commits what is staged, or amends the last commit.
    pub fn commit(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = self.commit_action(cx) {
            self.run_action(action, cx);
        }
    }

    /// Empties the form once git has made the commit, unless something else was typed meanwhile.
    pub(super) fn committed(&mut self, message: &str, cx: &mut Context<Self>) {
        let amend = self.form.amend.take();
        let typed = self.form.typed(cx);
        let next = match amend {
            Some(amend) => amend.draft,
            None if typed.message() == message => Draft::default(),
            None => typed,
        };
        self.form._save = None;
        self.save_draft(next.clone());
        self.fill_form = Some(next);
        self.leave_empty_panel(cx);
        cx.notify();
    }

    /// Puts the message of a commit taken back in the form, unless something is typed there.
    pub(super) fn give_message_back(&mut self, message: &str, cx: &mut Context<Self>) {
        let draft = match self.form.amend.take() {
            Some(amend) => amend.draft,
            None => self.form.typed(cx),
        };
        self.form._amend_load = None;
        let next = match draft.message().is_empty() {
            true => Draft::from_message(message),
            false => draft,
        };
        self.form._save = None;
        self.save_draft(next.clone());
        self.fill_form = Some(next);
        self.open_working_panel(cx);
    }

    /// Starts rewriting the last commit with its own message, or gives it up.
    pub fn toggle_amend(&mut self, cx: &mut Context<Self>) {
        if self.form.is_amending() {
            self.stop_amend(cx);
            return;
        }
        let Some(head) = self.snapshot().and_then(|s| s.head.target().cloned()) else {
            return;
        };
        let pushed = self.snapshot().is_some_and(|s| s.is_pushed(&head));
        let draft = self.form.typed(cx);
        self.form._save = None;
        self.save_draft(draft.clone());
        let reader = self.reader.clone();
        let id = head.clone();
        let task = cx.background_spawn(async move { reader.commit_details(&id) });
        self.form._amend_load = Some(cx.spawn(async move |this, cx| {
            let details = task.await;
            let _ = this.update(cx, |view, cx| {
                view.form._amend_load = None;
                if let Ok(details) = details {
                    view.form.amend = Some(Amend {
                        head,
                        pushed,
                        draft,
                    });
                    view.fill_form = Some(Draft::from_message(&details.message));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn stop_amend(&mut self, cx: &mut Context<Self>) {
        self.form._amend_load = None;
        if let Some(amend) = self.form.amend.take() {
            self.fill_form = Some(amend.draft);
        }
        self.leave_empty_panel(cx);
        cx.notify();
    }

    /// Opens the form on the last commit, even when there is no uncommitted file.
    pub fn amend_last_commit(&mut self, cx: &mut Context<Self>) {
        self.open_working_panel(cx);
        if !self.form.is_amending() {
            self.toggle_amend(cx);
        }
    }

    /// Gives up the amend of a commit that is not the last one any more.
    pub(super) fn check_amend(&mut self, head: Option<&CommitId>, cx: &mut Context<Self>) {
        let amended = self.form.amend.as_ref().map(|amend| &amend.head);
        if amended.is_some() && amended != head && !self.is_acting() {
            self.stop_amend(cx);
        }
    }

    /// Writes in the form what was asked while there was no window at hand.
    pub(super) fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = self.fill_form.take() {
            self.set_typed(draft, window, cx);
        }
        sync_placeholder(&self.form.title, "commit.title", window, cx);
        let text = t!("commit.body");
        if self
            .form
            .body
            .read(cx)
            .presentation()
            .placeholder()
            .as_ref()
            != text.as_ref()
        {
            let body = self.form.body.clone();
            body.update(cx, |input, cx| {
                input.set_placeholder(text.into_owned(), window, cx)
            });
        }
    }
}

/// Height of the Commit button.
const BUTTON_HEIGHT: f32 = 34.0;

pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let (idle, warning, muted) = (theme.muted, theme.warning, theme.muted_foreground);
    let (primary, on_primary) = (theme.primary, theme.primary_foreground);
    let has_commit = view.snapshot().is_some_and(|s| s.head.target().is_some());
    let amending = view.form.is_amending();
    let pushed = view.form.amend.as_ref().is_some_and(|amend| amend.pushed);
    let ready = view.commit_action(cx).is_some();
    let staged = view.working.files(ChangeArea::Staged).len();
    let label = match (amending, staged) {
        (true, _) => t!("commit.amend.button").into_owned(),
        (false, 0) => t!("commit.button").into_owned(),
        (false, count) => format!("{} {}", t!("commit.button"), files_label(count)),
    };
    let mark = if amending { "☑" } else { "☐" };
    div()
        .id("commit-form")
        .test_support()
        .flex_none()
        .pt_1()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            Input::new(&view.form.title)
                .id("commit-title")
                .context_menu(edit_menu),
        )
        .child(
            Textarea::new(&view.form.body)
                .aria_label(t!("commit.body"))
                .context_menu(edit_menu),
        )
        .when(has_commit, |form| {
            let text = t!("commit.amend.choice");
            form.child(
                div()
                    .id("commit-amend")
                    .test_support()
                    .aria_label(format!("{mark} {text}"))
                    .flex()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_amend(cx)))
                    .child(mark)
                    .child(text),
            )
        })
        .when(pushed, |form| {
            form.child(
                div()
                    .id("commit-pushed")
                    .test_support()
                    .text_xs()
                    .text_color(warning)
                    .child(t!("commit.amend.pushed")),
            )
        })
        .child(
            div()
                .id("commit-button")
                .test_support()
                .aria_label(label.clone())
                .h(zoomed(BUTTON_HEIGHT))
                .rounded(zoomed(skin(cx).button_radius))
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::SEMIBOLD)
                .map(|button| match ready {
                    true => button
                        .cursor_pointer()
                        .bg(primary)
                        .text_color(on_primary)
                        .on_click(cx.listener(|view, _, _, cx| view.commit(cx))),
                    false => button.bg(idle).text_color(muted),
                })
                .child(label),
        )
        .into_any_element()
}
