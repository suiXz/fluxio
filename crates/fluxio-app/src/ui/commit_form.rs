//! Message of the next commit, under the uncommitted files: commit, or amend the last one.

use std::time::Duration;

use fluxio_core::{ChangeArea, CommitId, Head};
use fluxio_git::actions::GitAction;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, Subscription, Task, TestSupportExt, WeakEntity,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{COMMIT_FORM, CommitAndPush, ShowHooks, ShowTemplate};
use super::icons;
use super::marks::Mark;
use super::profile::CommitWay;
use super::repo_view::RepoView;
use super::shortcuts::written;
use super::theme::skin;
use super::working::files_label;
use super::zoomed;
use crate::i18n::{edit_menu, sync_placeholder};
use crate::model::message_form::FormTemplate;
use crate::settings::Draft;

/// Pause in the typing after which the draft is saved.
const SAVE_AFTER: Duration = Duration::from_millis(500);

pub struct CommitForm {
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    amend: Option<Amend>,
    /// What an empty form starts from.
    template: FormTemplate,
    _amend_load: Option<Task<()>>,
    _save: Option<Task<()>>,
    _template: Option<Task<()>>,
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

/// Where a commit to be pushed is.
#[derive(Clone, Copy, Debug)]
pub(super) enum CommitPush {
    Committing,
    /// Made, and told by this message.
    Reading {
        note: Option<usize>,
    },
    /// Being pushed, or the user is asked where.
    Pushing {
        note: Option<usize>,
    },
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
            template: FormTemplate::default(),
            _amend_load: None,
            _save: None,
            _template: None,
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
                    let _ = this.update(cx, |view, cx| view.save_draft(view.form.typed(cx), cx));
                }));
            }
            _ => {}
        }
    }

    /// Keeps the message for the next launch; the template alone is no message.
    fn save_draft(&self, draft: Draft, cx: &mut App) {
        let draft = match draft == self.form.template.draft {
            true => Draft::default(),
            false => draft,
        };
        self.change_settings(|settings| settings.keep_draft(self.path(), draft), cx);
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
        match &self.form.amend {
            Some(amend) => Some(GitAction::Amend {
                message: typed.message(),
                head: amend.head.clone(),
            }),
            None if self.working.files(ChangeArea::Staged).is_empty() => None,
            None if self.form.template.has_title(&typed.title) => None,
            None => Some(GitAction::Commit {
                message: self.form.template.clean(&typed),
            }),
        }
    }

    /// Commits what is staged, or amends the last commit.
    pub fn commit(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = self.commit_action(cx)
            && !self.waits_for_profile(CommitWay::Usual, cx)
        {
            self.run_action(action, cx);
        }
    }

    /// Commits once without the hooks that may refuse it.
    pub fn commit_without_hooks(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = self.commit_action(cx)
            && !self.waits_for_profile(CommitWay::WithoutHooks, cx)
        {
            self.run_without_hooks(action, cx);
        }
    }

    /// Whether git runs one of these hooks here.
    pub(super) fn has_hook(&self, names: &[&str]) -> bool {
        let active = self.reader.active_hooks();
        active.iter().any(|name| names.contains(&name.as_str()))
    }

    /// Why a commit cannot be pushed at once.
    pub fn commit_push_reason(&self) -> Option<String> {
        let is_detached = self
            .snapshot()
            .is_none_or(|s| matches!(s.head, Head::Detached { .. }));
        let is_pushed = self.form.amend.as_ref().is_some_and(|amend| amend.pushed);
        let reason = match (self.remotes().is_empty(), is_detached, is_pushed) {
            (true, ..) => t!("palette.why.no_remote"),
            (_, true, _) => t!("palette.why.no_branch"),
            (.., true) => t!("commit.push.needs_force"),
            _ => return None,
        };
        Some(reason.into_owned())
    }

    /// Commits, then pushes the branch as the Push button does; nothing goes if the commit fails.
    pub fn commit_and_push(&mut self, cx: &mut Context<Self>) {
        if self.commit_push_reason().is_some() || self.is_acting() {
            return;
        }
        if let Some(action) = self.commit_action(cx)
            && !self.waits_for_profile(CommitWay::AndPush, cx)
        {
            self.commit_push = Some(CommitPush::Committing);
            self.run_action(action, cx);
        }
    }

    /// The commit is made: the push waits until the history is read again.
    pub(super) fn commit_made(&mut self) {
        if let Some(CommitPush::Committing) = self.commit_push {
            let note = self.last_notification();
            self.commit_push = Some(CommitPush::Reading { note });
        }
    }

    /// Pushes the commit just made, now that it is in the history.
    pub(super) fn push_commit(&mut self, cx: &mut Context<Self>) {
        if self.is_acting() {
            return;
        }
        if let Some(CommitPush::Reading { note }) = self.commit_push {
            self.commit_push = Some(CommitPush::Pushing { note });
            self.push(cx);
        }
    }

    /// Empties the form once git has made the commit, unless something else was typed meanwhile.
    pub(super) fn committed(&mut self, message: &str, cx: &mut Context<Self>) {
        let amend = self.form.amend.take();
        let typed = self.form.typed(cx);
        let next = match amend {
            Some(amend) => amend.draft,
            None if self.form.template.clean(&typed) == message => self.form.template.draft.clone(),
            None => typed,
        };
        self.form._save = None;
        self.save_draft(next.clone(), cx);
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
        let is_free = draft.message().is_empty() || draft == self.form.template.draft;
        let next = match is_free {
            true => Draft::from_message(message),
            false => draft,
        };
        self.form._save = None;
        self.save_draft(next.clone(), cx);
        self.fill_form = Some(next);
        self.open_working_panel(cx);
    }

    /// Reads the template again, and puts it in a form where nothing is typed.
    pub(super) fn read_template(&mut self, cx: &mut Context<Self>) {
        let reader = self.reader.clone();
        let task = cx.background_spawn(async move { reader.message_template() });
        self.form._template = Some(cx.spawn(async move |this, cx| {
            let template = FormTemplate::new(&task.await);
            let _ = this.update(cx, |view, cx| view.take_template(template, cx));
        }));
    }

    fn take_template(&mut self, template: FormTemplate, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.form.template, template);
        if self.form.template == old {
            return;
        }
        let new = self.form.template.draft.clone();
        let typed = match &mut self.form.amend {
            Some(amend) => &mut amend.draft,
            // Read, and not written in the form yet.
            None => match &mut self.fill_form {
                Some(draft) => draft,
                None => &mut self.form.typed(cx),
            },
        };
        if *typed == old.draft || *typed == Draft::default() {
            match self.form.amend.as_mut() {
                Some(amend) => amend.draft = new,
                None => self.fill_form = Some(new),
            }
        }
        cx.notify();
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
        if !pushed && self.waits_for_history(cx) {
            return;
        }
        let draft = self.form.typed(cx);
        self.form._save = None;
        self.save_draft(draft.clone(), cx);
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

    /// Gives the keyboard to the message of the next commit.
    pub(super) fn go_to_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_working_panel(cx);
        self.refocus = false;
        self.form
            .title
            .update(cx, |title, cx| title.focus(window, cx));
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
    let entity = cx.entity().downgrade();
    let label = match (amending, staged) {
        (true, _) => t!("commit.amend.button").into_owned(),
        (false, 0) => t!("commit.button").into_owned(),
        (false, count) => format!("{} {}", t!("commit.button"), files_label(count)),
    };
    let ink = if ready { on_primary } else { muted };
    let mark = Mark::tick(amending);
    div()
        .id("commit-form")
        .test_support()
        .key_context(COMMIT_FORM)
        .on_action(cx.listener(|view, _: &CommitAndPush, _, cx| view.commit_and_push(cx)))
        .flex_none()
        .pt_1()
        .flex()
        .flex_col()
        .gap_2()
        .children(view.profile_chip(cx))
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
                .flex()
                .h(zoomed(BUTTON_HEIGHT))
                .rounded(zoomed(skin(cx).button_radius))
                .overflow_hidden()
                .map(|buttons| match ready {
                    true => buttons.bg(primary).text_color(on_primary),
                    false => buttons.bg(idle).text_color(muted),
                })
                .child(
                    div()
                        .id("commit-button")
                        .test_support()
                        .aria_label(label.clone())
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(ready, |button| {
                            button
                                .cursor_pointer()
                                .on_click(cx.listener(|view, _, _, cx| view.commit(cx)))
                        })
                        .child(label),
                )
                .child(
                    div()
                        .id("commit-menu")
                        .test_support()
                        .aria_label(t!("commit.menu"))
                        .flex_none()
                        .h_full()
                        .px_1()
                        .flex()
                        .items_center()
                        .border_l_1()
                        .border_color(ink.opacity(0.35))
                        .child(
                            Button::new("commit-menu-button")
                                .icon(Icon::new(icons::MORE).text_color(ink))
                                .ghost()
                                .xsmall()
                                .dropdown_menu(move |menu, _, cx| commit_menu(menu, &entity, cx)),
                        ),
                ),
        )
        .into_any_element()
}

