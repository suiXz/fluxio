//! How the window of the hooks looks.

use std::path::Path;
use std::time::UNIX_EPOCH;

use fluxio_core::{Hook, HookPlace, HookSet, HookSource, Timestamp};
use fluxio_git::hook_run::{HookRun, HookTrouble};
use gpui_kit::component::input::Editor;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, SharedString, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, backdrop, button, buttons};
use super::hooks_window::{Closed, HooksWindow, Key, Shown};
use super::theme::{code_font, skin};
use super::{form, icons, zoomed};
use crate::model::format::{lasted, now_seconds, relative_date};
use crate::open_with::{AppKind, current_app};

const WIDTH: f32 = 1000.;
const HEIGHT: f32 = 640.;
const LIST_WIDTH: f32 = 268.;

/// Opens a file in the editor of the user.
fn open_file(file: &Path, cx: &App) {
    if let Some(editor) = current_app(AppKind::Editor, cx) {
        editor.open(file, cx);
    }
}

/// A moment in words: `Before a commit`.
fn moment(name: &str) -> String {
    let name = name.replace('-', "_");
    t!(format!("hook.moment.{name}")).into_owned()
}

/// What a hook can do then.
fn effect(name: &str) -> String {
    let name = name.replace('-', "_");
    t!(format!("hook.effect.{name}")).into_owned()
}

/// How a hook last ended.
fn last_run(run: &HookRun) -> String {
    let since = run.ended.duration_since(UNIX_EPOCH);
    let ended = Timestamp {
        seconds: since.map_or(0, |since| since.as_secs() as i64),
        offset_minutes: 0,
    };
    let when = relative_date(ended, now_seconds());
    let time = lasted(run.lasted);
    let is_after = run.name.starts_with("post-");
    match run.why {
        None => t!("hook.last.well", when = when, time = time),
        Some(HookTrouble::Stopped) => t!("hook.last.stopped", when = when, time = time),
        Some(HookTrouble::Refused) if !is_after => {
            t!("hook.last.refused", when = when, time = time)
        }
        Some(_) => t!("hook.last.failed", when = when, time = time),
    }
    .into_owned()
}

fn text(id: &'static str, text: String) -> gpui_kit::Stateful<gpui_kit::Div> {
    div().id(id).aria_label(text.clone()).child(text)
}

