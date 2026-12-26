//! Choosing which files are given to Git LFS.

use std::io::Result;

use fluxio_core::{ChangeArea, ChangeStatus};
use fluxio_git::lfs_track::{self, TrackedPattern};
use fluxio_git::rules::{RuleChange, RuleScope};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{App, Context, Div, Entity, Subscription, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::notifications::RuleKind;
use super::repo_view::RepoView;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::git_choice::{find_gits, known_gits};
use crate::i18n::edit_menu;
use crate::model::format::size_text;

/// Asks how many files to give to Git LFS, from one of them.
pub struct TrackPrompt {
    path: String,
    scope: RuleScope,
}

/// Lists what Git LFS keeps.
#[derive(Default)]
pub struct PatternsPrompt {
    /// Nothing until they are read.
    patterns: Option<Vec<TrackedPattern>>,
    /// Where a new one is typed.
    typed: Option<(Entity<InputState>, Subscription)>,
}

impl PatternsPrompt {
    pub(super) fn is_typed(&self) -> bool {
        self.typed.is_some()
    }
}

impl RepoView {
    /// Whether this file can be given to Git LFS, and is not already.
    pub(super) fn can_track(&self, area: ChangeArea, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut files = self.working.files(area).iter();
        let can = files.any(|file| {
            let is_there = !matches!(
                file.status,
                ChangeStatus::Deleted | ChangeStatus::Conflicted
            );
            file.path == path && is_there && file.lfs.is_none()
        });
        // Git reads its own files whole.
        can && !name.starts_with(".git") && !self.is_submodule(path)
    }

    pub(super) fn ask_track(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        // What it finds changes what the window says.
        find_gits(cx);
        let has_kind = RuleScope::Extension.target(path).is_some();
        self.prompt = Some(Prompt::Track(TrackPrompt {
            path: path.to_owned(),
            scope: match has_kind {
                true => RuleScope::Extension,
                false => RuleScope::File,
            },
        }));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    pub fn ask_patterns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        find_gits(cx);
        self.prompt = Some(Prompt::Patterns(PatternsPrompt::default()));
        self.prompt_focus.focus(window, cx);
        self.read_patterns(cx);
        cx.notify();
    }

    /// Reads again the patterns of the window, when it is open.
    fn read_patterns(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.prompt, Some(Prompt::Patterns(_))) {
            return;
        }
        let root = self.path().to_path_buf();
        let task = cx.background_spawn(async move { lfs_track::patterns(&root) });
        cx.spawn(async move |this, cx| {
            let patterns = task.await.unwrap_or_default();
            let _ = this.update(cx, |view, cx| {
                if let Some(Prompt::Patterns(prompt)) = &mut view.prompt {
                    prompt.patterns = Some(patterns);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn type_pattern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("*.psd"));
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
        input.update(cx, |input, cx| input.focus(window, cx));
        if let Some(Prompt::Patterns(prompt)) = &mut self.prompt {
            prompt.typed = Some((input, events));
            cx.notify();
        }
    }

    /// The pattern that the open window would add.
    fn prompted_pattern(&self, cx: &App) -> Option<String> {
        if known_gits(cx).lacks_lfs() {
            return None;
        }
        match self.prompt.as_ref()? {
            Prompt::Track(prompt) => lfs_track::pattern(prompt.scope, &prompt.path),
            Prompt::Patterns(prompt) => {
                let typed = prompt.typed.as_ref()?.0.read(cx).value();
                let typed = typed.trim();
                (!typed.is_empty()).then(|| typed.to_owned())
            }
            _ => None,
        }
    }

    /// Gives to Git LFS what the open window says; false when it is about something else.
    pub(super) fn confirm_tracking(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_list = match &mut self.prompt {
            Some(Prompt::Track(_)) => false,
            Some(Prompt::Patterns(_)) => true,
            _ => return false,
        };
        let Some(pattern) = self.prompted_pattern(cx) else {
            return true;
        };
        match &mut self.prompt {
            Some(Prompt::Patterns(prompt)) if is_list => {
                prompt.typed = None;
                self.prompt_focus.focus(window, cx);
            }
            _ => self.close_prompt(cx),
        }
        let root = self.path().to_path_buf();
        let added = pattern.clone();
        let done = (
            t!("lfs.track.done").into_owned(),
            t!("lfs.track.done_text", pattern = pattern).into_owned(),
        );
        self.change_tracking(
            move || lfs_track::track(&root, &added),
            done,
            t!("lfs.track.failed").into_owned(),
            cx,
        );
        true
    }

    fn stop_tracking(&mut self, tracked: TrackedPattern, cx: &mut Context<Self>) {
        let root = self.path().to_path_buf();
        let done = (
            t!("lfs.patterns.stopped").into_owned(),
            t!("lfs.patterns.stopped_text", pattern = tracked.pattern).into_owned(),
        );
        self.change_tracking(
            move || lfs_track::untrack(&root, &tracked),
            done,
            t!("lfs.patterns.stop_failed").into_owned(),
            cx,
        );
    }

    fn change_tracking(
        &mut self,
        change: impl FnOnce() -> Result<RuleChange> + Send + 'static,
        (title, text): (String, String),
        failed: String,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn(async move { change() });
        self.working._rules = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(change) => {
                    view.announce(title, text, cx);
                    view.offer_rule_back_on_last(change, RuleKind::LargeFiles);
                    view.rules_changed(cx);
                }
                Err(err) => view.show_failure(failed, err.to_string(), cx),
            });
        }));
    }

    /// Reads again what a change of the rules changes.
    pub(super) fn rules_changed(&mut self, cx: &mut Context<Self>) {
        self.read_files_now(cx);
        self.read_patterns(cx);
    }
}

