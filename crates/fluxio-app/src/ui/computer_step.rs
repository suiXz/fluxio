//! The step of the first launch about this computer: updates, applications, menu and command.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement, Render, SharedString, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::install_menus;
use super::command_window::{CommandState, EXAMPLE, PROFILE_LINE, command_state, profile_here};
use super::settings_window::{app_row, update_mode_row};
use super::shell::failure_line;
use super::signs::Sign;
use super::theme::{code_font, skin};
use super::{form, zoomed};
use crate::command_line::{CommandLine, command_line};
use crate::host::desktop_menu::{DesktopMenu, desktop_menu};
use crate::open_with::AppKind;

/// Nothing is installed without a click; to remove it, there are the settings.
#[derive(Default)]
pub struct ComputerStep {
    /// Why the menu or the command stayed as it was.
    menu_error: Option<String>,
    command_error: Option<String>,
}

impl ComputerStep {
    fn menu_row(&self, menu: DesktopMenu, cx: &mut Context<Self>) -> AnyElement {
        let control = match menu.is_installed() {
            true => done("setup-menu-added", t!("setup.menu.added"), cx),
            false => {
                let add = cx.listener(move |step, _: &(), _, cx| {
                    step.menu_error = menu.install().err().map(|error| error.to_string());
                    cx.notify();
                });
                let name = t!("settings.menu.add");
                form::button("setup-menu", name, move |window, cx| add(&(), window, cx))
            }
        };
        let error = self.menu_error.clone();
        let error = error.map(|error| failure_line("setup-menu-failed", error, cx));
        let note = t!("settings.menu.note").into_owned().into();
        let row = form::row(t!("settings.menu.label"), Some(note), control, cx);
        with_below(row, error)
    }

    fn command_row(&self, command: &CommandLine, cx: &mut Context<Self>) -> AnyElement {
        let state = command_state(command, cx);
        let install = |name, cx: &mut Context<Self>| {
            let command = command.clone();
            let install = cx.listener(move |step, _: &(), _, cx| {
                step.command_error = command.install().err().map(|error| error.to_string());
                cx.defer(install_menus);
                cx.notify();
            });
            form::button("setup-command", name, move |window, cx| {
                install(&(), window, cx)
            })
        };
        let installed = |cx: &App| done("setup-command-done", t!("setup.command.installed"), cx);
        let (note, control, below) = match state {
            CommandState::Misplaced => (
                t!("command.misplaced.text"),
                form::button_off("setup-command-off", t!("command.offer.button")),
                None,
            ),
            CommandState::Foreign => {
                let path = command.link().display().to_string();
                // Looks again: the file may have been moved meanwhile.
                let again = cx.listener(|_, _: &(), _, cx| cx.notify());
                let button =
                    form::button("setup-command-again", t!("update.again"), move |w, cx| {
                        again(&(), w, cx)
                    });
                (t!("command.foreign.text", path = path), button, None)
            }
            CommandState::Offer { replaces } => (
                match replaces {
                    true => t!("command.offer.replaces"),
                    false => t!("settings.command.note"),
                },
                install(t!("command.offer.button"), cx),
                None,
            ),
            CommandState::Done => (
                t!("command.done.text"),
                installed(cx),
                Some(line(EXAMPLE, None, cx)),
            ),
            CommandState::OutOfPath => {
                let copy = form::button("setup-command-copy", t!("command.copy"), |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(PROFILE_LINE.into()));
                });
                (
                    t!("command.path.text", file = profile_here(cx)),
                    installed(cx),
                    Some(line(PROFILE_LINE, Some(copy), cx)),
                )
            }
        };
        let error = self.command_error.clone();
        let error = error.map(|error| failure_line("setup-command-failed", error, cx));
        let note = SharedString::from(note.into_owned());
        let row = form::row(t!("settings.command.label"), Some(note), control, cx);
        with_below(row, below.into_iter().chain(error))
    }
}

impl Render for ComputerStep {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let apps = [
            (
                AppKind::Editor,
                "settings-editor",
                t!("settings.apps.editor"),
                t!("setup.editor.note"),
            ),
            (
                AppKind::Terminal,
                "settings-terminal",
                t!("settings.apps.terminal"),
                t!("setup.terminal.note"),
            ),
        ]
        .map(|(kind, id, title, note)| {
            let [title, note] = [title, note].map(|text| SharedString::from(text.into_owned()));
            app_row(kind, id, title, Some(note), cx)
        });
        let menu = desktop_menu(cx).map(|menu| self.menu_row(menu, cx));
        let command = command_line(cx).map(|command| self.command_row(&command, cx));
        let boxes = [
            update_mode_row(cx).into_iter().collect::<Vec<_>>(),
            apps.into(),
            menu.into_iter().chain(command).collect(),
        ];
        let boxes = boxes.into_iter().filter(|rows| !rows.is_empty());
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(boxes.map(|rows| form::rows(rows, cx)))
    }
}

/// A row, and what it says under its whole width.
fn with_below(row: AnyElement, below: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    let below = below
        .into_iter()
        .map(|below| div().px_4().pb_3().child(below));
    div().child(row).children(below).into_any_element()
}

/// Takes the place of the button once its work is done.
fn done(id: &'static str, text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex()
        .items_center()
        .gap_2()
        .text_color(cx.theme().success)
        .child(Sign::Check.sized(14.))
        .child(text)
        .into_any_element()
}

/// Something to type in a terminal.
fn line(text: &'static str, button: Option<AnyElement>, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(cx.theme().muted)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(code_font(cx))
                .child(text),
        )
        .children(button)
        .into_any_element()
}