/// The ways to commit, with their keys, or why one cannot be used.
fn commit_menu(menu: PopupMenu, view: &WeakEntity<RepoView>, cx: &App) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let repo = entity.read(cx);
    let ready = repo.commit_action(cx).is_some();
    let commit = match repo.is_amending() {
        true => t!("commit.amend.button"),
        false => t!("commit.button"),
    };
    let both = match repo.is_amending() {
        true => t!("commit.push.amend"),
        false => t!("commit.push.button"),
    };
    let reason = repo.commit_push_reason();
    let is_free = reason.is_none();
    let note = reason.unwrap_or_else(|| written("secondary-shift-enter", cx));
    let item = |label: String,
                note: String,
                ready: bool,
                act: fn(&mut RepoView, &mut Context<RepoView>)| {
        let (view, spoken) = (view.clone(), label.clone());
        PopupMenuItem::element(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            div()
                .w_full()
                .flex()
                .gap_4()
                .child(div().flex_1().child(label.clone()))
                .child(div().text_xs().text_color(muted).child(note.clone()))
        })
        .accessibility_label(spoken)
        .disabled(!ready)
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, act);
        })
    };
    let keys = written("secondary-enter", cx);
    menu.item(item(commit.into_owned(), keys, ready, RepoView::commit))
        .item(item(
            both.into_owned(),
            note,
            ready && is_free,
            RepoView::commit_and_push,
        ))
        .when(repo.has_hook(&["pre-commit", "commit-msg"]), |menu| {
            let label = match repo.is_amending() {
                true => t!("hook.without.amend"),
                false => t!("hook.without.commit"),
            };
            let act = RepoView::commit_without_hooks;
            menu.separator()
                .item(item(label.into_owned(), String::new(), ready, act))
        })
        .separator()
        .menu(t!("hook.window.menu"), Box::new(ShowHooks))
        .menu(t!("template.menu"), Box::new(ShowTemplate))
}
