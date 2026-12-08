//! Actions on branches: the questions they ask, their running, and what git answers when it refuses.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fluxio_core::{ChangeArea, ChangeStatus, CommitId, FileChange, GitRef, RefKind};
use fluxio_git::actions::{Git, GitAction, GitFailure, is_branch_name};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, Context, Entity, SharedString, Subscription, TestSupportExt, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::working::files_label;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::{edit_menu, explain_git_problem};

const CARD_WIDTH: f32 = 440.0;
const NAMES_AT_ONCE: usize = 500;
/// An action shorter than this is not announced.
const SLOW: Duration = Duration::from_millis(400);
/// More files than this are counted, not listed.
const MAX_FILES: usize = 12;

/// What is shown over the repository, waiting for the user.
pub enum Prompt {
    Name(NamePrompt),
    Confirm(Confirm),
    Failed(Failed),
}

/// Asks before something that is hard to undo.
pub struct Confirm {
    title: String,
    text: String,
    button: String,
    /// Done one after the other; a failure stops them.
    actions: Vec<GitAction>,
}

/// Asks for the name of a branch, new or renamed.
pub struct NamePrompt {
    purpose: Purpose,
    input: Entity<InputState>,
    _events: Subscription,
}

impl NamePrompt {
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }
}

#[derive(Clone)]
enum Purpose {
    Create { at: CommitId, switch: bool },
    Rename { from: String },
    Stash,
}

pub struct Failed {
    title: String,
    /// What is said of the files git names.
    files_text: String,
    /// `None` when there is no git to run.
    failure: Option<GitFailure>,
    details: bool,
}

