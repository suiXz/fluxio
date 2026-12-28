//! First launch: language, style, git, this computer and a first repository, one step at a time.

use std::borrow::Cow;
use std::rc::Rc;

use fluxio_git::programs::is_bundled;
use gpui_kit::assets::IconName;
use gpui_kit::component::slider::SliderState;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, EventEmitter, FocusHandle,
    FontWeight, Global, KeyDownEvent, OperatingSystem, SharedString, TestSupportExt, WeakEntity,
    Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::auto_fetch;
use super::computer_step::ComputerStep;
use super::form;
use super::identity_form::{IdentityForm, IdentityTyped};
use super::logo::logo;
use super::settings_window::{appearance_row, transparency_row, transparency_slider};
use super::shell;
use super::theme::{code_font, skin};
use super::theme_picker::themes;
use super::workspace::{Workspace, open_workspace_window};
use super::{icons, zoomed};
use crate::git_choice::{
    KnownGits, change_git, current_git, find_gits, known_gits, pick_git, search_again,
};
use crate::i18n::{change_language, current_language};
use crate::settings::{AutoFetch, Language, Settings, settings_dir};
use crate::updates::updates;

const WIDTH: f32 = 640.0;
/// Command that installs Apple's git.
const INSTALL_ON_MAC: &str = "xcode-select --install";
/// The one that git's own site gives for Windows.
const INSTALL_ON_WINDOWS: &str = "winget install --id Git.Git -e --source winget";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Language,
    Style,
    Git,
    Computer,
    Repository,
}

impl Step {
    const ALL: [Step; 5] = [
        Step::Language,
        Step::Style,
        Step::Git,
        Step::Computer,
        Step::Repository,
    ];

    /// Its title, and the sentence under it.
    fn texts(self) -> [SharedString; 2] {
        let texts = match self {
            Step::Language => [t!("setup.language.title"), t!("setup.language.text")],
            Step::Style => [t!("setup.style.title"), t!("setup.style.text")],
            Step::Git => [t!("setup.git.title"), t!("setup.git.text")],
            Step::Computer => [t!("setup.computer.title"), t!("setup.computer.text")],
            Step::Repository => [t!("setup.repository.title"), t!("setup.repository.text")],
        };
        texts.map(|text| text.into_owned().into())
    }
}

/// What the user does once the steps are over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupEnd {
    Open,
    Clone,
    Create,
    Later,
}

pub struct SetupView {
    focus: FocusHandle,
    step: Step,
    slider: Entity<SliderState>,
    identity: Entity<IdentityForm>,
    computer: Entity<ComputerStep>,
    /// The choice for the automatic fetch, kept once the steps are over.
    auto_fetch: AutoFetch,
    /// Git is writing the name and the email address.
    saving: bool,
}

impl EventEmitter<SetupEnd> for SetupView {}

/// The workspace used last, where the steps are shown again.
struct LastWorkspace(WeakEntity<Workspace>);

impl Global for LastWorkspace {}

/// Shows the steps again, over the tabs of the window used last.
pub fn show_setup_again(cx: &mut App) {
    let last = cx.try_global::<LastWorkspace>();
    let last = last.and_then(|last| last.0.upgrade());
    if last.is_some_and(|workspace| show_in(&workspace, cx)) {
        return;
    }
    let opening = open_workspace_window(settings_dir(cx), None, cx);
    cx.spawn(async move |cx| {
        if let Ok((_, workspace)) = opening.await {
            cx.update(|cx| show_in(&workspace, cx));
        }
    })
    .detach();
}

/// Whether the workspace still has a window.
fn show_in(workspace: &Entity<Workspace>, cx: &mut App) -> bool {
    let handle = workspace.read(cx).window;
    let shown = handle.update(cx, |_, window, cx| {
        window.activate_window();
        workspace.update(cx, |workspace, cx| workspace.show_setup(window, cx));
    });
    shown.is_ok()
}

