//! Installs or removes the `fluxio` command, for the terminal.

use std::borrow::Cow;
use std::path::Path;

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, ClipboardItem, Context, FocusHandle, TestSupportExt, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::{CloseTab, CloseWindow, install_menus};
use super::app_window;
use super::theme::skin;
use super::zoomed;
use crate::command_line::{CommandLine, Installed, command_line, profile};
use crate::git_choice::{find_gits, terminal_finds};

/// What the user adds to their profile when the terminal does not look in the folder.
pub const PROFILE_LINE: &str = "export PATH=\"$HOME/.local/bin:$PATH\"";

/// What the command is typed with, to show it.
pub(super) const EXAMPLE: &str = "fluxio ~/Projects/demo";

/// The file to add it to.
pub(super) fn profile_here(cx: &App) -> &'static str {
    let shell = std::env::var_os("SHELL").unwrap_or_default();
    profile(Path::new(&shell), cx.platform_info().os)
}

pub fn open_command(cx: &mut App) {
    app_window::show(
        || t!("command.title").into(),
        size(px(520.), px(300.)),
        app_window::Frame::System,
        CommandView::new,
        cx,
    );
}

/// Where the command is on this computer, or why it cannot be there.
pub(super) enum CommandState {
    Misplaced,
    Foreign,
    Offer {
        replaces: bool,
    },
    Done,
    /// Installed, in a folder where the terminal does not look.
    OutOfPath,
}

pub(super) fn command_state(command: &CommandLine, cx: &App) -> CommandState {
    match command.installed() {
        Installed::ThisApp if terminal_finds(command.folder(), cx) == Some(false) => {
            CommandState::OutOfPath
        }
        Installed::ThisApp => CommandState::Done,
        _ if command.is_app_misplaced() => CommandState::Misplaced,
        Installed::Foreign => CommandState::Foreign,
        Installed::Nothing => CommandState::Offer { replaces: false },
        Installed::OtherApp => CommandState::Offer { replaces: true },
    }
}

/// What the window says.
enum Step {
    Remove,
    State(CommandState),
}

pub struct CommandView {
    focus: FocusHandle,
    just_installed: bool,
    error: Option<String>,
}

impl CommandView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // The same search gives the folders of the terminal.
        find_gits(cx);
        Self {
            focus,
            just_installed: false,
            error: None,
        }
    }

    fn step(&self, command: &CommandLine, cx: &App) -> Step {
        match command.installed() {
            Installed::ThisApp if !self.just_installed => Step::Remove,
            _ => Step::State(command_state(command, cx)),
        }
    }

    fn install(&mut self, command: &CommandLine, cx: &mut Context<Self>) {
        self.error = command.install().err().map(|error| error.to_string());
        self.just_installed = self.error.is_none();
        cx.defer(install_menus);
        cx.notify();
    }

    fn remove(&mut self, command: &CommandLine, window: &mut Window, cx: &mut Context<Self>) {
        self.error = command.remove().err().map(|error| error.to_string());
        cx.defer(install_menus);
        match self.error {
            Some(_) => cx.notify(),
            None => window.remove_window(),
        }
    }
}

impl Render for CommandView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&t!("command.title"));
        let command = command_line(cx);
        let step = command.as_ref().map(|command| self.step(command, cx));
        let theme = cx.theme();
        let (border, danger, primary, on_primary, code) = (
            theme.border,
            theme.danger,
            theme.primary,
            theme.primary_foreground,
            theme.muted,
        );
        let button = |id: &'static str, text: Cow<'static, str>, main: bool| {
            div()
                .id(id)
                .test_support()
                .px_3()
                .py_1()
                .rounded(zoomed(skin(cx).row_radius))
                .border_1()
                .border_color(if main { primary } else { border })
                .when(main, |button| button.bg(primary).text_color(on_primary))
                .cursor_pointer()
                .child(text.into_owned())
        };
        let close = |text| {
            button("command-close", text, false).on_click(|_, window, _| window.remove_window())
        };
        let example = |text: &'static str| {
            div()
                .px_3()
                .py_2()
                .rounded(zoomed(skin(cx).row_radius))
                .bg(code)
                .font_family(cx.theme().mono_font_family.clone())
                .child(text)
        };
        let place = command
            .as_ref()
            .map(|command| command.link().display().to_string())
            .unwrap_or_default();
        let (title, texts, shown, buttons) = match step {
            None | Some(Step::State(CommandState::Misplaced)) => (
                t!("command.misplaced.title"),
                vec![t!("command.misplaced.text")],
                None,
                vec![close(t!("command.close"))],
            ),
            Some(Step::State(CommandState::Foreign)) => (
                t!("command.foreign.title"),
                vec![t!("command.foreign.text", path = place)],
                None,
                vec![close(t!("command.close"))],
            ),
            Some(Step::State(CommandState::Offer { replaces })) => {
                let mut texts = vec![t!("command.offer.text"), t!("command.offer.place")];
                if replaces {
                    texts.push(t!("command.offer.replaces"));
                }
                let install = cx.listener(|view, _, _, cx| {
                    if let Some(command) = command_line(cx) {
                        view.install(&command, cx);
                    }
                });
                (
                    t!("command.offer.title"),
                    texts,
                    Some(example(EXAMPLE)),
                    vec![
                        close(t!("command.cancel")),
                        button("command-install", t!("command.offer.button"), true)
                            .on_click(install),
                    ],
                )
            }
            Some(Step::Remove) => {
                let remove = cx.listener(|view, _, window, cx| {
                    if let Some(command) = command_line(cx) {
                        view.remove(&command, window, cx);
                    }
                });
                (
                    t!("command.remove.title"),
                    vec![t!("command.remove.text", path = place)],
                    None,
                    vec![
                        close(t!("command.cancel")),
                        button("command-remove", t!("command.remove.button"), true)
                            .on_click(remove),
                    ],
                )
            }
            Some(Step::State(CommandState::Done)) => (
                t!("command.done.title"),
                vec![t!("command.done.text")],
                Some(example(EXAMPLE)),
                vec![close(t!("command.close"))],
            ),
            Some(Step::State(CommandState::OutOfPath)) => (
                t!("command.path.title"),
                vec![
                    t!("command.path.text", file = profile_here(cx)),
                    t!("command.path.untouched"),
                ],
                Some(example(PROFILE_LINE)),
                vec![
                    button("command-copy", t!("command.copy"), true).on_click(|_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(PROFILE_LINE.into()));
                    }),
                    close(t!("command.close")),
                ],
            ),
        };
        let mut texts = texts.into_iter().map(Cow::into_owned);
        div()
            .id("command-window")
            .size_full()
            .track_focus(&self.focus)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &CloseTab, window, _| window.remove_window())
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .text_sm()
            .child(
                div()
                    .id("command-step")
                    .test_support()
                    .aria_label(title.to_string())
                    .text_lg()
                    .child(title.to_string()),
            )
            .children(texts.next())
            .children(shown)
            .children(texts)
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_color(danger).child(error)),
            )
            .child(div().flex_1())
            .child(div().flex().justify_end().gap_2().children(buttons))
    }
}
