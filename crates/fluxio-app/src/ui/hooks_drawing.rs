//! How the window of the hooks looks.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::UNIX_EPOCH;

use fluxio_core::{HOOK_NAMES, Hook, HookPlace, HookSet, HookSource, Timestamp};
use fluxio_git::actions::GitProblem;
use fluxio_git::hook_run::{FailedHook, HookRun, HookTrouble};
use fluxio_git::hooks::Room;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Editor;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, SharedString, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, backdrop, button, buttons, fixed_title};
use super::hooks_window::{HooksEvent, HooksWindow, Key, NewHook, Shown, Try, USUAL};
use super::movable::{grip, movable};
use super::signs::Sign;
use super::theme::{code_font, skin};
use super::{form, zoomed};
use crate::i18n::explain_git_problem;
use crate::model::format::{lasted, now_seconds, relative_date};
use crate::model::hook_templates::Template;
use crate::open_with::{AppKind, current_app};

const WIDTH: f32 = 1000.;
const HEIGHT: f32 = 640.;
const LIST_WIDTH: f32 = 268.;
/// How strong the color of a choice is, over the others.
const CHOSEN: f32 = 0.4;

/// Opens a file in the editor of the user.
fn open_file(file: &Path, cx: &App) {
    if let Some(editor) = current_app(AppKind::Editor, cx) {
        editor.open(file, cx);
    }
}