impl Workspace {
    /// Shows the steps until the user has been through them once.
    pub fn start_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(LastWorkspace(cx.entity().downgrade()));
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                cx.set_global(LastWorkspace(cx.entity().downgrade()));
            }
        })
        .detach();
        if !self.settings.welcomed {
            self.show_setup(window, cx);
        }
    }

    fn show_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_some() {
            return;
        }
        let view = cx.new(|cx| SetupView::new(window, cx));
        let end = cx.subscribe_in(&view, window, |workspace, _, end: &SetupEnd, window, cx| {
            workspace.finish_setup(window, cx);
            match end {
                SetupEnd::Open => workspace.prompt_open(window, cx),
                SetupEnd::Clone => workspace.ask_clone(window, cx),
                SetupEnd::Create => workspace.ask_new_repo(None, window, cx),
                SetupEnd::Later => {}
            }
        });
        self.palette = None;
        self.setup = Some((view, end));
        cx.notify();
    }

    fn finish_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The git of the app gives way to one installed later, unless it was chosen.
        if let Some(git) = current_git(cx).filter(|git| !is_bundled(&git.path)) {
            change_git(&git.path, cx);
        }
        let chosen = self
            .setup
            .as_ref()
            .map(|(view, _)| view.read(cx).auto_fetch);
        self.change_settings(
            |settings| {
                settings.welcomed = true;
                settings.auto_fetch = chosen.unwrap_or(settings.auto_fetch);
                settings.auto_fetch_told = true;
            },
            cx,
        );
        self.setup = None;
        // Nothing was looked for before the user could choose.
        if let Some(updates) = updates(cx) {
            updates.update(cx, |updates, cx| updates.look_daily(cx));
        }
        self.take_keyboard(window, cx);
        cx.notify();
    }
}

impl SetupView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        find_gits(cx);
        let identity = cx.new(|cx| IdentityForm::new(window, cx));
        cx.observe(&identity, |_, _, cx| cx.notify()).detach();
        let settings = Settings::load(&settings_dir(cx));
        cx.subscribe_in(
            &identity,
            window,
            |view, _, _: &IdentityTyped, window, cx| view.next(window, cx),
        )
        .detach();
        Self {
            focus,
            step: Step::Language,
            slider: transparency_slider(cx),
            identity,
            computer: cx.new(|_| ComputerStep::default()),
            auto_fetch: match settings.welcomed {
                true => settings.auto_fetch,
                false => AutoFetch::PROPOSED,
            },
            saving: false,
        }
    }

    fn show(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        // The field that had the keyboard may be gone.
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Goes on, once git has the name and the email address it lacked.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.step {
            Step::Language => Step::Style,
            Step::Style => Step::Git,
            Step::Git if self.identity.read(cx).is_needed() => return self.sign(window, cx),
            Step::Git => Step::Computer,
            Step::Computer => Step::Repository,
            Step::Repository => return,
        };
        self.show(next, window, cx);
    }

    fn sign(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        let saved = self.identity.update(cx, |form, cx| form.save(cx));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.saving = false;
                // The user may have gone back meanwhile.
                if saved && view.step == Step::Git {
                    view.show(Step::Computer, window, cx);
                }
            });
        })
        .detach();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.step as usize).saturating_sub(1);
        self.show(Step::ALL[before], window, cx);
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.step {
            Step::Language => languages(cx),
            Step::Style => {
                let mut rows = vec![appearance_row(cx)];
                rows.extend(shell::shows_desktop(cx).then(|| transparency_row(&self.slider, cx)));
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(themes(cx))
                    .child(form::rows(rows, cx))
                    .into_any_element()
            }
            Step::Git => {
                let signs = self.identity.read(cx).is_needed();
                let muted = cx.theme().muted_foreground;
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(git_choices(cx))
                    .child(form::rows(vec![self.auto_fetch_row(cx)], cx))
                    .when(signs, |step| {
                        step.child(
                            div()
                                .id("setup-identity")
                                .test_support()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(t!("setup.identity.title")),
                                        )
                                        .child(
                                            div()
                                                .text_color(muted)
                                                .child(t!("setup.identity.text")),
                                        ),
                                )
                                .child(self.identity.clone()),
                        )
                    })
                    .into_any_element()
            }
            Step::Computer => self.computer.clone().into_any_element(),
            Step::Repository => {
                let [open, clone, create] = [
                    ("open", icons::OPEN_REPO, SetupEnd::Open),
                    ("clone", icons::REMOTE, SetupEnd::Clone),
                    ("create", icons::NEW_TAB, SetupEnd::Create),
                ]
                .map(|(name, icon, end)| start(name, icon, end, cx));
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children([open, clone, create])
                    .into_any_element()
            }
        }
    }

    fn auto_fetch_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let choose = move |i: usize, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |view, cx| {
                view.auto_fetch = AutoFetch::ALL[i];
                cx.notify();
            });
        };
        let control = auto_fetch::choices(self.auto_fetch, Rc::new(choose), cx);
        let note = t!("auto_fetch.note").into_owned().into();
        form::row(t!("auto_fetch.label"), Some(note), control, cx)
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (ink, quiet) = (cx.theme().foreground, shell::quiet_text(cx));
        let last = self.step == Step::Repository;
        let dots = Step::ALL.map(|step| {
            let here = step == self.step;
            div()
                .h(zoomed(8.))
                .w(zoomed(if here { 26. } else { 8. }))
                .rounded_full()
                .bg(ink.opacity(if here { 1. } else { 0.2 }))
        });
        let position = t!(
            "setup.position",
            step = self.step as usize + 1,
            count = Step::ALL.len()
        );
        div()
            .flex_none()
            .h(zoomed(64.))
            .px_6()
            .flex()
            .items_center()
            .child(div().flex_1().flex().when(!last, |side| {
                side.child(
                    div()
                        .id("setup-skip")
                        .test_support()
                        .cursor_pointer()
                        .text_color(quiet)
                        .hover(move |d| d.text_color(ink))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.show(Step::Repository, window, cx)
                        }))
                        .child(t!("setup.skip")),
                )
            }))
            .child(
                div()
                    .id("setup-step")
                    .test_support()
                    .aria_label(position.into_owned())
                    .flex()
                    .gap_2()
                    .children(dots),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(self.step != Step::Language, |side| {
                        side.child(
                            button("setup-back", t!("setup.back"), false, cx)
                                .on_click(cx.listener(|view, _, window, cx| view.back(window, cx))),
                        )
                    })
                    .child(match last {
                        true => button("setup-later", t!("setup.later"), true, cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SetupEnd::Later))),
                        false => button("setup-next", t!("setup.next"), true, cx)
                            .on_click(cx.listener(|view, _, window, cx| view.next(window, cx))),
                    }),
            )
    }
}