impl HooksWindow {
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let repo = self.root.file_name().unwrap_or_default().to_string_lossy();
        let place = self.set.as_ref().map(|set| match &set.place {
            HookPlace::Own => t!("hook.window.own"),
            HookPlace::Shared(folder) => t!("hook.window.shared", folder = folder),
            HookPlace::Elsewhere => t!("hook.window.elsewhere", folder = set.folder.display()),
        });
        let place = place.unwrap_or_default().into_owned();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        text(
                            "hooks-title",
                            t!("hook.window.title", name = repo).into_owned(),
                        )
                        .test_support()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        text("hooks-place", place)
                            .test_support()
                            .truncate()
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(
                div()
                    .id("hooks-close")
                    .test_support()
                    .aria_label(t!("branch.close").into_owned())
                    .p_1()
                    .cursor_pointer()
                    .text_color(muted)
                    .on_click(cx.listener(|page, _, _, cx| page.close(cx)))
                    .child(Icon::new(icons::CLOSE)),
            )
            .into_any_element()
    }

    fn row(
        &self,
        id: usize,
        shown: Shown,
        [title, note, state]: [String; 3],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let is_shown = self.shown.as_ref() == Some(&shown);
        div()
            .id(("hook-row", id))
            .test_support()
            .aria_label(format!("{title}, {note}, {state}"))
            .aria_selected(is_shown)
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded(zoomed(skin(cx).row_radius))
            .cursor_pointer()
            .map(|row| match is_shown {
                true => row.bg(theme.list_active),
                false => row.hover(move |row| row.bg(hover)),
            })
            .on_click(cx.listener(move |page, _, _, cx| page.show(shown.clone(), cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(code_font(cx))
                            .text_xs()
                            .text_color(muted)
                            .child(note),
                    ),
            )
            .child(div().flex_none().text_xs().text_color(muted).child(state))
            .into_any_element()
    }

    fn list(&self, set: &HookSet, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<_> = set
            .hooks
            .iter()
            .enumerate()
            .map(|(i, hook)| {
                let state = match hook.is_on {
                    true => t!("hook.window.on"),
                    false => t!("hook.window.off"),
                };
                let words = [moment(&hook.name), hook.name.clone(), state.into_owned()];
                self.row(i, Shown::Hook(Key::of(hook)), words, cx)
            })
            .collect();
        if !set.of_lfs.is_empty() {
            let form = if set.of_lfs.len() == 1 {
                "one"
            } else {
                "other"
            };
            let count = t!(
                format!("hook.window.count.{form}"),
                count = set.of_lfs.len()
            );
            let words = ["Git LFS".to_owned(), count.into_owned(), String::new()];
            rows.push(self.row(set.hooks.len(), Shown::LargeFiles, words, cx));
        }
        let removed = self.removed.as_ref().map(|hook| {
            let said = t!("hook.window.removed", hook = hook.name).into_owned();
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .text_xs()
                .child(text("hook-removed", said).test_support().flex_1().min_w_0())
                .child(button(
                    "hook-put-back",
                    t!("hook.window.put_back"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.put_back(cx),
                ))
        });
        div()
            .flex_none()
            .w(zoomed(LIST_WIDTH))
            .h_full()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("hook-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows),
            )
            .children(removed)
            .into_any_element()
    }

    /// Where a hook comes from, when it cannot be handled as a file of this repository.
    fn origin(&self, hook: &Hook) -> Option<String> {
        let place = self.set.as_ref().map(|set| &set.place)?;
        let says = match &hook.source {
            HookSource::Tool { name, file } => {
                let file = file.as_ref().and_then(|file| file.file_name());
                match file.map(|file| file.to_string_lossy()) {
                    Some(file) => t!("hook.origin.tool", tool = name, file = file),
                    None => t!("hook.origin.tool_alone", tool = name),
                }
            }
            HookSource::Husky => t!("hook.origin.husky"),
            HookSource::Settings {
                section,
                is_local: true,
            } => t!("hook.origin.settings", name = section),
            HookSource::Settings { section, .. } => {
                t!("hook.origin.settings_of_all", name = section)
            }
            HookSource::Script if *place == HookPlace::Elsewhere => t!("hook.origin.elsewhere"),
            HookSource::Script if hook.script.is_none() => t!("hook.origin.binary"),
            HookSource::Script if *place != HookPlace::Own => t!("hook.origin.shared"),
            HookSource::Script => return None,
        };
        Some(says.into_owned())
    }

    fn hook_page(&self, hook: &Hook, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, danger, border) = (theme.muted_foreground, theme.danger, theme.border);
        let state = match hook.is_on {
            true => t!("hook.window.on"),
            false => t!("hook.window.off"),
        };
        let switch = self.can_cut(hook).then(|| {
            let turn = cx.listener(|page, on: &bool, _, cx| page.turn(*on, cx));
            form::switch("hook-on", hook.is_on, move |on, window, cx| {
                turn(&on, window, cx)
            })
        });
        let heading = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        text("hook-moment", moment(&hook.name))
                            .test_support()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        text("hook-effect", effect(&hook.name))
                            .test_support()
                            .text_color(muted),
                    ),
            )
            .child(div().text_color(muted).child(state.into_owned()))
            .children(switch);
        let script = self.scripts.get(&Key::of(hook));
        let is_changed = script.is_some_and(|script| script.is_changed(cx));
        let editor = script.filter(|_| hook.script.is_some()).map(|script| {
            div()
                .id("hook-script")
                .test_support()
                .aria_label(script.editor.read(cx).value())
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .rounded(zoomed(skin(cx).row_radius))
                .border_1()
                .border_color(border)
                .child(
                    Editor::new(&script.editor)
                        .appearance(false)
                        .readonly(!self.can_change(hook))
                        .h_full(),
                )
        });
        let last = self.runs.get(&hook.name).map(last_run);
        let note = |id, said: Option<String>, color| {
            said.map(|said| text(id, said).test_support().text_color(color))
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading)
            .children(note("hook-origin", self.origin(hook), muted))
            .map(|page| match editor {
                Some(editor) => page.child(editor),
                None => page.child(div().flex_1()),
            })
            .children(note("hook-last", last, muted))
            .children(note("hook-failure", self.failure.clone(), danger))
            .child(self.hook_buttons(hook, is_changed, cx))
            .into_any_element()
    }

    fn hook_buttons(&self, hook: &Hook, is_changed: bool, cx: &mut Context<Self>) -> AnyElement {
        let can_remove = self.is_own() && matches!(hook.source, HookSource::Script);
        let remove = can_remove.then(|| {
            button(
                "hook-remove",
                t!("hook.window.remove"),
                Look::Plain,
                cx,
                |page: &mut Self, window, cx| page.remove(window, cx),
            )
        });
        let file = match &hook.source {
            HookSource::Tool {
                file: Some(file), ..
            } => file,
            _ => &hook.file,
        };
        let file = file.clone();
        let has_editor = current_app(AppKind::Editor, cx).is_some();
        // What is typed here would not be there.
        let open = (has_editor && !is_changed).then(|| {
            button(
                "hook-open",
                t!("hook.window.open"),
                Look::Plain,
                cx,
                move |_: &mut Self, _, cx| open_file(&file, cx),
            )
        });
        let save = is_changed.then(|| {
            button(
                "hook-save",
                t!("hook.window.save"),
                Look::Main,
                cx,
                |page: &mut Self, _, cx| page.save(cx),
            )
        });
        div()
            .flex_none()
            .flex()
            .items_center()
            .children(remove)
            .child(div().flex_1())
            .child(buttons(open.into_iter().chain(save)))
            .into_any_element()
    }

    fn lfs_page(&self, set: &HookSet, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let rows = set.of_lfs.iter().map(|name| {
            let does = match name.as_str() {
                "pre-push" => t!("hook.lfs.pre_push"),
                "post-checkout" => t!("hook.lfs.post_checkout"),
                "post-commit" => t!("hook.lfs.post_commit"),
                _ => t!("hook.lfs.post_merge"),
            };
            div()
                .flex()
                .gap_3()
                .py_1p5()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex_none()
                        .w(zoomed(130.))
                        .font_family(code_font(cx))
                        .text_xs()
                        .child(name.clone()),
                )
                .child(div().text_color(muted).child(does.into_owned()))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex_1()
            .min_w_0()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                text("hook-moment", t!("hook.lfs.title").into_owned())
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                text("hook-effect", t!("hook.lfs.text").into_owned())
                    .test_support()
                    .text_color(muted),
            )
            .child(div().children(rows))
            .into_any_element()
    }

    /// Over the window, when closing it would lose something.
    fn leaving(&self, cx: &mut Context<Self>) -> AnyElement {
        let said = t!("hook.window.unsaved").into_owned();
        let card = div()
            .id("hooks-leaving")
            .test_support()
            .w(zoomed(420.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(zoomed(skin(cx).card_radius))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(said)
            .child(buttons([
                button(
                    "hooks-stay",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.close(cx),
                ),
                button(
                    "hooks-leave",
                    t!("hook.window.leave"),
                    Look::Danger,
                    cx,
                    |_: &mut Self, _, cx| cx.emit(Closed),
                ),
            ]));
        over(card, cx).into_any_element()
    }
}

/// Covers what is behind, with `card` in the middle.
fn over(card: impl IntoElement, cx: &App) -> gpui_kit::Div {
    div()
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .occlude()
        .p_4()
        .flex()
        .items_center()
        .justify_center()
        .bg(backdrop(cx))
        .child(card)
}

impl Render for HooksWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_script(window, cx);
        let body = self.set.as_ref().map(|set| {
            let page = match (&self.shown, self.hook()) {
                (_, Some(hook)) => self.hook_page(hook, cx),
                (Some(Shown::LargeFiles), _) => self.lfs_page(set, cx),
                _ => {
                    let none = SharedString::from(t!("hook.window.none").into_owned());
                    div()
                        .id("hooks-none")
                        .test_support()
                        .aria_label(none.clone())
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(none)
                        .into_any_element()
                }
            };
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.list(set, cx))
                .child(page)
        });
        let sheet = div()
            .id("hooks-window")
            .test_support()
            .track_focus(&self.focus)
            .relative()
            .w(zoomed(WIDTH))
            .max_w_full()
            .h(zoomed(HEIGHT))
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(zoomed(skin(cx).card_radius))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_sm()
            .child(self.header(cx))
            .children(body)
            .children(self.is_leaving.then(|| self.leaving(cx)));
        over(sheet, cx)
    }
}