fn count_text(count: usize) -> String {
    let form = if count == 1 { "one" } else { "other" };
    t!(format!("hook.window.count.{form}"), count = count).into_owned()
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

/// Why a hook that was tried did not end well.
fn tried_badly(hook: &FailedHook) -> String {
    let problem = GitProblem::Hook(Box::new(hook.clone()));
    match hook.why {
        HookTrouble::Refused => t!("hook.output.code", code = hook.code).into_owned(),
        HookTrouble::Stopped => t!("hook.try.stopped").into_owned(),
        _ => explain_git_problem(&problem),
    }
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
                grip(div().id("hooks-handle"))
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
            .children(self.can_share().then(|| {
                button(
                    "hooks-share",
                    t!("hook.share.menu"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.ask_to_share(cx),
                )
            }))
            .children(self.can_leave().then(|| {
                button(
                    "hooks-unshare",
                    t!("hook.share.leave"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.leave_shared(cx),
                )
            }))
            .child(
                div()
                    .id("hooks-close")
                    .test_support()
                    .aria_label(t!("branch.close").into_owned())
                    .p_1()
                    .cursor_pointer()
                    .text_color(muted)
                    .on_click(cx.listener(|page, _, _, cx| page.close(cx)))
                    .child(Sign::Close.sized(14.)),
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
            let count = count_text(set.of_lfs.len());
            let words = ["Git LFS".to_owned(), count, String::new()];
            rows.push(self.row(set.hooks.len(), Shown::LargeFiles, words, cx));
        }
        if self.is_offered() {
            let words = [
                t!("hook.offer.name").into_owned(),
                count_text(self.offer.scripts.len()),
                String::new(),
            ];
            rows.push(self.row(set.hooks.len() + 1, Shown::Offer, words, cx));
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
        let add = self.can_add().then(|| {
            let look = Look::Plain;
            let add = |page: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                page.start_new(window, cx)
            };
            let add = button("hook-add", t!("hook.add.menu"), look, cx, add);
            div().flex_none().flex().child(add)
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
            .children(add)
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
        let last = last.or_else(|| hook.is_on.then(|| t!("hook.last.never").into_owned()));
        let is_added = hook.is_on && self.added.as_ref() == Some(&Key::of(hook));
        let added = is_added.then(|| t!("hook.add.done").into_owned());
        let is_shared = self.is_shared && self.can_leave() && self.failure.is_none();
        let shared = is_shared.then(|| t!("hook.share.done").into_owned());
        let too_old = (hook.is_on && !self.can_try).then(|| t!("hook.try.too_old").into_owned());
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
            .children(match &self.tried {
                Some(tried) => Some(self.trial(tried, cx)),
                None => note("hook-last", last, muted).map(IntoElement::into_any_element),
            })
            .children(note("hook-added", added, muted))
            .children(note("hooks-shared", shared, muted))
            .children(note("hook-too-old", too_old, muted))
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
        let is_trying = matches!(self.tried, Some(Try::Runs { .. }));
        let try_it = (hook.is_on && !is_changed).then(|| {
            let look = match self.can_try && !is_trying {
                true => Look::Plain,
                false => Look::Off,
            };
            button(
                "hook-try",
                t!("hook.try.menu"),
                look,
                cx,
                |page: &mut Self, _, cx| page.try_hook(cx),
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
            .child(buttons(open.into_iter().chain(try_it).chain(save)))
            .into_any_element()
    }

    /// A hook that is tried, then what came of it.
    fn trial(&self, tried: &Try, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let line = |said: String| text("hook-tried", said).test_support().flex_1().min_w_0();
        match tried {
            Try::Runs { hook, .. } => {
                let said = match hook {
                    Some(hook) if hook.is_stopping() => t!("hook.stopping", hook = hook.name),
                    Some(hook) => t!("hook.try.runs_for", seconds = hook.seconds),
                    None => t!("hook.try.runs"),
                };
                let stop = hook
                    .as_ref()
                    .filter(|hook| !hook.is_stopping())
                    .map(|hook| {
                        let hook = hook.clone();
                        button(
                            "hook-try-stop",
                            t!("clone.stop"),
                            Look::Plain,
                            cx,
                            move |_: &mut Self, _, cx| {
                                hook.stop();
                                cx.notify();
                            },
                        )
                    });
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Spinner::new().color(theme.link))
                    .child(line(said.into_owned()))
                    .children(stop)
                    .into_any_element()
            }
            Try::Well(time) => div()
                .flex()
                .child(line(t!("hook.try.well", time = lasted(*time)).into_owned()))
                .text_color(theme.success)
                .into_any_element(),
            Try::Failed(failure) => {
                let (said, wrote) = match &failure.problem {
                    Some(GitProblem::Hook(hook)) => (tried_badly(hook), hook.said.clone()),
                    _ => (t!("hook.try.failed").into_owned(), failure.message.clone()),
                };
                let wrote = (!wrote.is_empty()).then(|| {
                    div()
                        .id("hook-tried-output")
                        .test_support()
                        .aria_label(wrote.clone())
                        .max_h(zoomed(120.))
                        .overflow_y_scroll()
                        .p_2()
                        .rounded(zoomed(skin(cx).row_radius))
                        .bg(theme.muted)
                        .font_family(code_font(cx))
                        .text_xs()
                        .child(wrote)
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().text_color(theme.danger).child(line(said)))
                    .children(wrote)
                    .into_any_element()
            }
        }
    }

    /// The form of a new hook: when it runs, then what it does.
    fn new_page(&self, new: &NewHook, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let heading = |said: Cow<'static, str>| {
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(said.into_owned())
        };
        let templates = Template::of(new.name).iter().enumerate();
        let templates: Vec<_> = templates
            .map(|(i, template)| self.template(i, *template, new, cx))
            .collect();
        let note = match new.room {
            Room::Free => None,
            Room::Lfs => Some(t!("hook.add.lfs")),
            Room::Before(_) => Some(t!("hook.add.before")),
            Room::Cut(..) => Some(t!("hook.add.cut")),
            Room::Taken => Some(t!("hook.add.taken")),
        };
        let note = note.map(|note| text("hook-room", note.into_owned()));
        let look = match new.room {
            Room::Taken => Look::Off,
            _ => Look::Main,
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading(t!("hook.add.when")))
            .child(self.moments(new, cx))
            .child(heading(t!("hook.add.template")))
            .child(div().flex().flex_wrap().gap_2().children(templates))
            .child(
                div()
                    .id("hook-script")
                    .test_support()
                    .aria_label(new.editor.read(cx).value())
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .rounded(zoomed(skin(cx).row_radius))
                    .border_1()
                    .border_color(border)
                    .child(Editor::new(&new.editor).appearance(false).h_full()),
            )
            .children(note.map(|note| note.test_support().text_color(muted)))
            .child(buttons([
                button(
                    "hook-add-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.leave_new(cx),
                ),
                button(
                    "hook-add-confirm",
                    t!("hook.add.confirm"),
                    look,
                    cx,
                    |page: &mut Self, _, cx| page.add(cx),
                ),
            ]))
            .into_any_element()
    }

    /// The moments of a new hook, two on each line.
    fn moments(&self, new: &NewHook, cx: &mut Context<Self>) -> AnyElement {
        let (muted, link) = (cx.theme().muted_foreground, cx.theme().link);
        let names = match new.shows_others {
            true => &HOOK_NAMES[USUAL..2 * USUAL],
            false => &HOOK_NAMES[..USUAL],
        };
        let cell = |id: usize, title: String, note: String, is_chosen: bool| {
            let theme = cx.theme();
            div()
                .id(("hook-moment-choice", id))
                .test_support()
                .aria_label(format!("{title}, {note}"))
                .aria_selected(is_chosen)
                .flex_1()
                .min_w_0()
                .px_3()
                .py_1()
                .rounded(zoomed(skin(cx).row_radius))
                .cursor_pointer()
                .bg(if is_chosen {
                    theme.primary.opacity(CHOSEN)
                } else {
                    theme.muted
                })
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(div().truncate().text_xs().text_color(muted).child(note))
        };
        let mut cells: Vec<AnyElement> = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let chosen = cell(i, moment(name), (*name).to_owned(), new.name == *name);
            let choose = cx.listener(move |page, _, window, cx| {
                page.choose_moment(name, window, cx);
            });
            cells.push(chosen.on_click(choose).into_any_element());
        }
        let (title, note) = match new.shows_others {
            true => (t!("hook.add.usual"), t!("hook.add.usual_note")),
            false => (t!("hook.add.others"), t!("hook.add.others_note")),
        };
        let others = cell(USUAL, title.into_owned(), note.into_owned(), false)
            .text_color(link)
            .on_click(cx.listener(|page, _, window, cx| page.show_other_moments(window, cx)));
        cells.push(others.into_any_element());
        let mut cells = cells.into_iter();
        let mut lines = Vec::new();
        while let Some(left) = cells.next() {
            lines.push(div().flex().gap_2().child(left).children(cells.next()));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(lines)
            .into_any_element()
    }

    fn template(
        &self,
        id: usize,
        template: Template,
        new: &NewHook,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let is_chosen = new.template == template;
        div()
            .id(("hook-template", id))
            .test_support()
            .aria_label(template.name())
            .aria_selected(is_chosen)
            .px_3()
            .py_1()
            .rounded_full()
            .cursor_pointer()
            .bg(if is_chosen {
                theme.primary.opacity(CHOSEN)
            } else {
                theme.muted
            })
            .on_click(cx.listener(move |page, _, window, cx| {
                page.choose_template(template, window, cx);
            }))
            .child(template.name())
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

    /// What the repository brings, in full: nothing of it runs without the consent of the user.
    fn offer_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);
        let scripts = self.offer.scripts.iter().enumerate().map(|(i, hook)| {
            let script = hook.script.clone();
            let script = script.unwrap_or_else(|| t!("hook.origin.binary").into_owned());
            let lines = script.trim_end().lines().map(|line| {
                // An empty line keeps its height.
                let line = if line.is_empty() { " " } else { line };
                div().child(line.to_owned())
            });
            div()
                .id(("hook-offered", i))
                .test_support()
                .aria_label(format!("{}\n{script}", hook.name))
                .flex_none()
                .rounded(zoomed(skin(cx).row_radius))
                .border_1()
                .border_color(border)
                .bg(theme.background)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .px_3()
                        .py_1()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(moment(&hook.name)),
                        )
                        .child(
                            div()
                                .font_family(code_font(cx))
                                .text_xs()
                                .text_color(muted)
                                .child(hook.name.clone()),
                        ),
                )
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .font_family(code_font(cx))
                        .text_xs()
                        .children(lines),
                )
        });
        let scripts: Vec<_> = scripts.collect();
        let is_husky = self.offer.is_husky;
        let says = match is_husky {
            true => t!("hook.offer.husky"),
            false => t!("hook.offer.warning"),
        };
        let has_own = self.set.as_ref().is_some_and(|set| {
            let is_file = |hook: &Hook| !matches!(hook.source, HookSource::Settings { .. });
            set.hooks.iter().any(|hook| hook.is_on && is_file(hook))
        });
        let loses = (has_own && !is_husky)
            .then(|| text("hook-offer-loses", t!("hook.offer.loses").into_owned()).test_support());
        let failure = self.failure.clone();
        let failure =
            failure.map(|said| text("hook-failure", said).test_support().text_color(danger));
        let activate = (!is_husky).then(|| {
            button(
                "hooks-activate",
                t!("hook.offer.activate"),
                Look::Main,
                cx,
                |page: &mut Self, _, cx| page.activate(cx),
            )
        });
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                text("hook-moment", t!("hook.offer.name").into_owned())
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                text("hook-effect", says.into_owned())
                    .test_support()
                    .text_color(muted),
            )
            .child(
                div()
                    .id("hooks-offered")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(scripts),
            )
            .children(loses)
            .children(failure)
            .child(buttons(activate))
            .into_any_element()
    }

    /// Asks which hooks go to the team.
    fn share_card(&self, names: &BTreeSet<String>, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let hooks = self.set.iter().flat_map(|set| &set.hooks);
        let rows = hooks.filter(|hook| hook.can_be_changed()).enumerate();
        let rows: Vec<_> = rows
            .map(|(i, hook)| {
                let (name, label) = (hook.name.clone(), moment(&hook.name));
                let is_chosen = names.contains(&name);
                let choose = cx.listener({
                    let name = name.clone();
                    move |page, chosen: &bool, _, cx| {
                        if let Some(names) = &mut page.sharing {
                            match chosen {
                                true => drop(names.insert(name.clone())),
                                false => drop(names.remove(&name)),
                            }
                            cx.notify();
                        }
                    }
                });
                div()
                    .id(("hook-share", i))
                    .test_support()
                    .aria_label(form::marked(&name, is_chosen))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Checkbox::new(("hook-share-box", i))
                                .label(label)
                                .checked(is_chosen)
                                .on_click(choose),
                        ),
                    )
                    .child(
                        div()
                            .font_family(code_font(cx))
                            .text_xs()
                            .text_color(muted)
                            .child(name),
                    )
            })
            .collect();
        let look = if names.is_empty() {
            Look::Off
        } else {
            Look::Main
        };
        let card = div()
            .id("hooks-sharing")
            .test_support()
            .w(zoomed(440.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(zoomed(skin(cx).card_radius))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(fixed_title(t!("hook.share.title")))
            .child(
                div()
                    .text_color(muted)
                    .child(t!("hook.share.text").into_owned()),
            )
            .child(div().flex().flex_col().gap_2().children(rows))
            .child(
                div()
                    .text_color(muted)
                    .child(t!("hook.share.note").into_owned()),
            )
            .child(buttons([
                button(
                    "hooks-share-cancel",
                    t!("branch.cancel"),
                    Look::Plain,
                    cx,
                    |page: &mut Self, _, cx| page.close(cx),
                ),
                button(
                    "hooks-share-confirm",
                    t!("hook.share.confirm"),
                    look,
                    cx,
                    |page: &mut Self, _, cx| page.share(cx),
                ),
            ]));
        over(card, cx).into_any_element()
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
                    |_: &mut Self, _, cx| cx.emit(HooksEvent::Closed),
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
                (Some(Shown::New), _) if let Some(new) = &self.new_hook => self.new_page(new, cx),
                (_, Some(hook)) => self.hook_page(hook, cx),
                (Some(Shown::Offer), _) => self.offer_page(cx),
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
            .children(
                self.sharing
                    .as_ref()
                    .map(|names| self.share_card(names, cx)),
            )
            .children(self.is_leaving.then(|| self.leaving(cx)));
        movable("hooks-backdrop", (), sheet, window, cx)
    }
}
