//! First launch: language, appearance and git, on one screen. All of it is in Settings too.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Context, ElementId, SharedString, TestSupportExt, Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::logo::logo;
use super::shell;
use super::theme::{change_appearance, current_appearance, skin};
use super::workspace::Workspace;
use super::zoomed;
use crate::git_choice::{
    KnownGits, change_git, current_git, find_gits, known_gits, pick_git, search_again,
};
use crate::i18n::{change_language, current_language};
use crate::settings::{Appearance, Language, Settings};

const WIDTH: f32 = 460.0;
/// Command that installs Apple's git.
const INSTALL_COMMAND: &str = "xcode-select --install";

impl Workspace {
    /// Shows the first launch screen until the user has been through it once.
    pub fn start_setup(&mut self, cx: &mut Context<Self>) {
        self.setup = !self.settings.welcomed;
        if self.setup {
            find_gits(cx);
        }
    }

    fn finish_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(git) = current_git(cx) {
            change_git(&git.path, cx);
        }
        self.settings = Settings::load(&self.settings_dir);
        self.settings.welcomed = true;
        let _ = self.settings.save(&self.settings_dir);
        self.setup = false;
        self.take_keyboard(window, cx);
        cx.notify();
    }
}

pub(super) fn render(cx: &mut Context<Workspace>) -> AnyElement {
    let theme = cx.theme();
    let (muted, primary, on_primary) = (
        shell::quiet_text(cx),
        theme.primary,
        theme.primary_foreground,
    );
    let languages = Language::ALL.map(|language| {
        choice(
            ("setup-language", language as usize),
            language.native_name(),
            current_language() == language,
            cx,
        )
        .on_click(move |_, _, cx| change_language(language, cx))
    });
    let appearances = Appearance::ALL.map(|appearance| {
        let name = t!(format!("settings.appearance.{}", appearance.code())).into_owned();
        choice(
            ("setup-appearance", appearance as usize),
            name,
            current_appearance(cx) == appearance,
            cx,
        )
        .on_click(move |_, _, cx| change_appearance(appearance, cx))
    });
    let title = |text: SharedString| div().pt_4().pb_1().text_sm().text_color(muted).child(text);
    div()
        .id("setup")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .pt(zoomed(60.))
        .pb(zoomed(40.))
        .child(
            div()
                .w(zoomed(WIDTH))
                .flex_none()
                .flex()
                .flex_col()
                .child(logo(zoomed(56.)))
                .child(div().pt_4().text_2xl().child(t!("setup.title")))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("setup.subtitle")),
                )
                .child(title(t!("settings.language.group").into()))
                .child(div().flex().gap_2().children(languages))
                .child(title(t!("settings.appearance.group").into()))
                .child(div().flex().gap_2().children(appearances))
                .child(title(t!("setup.git").into()))
                .child(git_choices(cx))
                .child(
                    div().pt_6().flex().justify_end().child(
                        div()
                            .id("setup-start")
                            .test_support()
                            .px_4()
                            .py_2()
                            .rounded(zoomed(skin(cx).row_radius))
                            .cursor_pointer()
                            .bg(primary)
                            .text_color(on_primary)
                            .on_click(cx.listener(|workspace, _, window, cx| {
                                workspace.finish_setup(window, cx)
                            }))
                            .child(t!("setup.start")),
                    ),
                ),
        )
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
    let state = if selected { " ✓" } else { "" };
    div()
        .id(id)
        .test_support()
        .aria_label(format!("{label}{state}"))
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

fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    let label = label.into();
    frame(id, label.clone(), selected, cx)
        .flex_1()
        .flex()
        .justify_center()
        .text_sm()
        .child(label)
}

fn git_choices(cx: &mut Context<Workspace>) -> AnyElement {
    let muted = shell::quiet_text(cx);
    let known = known_gits(cx);
    let list = div().flex().flex_col().gap_2().text_sm();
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
    let rows = programs.iter().enumerate().map(|(i, program)| {
        let path = program.path.clone();
        let name = format!("Git {}", program.version);
        let selected = current.as_ref() == Some(&path);
        frame(("setup-git", i), name.clone().into(), selected, cx)
            .flex()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(name).child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(path.display().to_string()),
                ),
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
            .text_sm()
            .text_color(cx.theme().danger)
            .child(text),
    )
}

/// How to install git, when there is none; Fluxio still reads repositories without it.
fn no_git(cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (link, muted) = (theme.link, theme.muted);
    let help = match cfg!(target_os = "macos") {
        true => t!("setup.no_git.macos"),
        false => t!("setup.no_git.other"),
    };
    div()
        .id("setup-no-git")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .child(help)
        .when(cfg!(target_os = "macos"), |text| {
            text.child(
                div()
                    .p_2()
                    .rounded(zoomed(skin(cx).row_radius))
                    .border(px(0.))
                    .bg(muted)
                    .font_family("Monaco")
                    .child(INSTALL_COMMAND),
            )
        })
        .child(
            div()
                .id("setup-search-again")
                .test_support()
                .cursor_pointer()
                .text_color(link)
                .on_click(|_, _, cx| search_again(cx))
                .child(t!("setup.search_again")),
        )
}