/// What the terminal will ask for, or why nothing can be done.
fn warning(cx: &App) -> Option<String> {
    let known = known_gits(cx);
    let text = match known.lfs() {
        Some(lfs) if lfs.is_bundled => t!("lfs.track.terminal"),
        None if known.lacks_lfs() => t!("lfs.track.missing"),
        _ => return None,
    };
    Some(text.into_owned())
}

fn paragraph(id: &'static str, text: String, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// The window that gives a file to Git LFS.
pub(super) fn track_card(
    view: &RepoView,
    prompt: &TrackPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, hover, selected) = (theme.muted_foreground, theme.list_hover, theme.list_active);
    let radius = skin(cx).row_radius;
    let font = code_font(cx);
    let scopes = [RuleScope::Extension, RuleScope::Folder, RuleScope::File];
    let rows = scopes.into_iter().enumerate().filter_map(|(i, scope)| {
        let target = scope.target(&prompt.path)?;
        let pattern = lfs_track::pattern(scope, &prompt.path)?;
        let label = match scope {
            RuleScope::Extension => t!("lfs.track.extension", name = target),
            RuleScope::Folder => t!("lfs.track.folder", name = target),
            RuleScope::File => t!("lfs.track.file"),
        };
        let label = label.into_owned();
        let is_chosen = prompt.scope == scope;
        let row = div()
            .id(("lfs-scope", i))
            .test_support()
            .aria_label(format!("{label}, {pattern}"))
            .aria_selected(is_chosen)
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1p5()
            .rounded(zoomed(radius))
            .cursor_pointer()
            .map(|row| match is_chosen {
                true => row.bg(selected),
                false => row.hover(move |row| row.bg(hover)),
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(Prompt::Track(prompt)) = &mut view.prompt {
                    prompt.scope = scope;
                    cx.notify();
                }
            }))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                div()
                    .max_w(gpui_kit::relative(0.5))
                    .truncate()
                    .font_family(font.clone())
                    .text_xs()
                    .text_color(muted)
                    .child(pattern),
            );
        Some(row)
    });
    let rows: Vec<_> = rows.collect();
    let look = match view.prompted_pattern(cx) {
        Some(_) => Look::Main,
        None => Look::Off,
    };
    card.child(title(t!("lfs.track.title")))
        .child(paragraph(
            "prompt-text",
            t!("lfs.track.text").into_owned(),
            cx,
        ))
        .child(div().flex().flex_col().children(rows))
        .child(paragraph("lfs-note", t!("lfs.track.note").into_owned(), cx))
        .children(warning(cx).map(|text| paragraph("lfs-warning", text, cx)))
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
                t!("lfs.track.button"),
                look,
                cx,
                |view, window, cx| view.confirm_prompt(window, cx),
            ),
        ]))
}

/// The window that lists the patterns.
pub(super) fn patterns_card(
    view: &RepoView,
    prompt: &PatternsPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let patterns = prompt.patterns.as_deref().unwrap_or_default();
    let is_empty = prompt.patterns.is_some() && patterns.is_empty() && prompt.typed.is_none();
    let rows: Vec<_> = patterns
        .iter()
        .enumerate()
        .map(|(i, tracked)| pattern_row(i, tracked, cx))
        .collect();
    let can_add = view.prompted_pattern(cx).is_some();
    let has_lfs = !known_gits(cx).lacks_lfs();
    let last = match &prompt.typed {
        Some(_) => button(
            "prompt-confirm",
            t!("lfs.track.button"),
            if can_add { Look::Main } else { Look::Off },
            cx,
            |view, window, cx| view.confirm_prompt(window, cx),
        ),
        None => button(
            "lfs-add",
            t!("lfs.patterns.add"),
            if has_lfs { Look::Plain } else { Look::Off },
            cx,
            |view, window, cx| {
                if !known_gits(cx).lacks_lfs() {
                    view.type_pattern(window, cx);
                }
            },
        ),
    };
    card.child(title(t!("lfs.patterns.title")))
        .when(is_empty, |card| {
            let text = t!("lfs.patterns.empty").into_owned();
            card.child(paragraph("prompt-text", text, cx))
        })
        .child(
            div()
                .id("lfs-patterns")
                .max_h(zoomed(260.))
                .overflow_y_scroll()
                .children(rows),
        )
        .when_some(prompt.typed.as_ref(), |card, (input, _)| {
            card.child(
                Input::new(input)
                    .id("lfs-pattern")
                    .font_family(code_font(cx))
                    .context_menu(edit_menu),
            )
        })
        .children(warning(cx).map(|text| paragraph("lfs-warning", text, cx)))
        .child(buttons([
            button(
                "prompt-cancel",
                t!("branch.close"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            last,
        ]))
}

fn pattern_row(i: usize, tracked: &TrackedPattern, cx: &mut Context<RepoView>) -> Div {
    let size = size_text(tracked.size);
    let held = match tracked.files {
        0 => t!("lfs.patterns.none"),
        1 => t!("lfs.patterns.count.one", size = size),
        count => t!("lfs.patterns.count.other", count = count, size = size),
    };
    let held = held.into_owned();
    let (theme, stopped) = (cx.theme(), tracked.clone());
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_1()
        .when(i > 0, |row| row.border_t_1().border_color(theme.border))
        .child(
            div()
                .id(("lfs-tracked", i))
                .test_support()
                .aria_label(format!("{}, {held}", tracked.pattern))
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(code_font(cx))
                .text_xs()
                .child(tracked.pattern.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(held),
        )
        .child(div().text_xs().child(button(
            ("lfs-stop", i),
            t!("lfs.patterns.stop"),
            Look::Plain,
            cx,
            move |view, _, cx| view.stop_tracking(stopped.clone(), cx),
        )))
}
