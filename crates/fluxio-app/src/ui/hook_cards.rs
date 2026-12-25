//! What is said of the hooks that git runs: a slow one, one that refuses, and all it wrote.

use fluxio_core::OperationKind;
use fluxio_git::actions::{GitAction, GitProblem};
use fluxio_git::hook_run::{FailedHook, HookTrouble, RunningHook};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{AnyElement, ClipboardItem, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::notifications::{code, plain_text};
use super::repo_view::RepoView;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::i18n::explain_git_problem;
use crate::open_with::{AppKind, current_app};

/// Lines shown of what a hook wrote, before all of it is asked for.
const LAST_SHOWN: usize = 6;
/// A window with more lines than this would be slow to draw.
const MAX_LINES: usize = 2000;

/// All that a hook wrote, on screen.
pub struct HookOutput {
    name: String,
    code: i32,
    said: String,
}

/// The title of an action that a hook refused.
pub(super) fn refusal_title(hook: &FailedHook, action: &GitAction) -> String {
    let name = &hook.name;
    match action {
        GitAction::Commit { .. } | GitAction::Amend { .. } => {
            t!("hook.refused.commit", hook = name)
        }
        GitAction::Push { .. } | GitAction::ForcePush { .. } => {
            t!("hook.refused.push", hook = name)
        }
        GitAction::Merge { .. } | GitAction::Continue(OperationKind::Merge) => {
            t!("hook.refused.merge", hook = name)
        }
        GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => {
            t!("hook.refused.rebase", hook = name)
        }
        _ => t!("hook.refused.other", hook = name),
    }
    .into_owned()
}

/// The title of an action that was done before its hook failed.
pub(super) fn late_title(hook: &FailedHook, action: &GitAction) -> String {
    let name = &hook.name;
    let is_commit = matches!(action, GitAction::Commit { .. } | GitAction::Amend { .. });
    match (hook.why, action.checks_out()) {
        (HookTrouble::Stopped, Some(branch)) => {
            t!("hook.late.stopped_switch", hook = name, name = branch)
        }
        (HookTrouble::Stopped, None) if is_commit => t!("hook.late.stopped_commit", hook = name),
        (HookTrouble::Stopped, None) => t!("hook.late.stopped", hook = name),
        (_, Some(branch)) => t!("hook.late.switch", hook = name, name = branch),
        (_, None) if is_commit => t!("hook.late.commit", hook = name),
        (_, None) => t!("hook.late.other", hook = name),
    }
    .into_owned()
}

/// What is said once the user has stopped a hook: title and text.
pub(super) fn stopped_message(hook: &FailedHook, action: &GitAction) -> (String, String) {
    let (title, text) = match action {
        GitAction::Commit { .. } | GitAction::Amend { .. } => {
            (t!("hook.stopped.commit"), t!("hook.stopped.commit_text"))
        }
        GitAction::Push { .. } | GitAction::ForcePush { .. } => {
            (t!("hook.stopped.push"), t!("hook.stopped.push_text"))
        }
        GitAction::Continue(_) | GitAction::SkipCommit(_) | GitAction::KeepEmpty => (
            t!("hook.stopped.other", hook = hook.name),
            t!("hook.stopped.goes_on"),
        ),
        _ => (
            t!("hook.stopped.other", hook = hook.name),
            t!("hook.stopped.text"),
        ),
    };
    (title.into_owned(), text.into_owned())
}

/// The hook that runs, over the messages.
pub(super) fn running_card(hook: &RunningHook, cx: &Context<RepoView>) -> AnyElement {
    let theme = cx.theme();
    let is_stopping = hook.is_stopping();
    let text = match is_stopping {
        true => t!("hook.stopping", hook = hook.name),
        false => t!("hook.running", hook = hook.name, seconds = hook.seconds),
    }
    .into_owned();
    let heading = div()
        .flex()
        .items_center()
        .gap_2()
        .child(Spinner::new().color(theme.link))
        .child(
            div()
                .id("hook-title")
                .test_support()
                .aria_label(text.clone())
                .flex_1()
                .min_w_0()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(text),
        );
    let look = if is_stopping { Look::Off } else { Look::Plain };
    let stop = button("hook-stop", t!("clone.stop"), look, cx, |view, _, cx| {
        if let Some(hook) = &view.hook {
            hook.stop();
        }
        cx.notify();
    });
    div()
        .id("hook-running")
        .test_support()
        .flex_none()
        .occlude()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(zoomed(skin(cx).card_radius))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_sm()
        .child(heading)
        .when(!hook.lines.is_empty(), |card| {
            card.child(code("hook-lines", hook.lines.clone(), cx))
        })
        .child(div().flex().text_xs().child(stop))
        .into_any_element()
}

/// Why a hook failed, the end of what it wrote, and what can be done.
pub(super) fn failure_body(
    id: usize,
    hook: &FailedHook,
    problem: &GitProblem,
    again: Option<AnyElement>,
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let mut shown = Vec::new();
    let text = explain_git_problem(problem);
    if !text.is_empty() {
        shown.push(plain_text(id, text.into(), cx));
    }
    let lines: Vec<String> = hook.said.lines().map(str::to_owned).collect();
    let has_more = lines.len() > LAST_SHOWN;
    if !lines.is_empty() {
        // The reason usually comes last.
        let last = lines[lines.len().saturating_sub(LAST_SHOWN)..].to_vec();
        shown.push(code(("notification-message", id), last, cx));
    }
    let mut row = Vec::new();
    if has_more {
        let output = hook.clone();
        row.push(button(
            ("notification-hook-output", id),
            t!("hook.see_all"),
            Look::Plain,
            cx,
            move |view, window, cx| view.show_hook_output(&output, window, cx),
        ));
    }
    match hook.why {
        HookTrouble::NeedsTerminal if current_app(AppKind::Terminal, cx).is_some() => {
            row.push(button(
                ("notification-hook-terminal", id),
                t!("hook.open_terminal"),
                Look::Plain,
                cx,
                |view, _, cx| {
                    if let Some(terminal) = current_app(AppKind::Terminal, cx) {
                        terminal.open(view.path(), cx);
                    }
                },
            ));
        }
        HookTrouble::Refused if !hook.is_after() => {}
        HookTrouble::Stopped | HookTrouble::NeedsTerminal => {}
        _ if hook.file.is_file() && current_app(AppKind::Editor, cx).is_some() => {
            let file = hook.file.clone();
            row.push(button(
                ("notification-hook-file", id),
                t!("hook.see_script"),
                Look::Plain,
                cx,
                move |_, _, cx| {
                    if let Some(editor) = current_app(AppKind::Editor, cx) {
                        editor.open(&file, cx);
                    }
                },
            ));
        }
        _ => {}
    }
    row.extend(again);
    if !row.is_empty() {
        let row = div().flex().flex_wrap().gap_2().text_xs().children(row);
        shown.push(row.into_any_element());
    }
    shown
}

impl RepoView {
    fn show_hook_output(&mut self, hook: &FailedHook, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::HookOutput(HookOutput {
            name: hook.name.clone(),
            code: hook.code,
            said: hook.said.clone(),
        }));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }
}

/// The window that shows all that a hook wrote.
pub(super) fn output_card(
    output: &HookOutput,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let ended = t!("hook.output.code", code = output.code).into_owned();
    let lines = output.said.lines().take(MAX_LINES).map(|line| {
        // An empty line keeps its height.
        let line = if line.is_empty() { " " } else { line };
        div().px_2().child(line.to_owned())
    });
    let lines = div()
        .id("hook-output")
        .test_support()
        .aria_label(output.said.clone())
        .max_h(zoomed(360.))
        .overflow_scroll()
        .py_1()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(theme.background)
        .font_family(code_font(cx))
        .text_xs()
        .whitespace_nowrap()
        .children(lines);
    let said = output.said.clone();
    card.child(title(t!("hook.output.title", hook = output.name)))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(ended.clone())
                .text_color(theme.muted_foreground)
                .child(ended),
        )
        .child(lines)
        .child(buttons([
            button(
                "hook-output-copy",
                t!("edit_menu.copy"),
                Look::Plain,
                cx,
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(said.clone())),
            ),
            button(
                "prompt-cancel",
                t!("branch.close"),
                Look::Main,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
        ]))
        .into_any_element()
}