impl Render for SetupView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = skin(cx);
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let background = cx.theme().background;
        let [title, mut text] = self.step.texts();
        if self.step == Step::Git && known_gits(cx).only_bundled() {
            text = t!("setup.only_bundled").into_owned().into();
        }
        div()
            .id("setup")
            .test_support()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && view.focus.is_focused(window) {
                    view.next(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .text_size(zoomed(look.text))
            .child(
                div()
                    .id(("setup-page", self.step as usize))
                    .flex_1()
                    .min_h_0()
                    .mx(zoomed(look.gutter))
                    .mt(zoomed(look.gutter))
                    .overflow_y_scroll()
                    .rounded(zoomed(look.pane_radius))
                    .border_1()
                    .border_color(border)
                    .bg(background)
                    .flex()
                    .flex_col()
                    .items_center()
                    .p(zoomed(40.))
                    .child(
                        div()
                            .w_full()
                            .max_w(zoomed(WIDTH))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_6()
                            .when(self.step == Step::Language, |page| {
                                page.child(logo(zoomed(72.)))
                            })
                            .child(
                                div()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .id("setup-text")
                                            .test_support()
                                            .aria_label(text.clone())
                                            .pt_1()
                                            .text_color(muted)
                                            .child(text),
                                    ),
                            )
                            .child(self.content(cx)),
                    ),
            )
            .child(self.footer(cx))
    }
}

fn button(
    id: &'static str,
    name: impl Into<SharedString>,
    main: bool,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    let theme = cx.theme();
    let (background, text) = match main {
        true => (theme.primary, theme.primary_foreground),
        false => (theme.foreground.opacity(0.1), theme.foreground),
    };
    div()
        .id(id)
        .test_support()
        .px_4()
        .py_2()
        .rounded(zoomed(skin(cx).button_radius))
        .cursor_pointer()
        .font_weight(FontWeight::MEDIUM)
        .bg(background)
        .text_color(text)
        .child(name.into())
}

fn languages(cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let boxes = Language::ALL.map(|language| {
        let name = language.native_name();
        let selected = current_language() == language;
        frame(
            ("setup-language", language as usize),
            name.into(),
            selected,
            cx,
        )
        .flex_1()
        .py_4()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
        .child(
            div()
                .text_color(muted)
                .child(t!("setup.interface", locale = language.code())),
        )
        .on_click(move |_, _, cx| change_language(language, cx))
    });
    div().flex().gap_3().children(boxes).into_any_element()
}

/// A way to get a first repository.
fn start(
    name: &'static str,
    icon: IconName,
    end: SetupEnd,
    cx: &mut Context<SetupView>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, primary, on_primary) = (
        theme.muted_foreground,
        theme.primary,
        theme.primary_foreground,
    );
    let title: SharedString = t!(format!("setup.{name}.title")).into_owned().into();
    let text = t!(format!("setup.{name}.text")).into_owned();
    let radius = skin(cx).row_radius;
    frame(
        ElementId::Name(format!("setup-{name}").into()),
        title.clone(),
        false,
        cx,
    )
    .flex()
    .items_center()
    .gap_4()
    .py_3()
    .child(
        div()
            .flex_none()
            .size(zoomed(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(zoomed(radius))
            .bg(primary)
            .text_color(on_primary)
            .child(Icon::new(icon).small()),
    )
    .child(
        div()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_color(muted).child(text)),
    )
    .on_click(cx.listener(move |_, _, _, cx| cx.emit(end)))
    .into_any_element()
}