/// Title of the message shown when git refuses an action.
fn failure_title(action: &GitAction) -> String {
    match action {
        GitAction::Switch { branch } | GitAction::Track { branch, .. } => {
            t!("branch.failed.switch", name = branch)
        }
        GitAction::Create { branch, .. } => t!("branch.failed.create", name = branch),
        GitAction::Rename { from, .. } => t!("branch.failed.rename", name = from),
        GitAction::Delete { branch } => t!("branch.failed.delete", name = branch),
        GitAction::Fetch => t!("fetch.failed"),
        GitAction::Stage { .. } | GitAction::Patch { reverse: false, .. } => t!("stage.failed"),
        GitAction::Unstage { .. } | GitAction::Patch { .. } => t!("unstage.failed"),
        GitAction::Restore { .. } | GitAction::Clean { .. } => t!("discard.failed"),
        GitAction::Commit { .. } => t!("commit.failed"),
        GitAction::Amend { .. } => t!("commit.amend.failed"),
        GitAction::StashPush { .. } => t!("stash.push.failed"),
        GitAction::StashApply { .. } => t!("stash.apply.failed"),
        GitAction::StashPop { .. } => t!("stash.pop.failed"),
        GitAction::StashDrop { .. } => t!("stash.drop.failed"),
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
        if let Some(action) = self.switch_action(git_ref) {
            self.run_action(action, cx);
        }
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
        let purpose = Purpose::Create { at, switch: true };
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
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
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
            _events: events,
        }));
        cx.notify();
    }

    pub fn ask_delete(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let confirm = Confirm {
            title: t!("branch.delete.title", name = branch).into_owned(),
            text: t!("branch.delete.text").into_owned(),
            button: t!("branch.delete.confirm").into_owned(),
            actions: vec![GitAction::Delete {
                branch: branch.to_owned(),
            }],
        };
        self.ask(confirm, window, cx);
    }

    pub fn ask_drop(&mut self, stash: &GitRef, window: &mut Window, cx: &mut Context<Self>) {
        let confirm = Confirm {
            title: t!("stash.drop.title", name = stash.name).into_owned(),
            text: t!("stash.drop.text").into_owned(),
            button: t!("stash.drop.confirm").into_owned(),
            actions: vec![GitAction::StashDrop {
                stash: stash.target.clone(),
            }],
        };
        self.ask(confirm, window, cx);
    }

    /// Asks before losing the unstaged changes of a file, or of all of them.
    pub fn ask_discard(&mut self, path: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.working.files(ChangeArea::Unstaged).iter();
        let files: Vec<&FileChange> = files
            .filter(|file| path.is_none_or(|path| file.path == path))
            .filter(|file| file.status != ChangeStatus::Conflicted)
            .collect();
        let (title, text) = match (path, files.as_slice()) {
            (_, []) => return,
            (Some(path), [file]) if file.status == ChangeStatus::Added => (
                t!("discard.file.title", path = path),
                t!("discard.file.new"),
            ),
            (Some(path), _) => (
                t!("discard.file.title", path = path),
                t!("discard.file.changed"),
            ),
            (None, files) => (
                t!("discard.all.title"),
                t!("discard.all.text", files = files_label(files.len())),
            ),
        };
        let paths = |new: bool| -> Vec<String> {
            let files = files
                .iter()
                .filter(|f| (f.status == ChangeStatus::Added) == new);
            files.map(|f| f.path.clone()).collect()
        };
        let restored = paths(false);
        let restore = (!restored.is_empty()).then_some(GitAction::Restore { paths: restored });
        let new = paths(true);
        // Names are arguments there: a command line only holds so many.
        let clean = new.chunks(NAMES_AT_ONCE).map(|paths| GitAction::Clean {
            paths: paths.to_vec(),
        });
        let confirm = Confirm {
            title: title.into_owned(),
            text: text.into_owned(),
            button: t!("discard.confirm").into_owned(),
            actions: restore.into_iter().chain(clean).collect(),
        };
        self.ask(confirm, window, cx);
    }

    fn ask(&mut self, confirm: Confirm, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Confirm(confirm));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    /// Asks for a name, which may be empty, then puts the uncommitted files aside.
    pub fn ask_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_name(Purpose::Stash, "", window, cx);
    }

    /// Why the name typed cannot be used; nothing while there is none.
    fn name_error(&self, name: &str, purpose: &Purpose) -> Option<String> {
        let unchanged = matches!(purpose, Purpose::Rename { from } if from == name);
        if name.is_empty() || unchanged || matches!(purpose, Purpose::Stash) {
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
            Prompt::Name(prompt) => {
                let name = prompt.input.read(cx).value().trim().to_owned();
                if matches!(prompt.purpose, Purpose::Stash) {
                    return Some(GitAction::StashPush { message: name });
                }
                if name.is_empty() || self.name_error(&name, &prompt.purpose).is_some() {
                    return None;
                }
                match prompt.purpose.clone() {
                    Purpose::Create { at, switch } => Some(GitAction::Create {
                        branch: name,
                        at,
                        switch,
                    }),
                    Purpose::Rename { from } => {
                        (from != name).then_some(GitAction::Rename { from, to: name })
                    }
                    Purpose::Stash => None,
                }
            }
            Prompt::Failed(_) => None,
        }
    }

    pub fn confirm_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.prompt, Some(Prompt::Failed(_))) {
            self.close_prompt(cx);
        } else if let Some(action) = self.prompted_action(cx) {
            if self.is_acting() {
                return;
            }
            if let Some(Prompt::Confirm(confirm)) = &mut self.prompt {
                self.queue = confirm.actions.drain(..).skip(1).collect();
            }
            self.close_prompt(cx);
            self.list_focus.focus(window, cx);
            self.run_action(action, cx);
        }
    }

    pub fn close_prompt(&mut self, cx: &mut Context<Self>) {
        if self.prompt.take().is_some() {
            self.refocus_list = self.diff_path().is_none() && self.blame_path().is_none();
            cx.notify();
        }
    }

    pub(super) fn show_failure(&mut self, title: String, message: String, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Failed(Failed {
            title,
            files_text: String::new(),
            failure: Some(GitFailure {
                message,
                ..Default::default()
            }),
            details: false,
        }));
        cx.notify();
    }

    pub fn is_fetching(&self) -> bool {
        self.fetching.is_some()
    }

    /// Fetches from every remote, or stops the fetch that is running.
    pub fn toggle_fetch(&mut self, cx: &mut Context<Self>) {
        match &self.fetching {
            Some(cancelled) => cancelled.store(true, Ordering::Relaxed),
            None => self.run_action(GitAction::Fetch, cx),
        }
    }

    /// Runs git in the background, one action at a time.
    pub fn run_action(&mut self, action: GitAction, cx: &mut Context<Self>) {
        if self.is_acting() {
            // Quick clicks on files follow one another; anything else waits for the user.
            let follows = matches!(action, GitAction::Commit { .. } | GitAction::Amend { .. });
            if self.changing_index && (action.is_index_only() || follows) {
                self.queue.push_back(action);
            }
            return;
        }
        self.changing_index = action.is_index_only();
        self._slow = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |view, cx| {
                view.acting_slowly = view.is_acting();
                cx.notify();
            });
        }));
        // Asked before git runs: the new HEAD may be read before git has ended.
        self.follow_head = action.checks_out().is_some();
        let title = failure_title(&action);
        let done_title = match action.checks_out() {
            Some(branch) => t!("branch.failed.hook", name = branch),
            None => t!("stash.conflict.title"),
        }
        .into_owned();
        let files_text = match action.may_conflict() {
            true => t!("stash.conflict.text"),
            false => t!("branch.failed.files"),
        }
        .into_owned();
        let root = self.path().to_path_buf();
        let asked = action.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.fetching = (action == GitAction::Fetch).then(|| cancelled.clone());
        let stop = cancelled.clone();
        let git = ready_git(cx);
        self._action = Some(cx.spawn(async move |this, cx| {
            let result = match git.await {
                Some((program, env)) => {
                    let git = Git {
                        program: program.path,
                        env,
                        root,
                    };
                    let run = cx.background_spawn(async move { git.run_until(&action, &stop) });
                    run.await.map_err(Some)
                }
                None => Err(None),
            };
            let _ = this.update(cx, |view, cx| {
                view._action = None;
                view._slow = None;
                view.acting_slowly = false;
                view.fetching = None;
                view.read_files_now(cx);
                if !asked.is_index_only() {
                    view.reload(cx);
                }
                match result {
                    Ok(()) => {
                        if let GitAction::Commit { message } | GitAction::Amend { message, .. } =
                            &asked
                        {
                            view.committed(message, cx);
                        }
                        if let Some(next) = view.queue.pop_front() {
                            view.run_action(next, cx);
                        }
                    }
                    Err(_) if cancelled.load(Ordering::Relaxed) => {}
                    Err(mut failure) => {
                        if let Some(failure) = &mut failure
                            && let Some(problem) = &failure.problem
                        {
                            failure.message = explain_git_problem(problem);
                        }
                        view.queue.clear();
                        let done = failure.as_ref().is_some_and(|failure| failure.done);
                        view.follow_head &= done;
                        let title = if done { done_title } else { title };
                        let overwritten = t!("branch.failed.files").into_owned();
                        let files_text = if done { files_text } else { overwritten };
                        view.prompt = Some(Prompt::Failed(Failed {
                            title,
                            files_text,
                            failure,
                            details: false,
                        }));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// The open question or message, over everything else.
pub(super) fn render_prompt(
    view: &RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    let prompt = view.prompt.as_ref()?;
    // A message comes by itself: it takes the keyboard when it is first shown.
    if !matches!(prompt, Prompt::Name(_)) && !view.prompt_focus.is_focused(window) {
        view.prompt_focus.focus(window, cx);
    }
    let theme = cx.theme();
    let card = div()
        .id("prompt")
        .test_support()
        .track_focus(&view.prompt_focus)
        .w(zoomed(CARD_WIDTH))
        .max_h_full()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_sm()
        .on_key_down(
            cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !matches!(view.prompt, Some(Prompt::Name(_))) {
                    view.confirm_prompt(window, cx);
                }
            }),
        );
    let card = match prompt {
        Prompt::Name(prompt) => name_card(view, prompt, card, cx).into_any_element(),
        Prompt::Confirm(confirm) => card
            .child(title(confirm.title.clone()))
            .child(confirm.text.clone())
            .child(buttons([
                button(
                    "prompt-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |view, _, cx| view.close_prompt(cx),
                ),
                button(
                    "prompt-confirm",
                    confirm.button.clone(),
                    Look::Danger,
                    cx,
                    |view, window, cx| view.confirm_prompt(window, cx),
                ),
            ]))
            .into_any_element(),
        Prompt::Failed(failed) => failed_card(failed, card, cx).into_any_element(),
    };
    Some(
        div()
            .id("prompt-backdrop")
            .absolute()
            .size_full()
            .top_0()
            .left_0()
            .occlude()
            .p_4()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme_backdrop(cx))
            .child(card)
            .into_any_element(),
    )
}

fn theme_backdrop(cx: &App) -> gpui_kit::Hsla {
    gpui_kit::black().opacity(if cx.theme().is_dark() { 0.5 } else { 0.25 })
}

fn title(text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id("prompt-title")
        .test_support()
        .aria_label(text.clone())
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(text)
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Main,
    Danger,
    /// Cannot be used yet.
    Off,
}

fn button(
    id: &'static str,
    text: impl Into<SharedString>,
    look: Look,
    cx: &Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let hover = theme.list_hover;
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .map(|button| match look {
            Look::Plain => button.cursor_pointer().hover(move |d| d.bg(hover)),
            Look::Main => button
                .cursor_pointer()
                .bg(theme.primary)
                .text_color(theme.primary_foreground),
            Look::Danger => button
                .cursor_pointer()
                .bg(theme.danger)
                // The theme gives danger buttons a text of nearly the same red.
                .text_color(theme.background),
            Look::Off => button.text_color(theme.muted_foreground),
        })
        .when(look != Look::Off, |button| {
            button.on_click(cx.listener(move |view, _, window, cx| action(view, window, cx)))
        })
        .child(text)
        .into_any_element()
}

fn buttons(buttons: impl IntoIterator<Item = AnyElement>) -> impl IntoElement {
    div().pt_1().flex().justify_end().gap_2().children(buttons)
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
        Purpose::Create { at, .. } => (
            t!("branch.create.title", sha = at.short()),
            t!("branch.create.confirm"),
        ),
        Purpose::Rename { from } => (
            t!("branch.rename.title", name = from),
            t!("branch.rename.confirm"),
        ),
        Purpose::Stash => (t!("stash.push.title"), t!("stash.push.confirm")),
    };
    let danger = cx.theme().danger;
    card.child(title(heading))
        .child(
            Input::new(&prompt.input)
                .id("branch-name")
                .context_menu(edit_menu),
        )
        .children(error.map(|error| {
            div()
                .id("branch-name-error")
                .test_support()
                .aria_label(error.clone())
                .text_xs()
                .text_color(danger)
                .child(error)
        }))
        .when_some(switch_choice(prompt, cx), |card, choice| card.child(choice))
        .child(buttons([
            button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            button(
                "prompt-confirm",
                confirm,
                if ready { Look::Main } else { Look::Off },
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// Whether to check out the new branch at once.
fn switch_choice(prompt: &NamePrompt, cx: &mut Context<RepoView>) -> Option<impl IntoElement> {
    let Purpose::Create { switch, .. } = prompt.purpose else {
        return None;
    };
    let mark = if switch { "☑" } else { "☐" };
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

fn failed_card(
    failed: &Failed,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let muted = cx.theme().muted;
    let close = button(
        "prompt-close",
        t!("branch.close"),
        Look::Main,
        cx,
        |view, _, cx| view.close_prompt(cx),
    );
    let card = card.child(title(failed.title.clone()));
    let code = |id: &'static str, lines: Vec<String>| {
        div()
            .id(id)
            .test_support()
            .aria_label(lines.join("\n"))
            .max_h(zoomed(240.))
            .overflow_y_scroll()
            .p_2()
            .rounded_md()
            .bg(muted)
            .font_family("Monaco")
            .text_xs()
            .children(lines)
    };
    let Some(failure) = &failed.failure else {
        return card
            .child(
                div()
                    .id("prompt-no-git")
                    .test_support()
                    .child(t!("branch.failed.no_git")),
            )
            .child(buttons([
                button(
                    "prompt-settings",
                    t!("branch.open_settings"),
                    Look::Plain,
                    cx,
                    {
                        |view, _, cx| {
                            view.close_prompt(cx);
                            cx.defer(super::settings_window::open_settings);
                        }
                    },
                ),
                close,
            ]));
    };
    let said = || {
        failure
            .message
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    if failure.files.is_empty() {
        return card
            .child(code("prompt-message", said()))
            .child(buttons([close]));
    }
    let mut files: Vec<String> = failure.files.iter().take(MAX_FILES).cloned().collect();
    if failure.files.len() > MAX_FILES {
        files.push(format!("+{}", failure.files.len() - MAX_FILES));
    }
    let card = card
        .child(failed.files_text.clone())
        .child(code("prompt-files", files));
    if failed.details {
        return card
            .child(code("prompt-message", said()))
            .child(buttons([close]));
    }
    card.child(buttons([
        button(
            "prompt-details",
            t!("branch.failed.details"),
            Look::Plain,
            cx,
            |view, _, cx| {
                if let Some(Prompt::Failed(failed)) = &mut view.prompt {
                    failed.details = true;
                    cx.notify();
                }
            },
        ),
        close,
    ]))
}