/// A box to click, marked when it is the current choice.
fn frame(
    id: impl Into<ElementId>,
    label: SharedString,
    selected: bool,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    let theme = cx.theme();
    let (border, hover) = (theme.border, theme.list_hover);
    let (active, primary) = (theme.list_active, theme.primary);
    div()
        .id(id)
        .test_support()
        .aria_label(form::marked(&label, selected))
        .px_3()
        .py_2()
        .rounded(zoomed(skin(cx).row_radius))
        .border_1()
        .cursor_pointer()
        .map(|frame| match selected {
            true => frame.border_color(primary).bg(active),
            false => frame.border_color(border).hover(move |d| d.bg(hover)),
        })
}

fn git_choices(cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let known = known_gits(cx);
    let list = div().flex().flex_col().gap_2();
    let Some(programs) = known.programs() else {
        return list
            .child(
                div()
                    .id("setup-searching")
                    .test_support()
                    .text_color(muted)
                    .child(t!("setup.searching")),
            )
            .into_any_element();
    };
    let current = current_git(cx).map(|git| git.path);
    let lfs = known_gits(cx).lfs().is_some_and(|lfs| lfs.is_bundled);
    let rows = programs.iter().enumerate().map(|(i, program)| {
        let path = program.path.clone();
        let name = format!("Git {}", program.version);
        let selected = current.as_ref() == Some(&path);
        let place = match is_bundled(&path) {
            true if lfs => t!("setup.bundled_with_lfs").into_owned(),
            true => t!("setup.bundled").into_owned(),
            false => path.display().to_string(),
        };
        frame(("setup-git", i), name.clone().into(), selected, cx)
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(name)
                    .child(div().truncate().text_xs().text_color(muted).child(place)),
            )
            .when(known.is_terminal(program), |row| {
                row.child(
                    div()
                        .id("setup-terminal-git")
                        .test_support()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("setup.terminal_git")),
                )
            })
            .on_click(move |_, _, cx| change_git(&path, cx))
    });
    let rows: Vec<_> = rows.collect();
    list.when(rows.is_empty(), |list| list.child(no_git(cx)))
        .children(rows)
        .child(
            frame(
                "setup-other-git",
                t!("settings.apps.other").into(),
                false,
                cx,
            )
            .on_click(|_, _, cx| pick_git(cx))
            .child(t!("settings.apps.other")),
        )
        .children(refused(&known, cx))
        .into_any_element()
}

/// Says that the file the user picked is not git.
pub(super) fn refused(known: &KnownGits, cx: &App) -> Option<impl IntoElement> {
    let path = known.refused.as_ref()?.display().to_string();
    let text = t!("setup.not_git", path = path).into_owned();
    Some(
        div()
            .id("not-git")
            .test_support()
            .aria_label(text.clone())
            .text_color(cx.theme().danger)
            .child(text),
    )
}

/// How to install git, when there is none; Fluxio still reads repositories without it.
fn no_git(cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (link, muted) = (theme.link, theme.muted);
    let (help, command) = match cx.platform_info().os {
        OperatingSystem::Mac => (t!("setup.no_git.mac"), Some(INSTALL_ON_MAC)),
        OperatingSystem::Windows => (t!("setup.no_git.windows"), Some(INSTALL_ON_WINDOWS)),
        _ => (t!("setup.no_git.linux"), None),
    };
    let action = move |id: &'static str, text: Cow<'static, str>| {
        div()
            .id(id)
            .test_support()
            .cursor_pointer()
            .text_color(link)
            .child(text)
    };
    div()
        .id("setup-no-git")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .child(help)
        .children(command.map(|command| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .rounded(zoomed(skin(cx).row_radius))
                .border(px(0.))
                .bg(muted)
                .child(
                    div()
                        .id("setup-install-git")
                        .test_support()
                        .aria_label(command)
                        .flex_1()
                        .min_w_0()
                        .font_family(code_font(cx))
                        .child(command),
                )
                .child(action("setup-copy-install", t!("edit_menu.copy")).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
                    },
                ))
        }))
        .child(
            action("setup-search-again", t!("setup.search_again"))
                .on_click(|_, _, cx| search_again(cx)),
        )
}
