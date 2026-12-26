//! The terminal of a repository, in a panel under the graph.

use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, CursorStyle, DispatchPhase, Entity, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Subscription, TestSupportExt, Window,
    canvas, div, prelude::*, px,
};
use rust_i18n::t;

use super::actions::ToggleTerminal;
use super::branch_actions::{Look, Prompt, button as card_button, buttons, title};
use super::file_editor::Then;
use super::repo_view::RepoView;
use super::search_bar::tip;
use super::terminal_drawing::paper;
use super::terminal_view::{Ended, TerminalView};
use super::theme::skin;
use super::{icons, zoomed};
use crate::open_with::{AppKind, current_app};
use crate::settings::Settings;

const FIRST_HEIGHT: f32 = 270.0;
const MIN_HEIGHT: f32 = 90.0;
/// The most it takes of the window: the graph stays in view.
const MOST: f32 = 0.7;
const BAR: f32 = 36.0;
const TAB: f32 = 26.0;
/// Height that takes the mouse, around the edge.
const HANDLE: f32 = 8.0;
const LINE: f32 = 2.0;

/// The panel, closed at first: a repository starts nothing by itself.
pub(super) struct TerminalPanel {
    /// Kept while the panel is closed: what runs in it goes on.
    terminal: Option<(Entity<TerminalView>, Subscription)>,
    shown: bool,
    /// At 100 % zoom.
    height: f32,
    drag: Option<Drag>,
}

/// The edge being dragged.
#[derive(Clone, Copy)]
struct Drag {
    from_y: Pixels,
    from_height: f32,
}

/// Asks before stopping a command.
pub struct RunningPrompt {
    /// Done once the command may be stopped.
    then: Then,
}

impl TerminalPanel {
    pub fn new(settings: &Settings) -> Self {
        Self {
            terminal: None,
            shown: false,
            height: settings.terminal_height.unwrap_or(FIRST_HEIGHT),
            drag: None,
        }
    }
}

impl RepoView {
    /// The terminal on screen.
    pub fn shown_terminal(&self) -> Option<&Entity<TerminalView>> {
        let terminal = self.terminal.terminal.as_ref();
        terminal
            .filter(|_| self.terminal.shown)
            .map(|(terminal, _)| terminal)
    }

    /// Whether closing this repository would stop a command.
    pub fn runs_a_command(&self, cx: &App) -> bool {
        let terminal = self.terminal.terminal.as_ref();
        terminal.is_some_and(|(terminal, _)| terminal.read(cx).is_busy())
    }

    /// Opens the panel, and its shell the first time, or closes the panel.
    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.terminal.shown {
            true => self.close_terminal(cx),
            false => self.open_terminal(window, cx),
        }
    }

    /// The shortcut also brings the keyboard to an open terminal.
    pub(super) fn on_toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown_terminal();
        match shown.is_some_and(|terminal| terminal.read(cx).focus.is_focused(window)) {
            true => self.close_terminal(cx),
            false => self.open_terminal(window, cx),
        }
    }

    fn open_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An empty repository has nothing to show it under.
        if self.is_blank() {
            return;
        }
        let folder = self.path().to_owned();
        let (terminal, _) = self.terminal.terminal.get_or_insert_with(|| {
            let terminal = cx.new(|cx| TerminalView::new(folder, window, cx));
            let ended = cx.subscribe(&terminal, |view, _, _: &Ended, cx| {
                view.terminal.terminal = None;
                view.close_terminal(cx);
            });
            (terminal, ended)
        });
        let focus = terminal.read(cx).focus.clone();
        self.terminal.shown = true;
        self.refocus = false;
        focus.focus(window, cx);
        cx.notify();
    }

    fn close_terminal(&mut self, cx: &mut Context<Self>) {
        self.terminal.drag = None;
        if std::mem::take(&mut self.terminal.shown) {
            self.refocus = true;
            cx.notify();
        }
    }

    /// Asks before stopping a command; `then` goes on once the user agrees.
    pub(super) fn ask_stop_command(&mut self, then: Then, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Running(RunningPrompt { then }));
        cx.notify();
    }

    pub fn stop_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Running(prompt)) = self.prompt.take() else {
            return;
        };
        self.terminal.terminal = None;
        self.close_terminal(cx);
        cx.notify();
        (prompt.then)(self, window, cx);
    }

    fn drag_terminal(&mut self, y: Pixels, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.terminal.drag else {
            return;
        };
        let zoom = px(self.zoom());
        let most = (window.viewport_size().height * MOST / zoom).max(MIN_HEIGHT);
        let height = drag.from_height + (drag.from_y - y) / zoom;
        self.terminal.height = height.clamp(MIN_HEIGHT, most).round();
        cx.notify();
    }

    fn drop_terminal(&mut self, cx: &mut Context<Self>) {
        if self.terminal.drag.take().is_some() {
            let height = Some(self.terminal.height);
            self.change_settings(|settings| settings.terminal_height = height, cx);
            cx.notify();
        }
    }
}

/// The panel, when it is open.
pub(super) fn render(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let terminal = view.shown_terminal()?.clone();
    let panel = div()
        .id("terminal-panel")
        .test_support()
        .relative()
        .flex_none()
        .h(zoomed(view.terminal.height))
        .max_h(gpui_kit::relative(MOST))
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(cx.theme().border)
        .bg(paper(cx))
        .child(bar(view, &terminal, cx))
        .child(div().flex_1().min_h_0().child(terminal))
        .child(edge(view, cx))
        .children(tracker(view, cx));
    Some(panel.into_any_element())
}

fn bar(
    view: &RepoView,
    terminal: &Entity<TerminalView>,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let name = SharedString::from(terminal.read(cx).name());
    let radius = zoomed(skin(cx).row_radius);
    let external = current_app(AppKind::Terminal, cx).map(|app| {
        let label = t!("file_menu.open_in", name = app.name).into_owned();
        let folder = view.path().to_owned();
        bar_button("terminal-external", label.clone(), cx)
            .px_2()
            .on_click(move |_, _, cx| app.open(&folder, cx))
            .child(label)
    });
    div()
        .flex_none()
        .h(zoomed(BAR))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .child(
            div()
                .id("terminal-tab")
                .test_support()
                .aria_label(name.clone())
                .h(zoomed(TAB))
                .px(zoomed(10.))
                .flex()
                .items_center()
                .rounded(radius)
                .bg(cx.theme().accent)
                .child(name),
        )
        .child(div().flex_1())
        .children(external)
        .child(
            bar_button("terminal-close", t!("terminal.close").into_owned(), cx)
                .w(zoomed(TAB))
                .justify_center()
                .tooltip(tip(t!("terminal.close").into_owned().into()))
                .on_click(cx.listener(|view, _, _, cx| view.close_terminal(cx)))
                .child(Icon::new(icons::CLOSE).xsmall()),
        )
}

fn bar_button(
    id: &'static str,
    label: String,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let theme = cx.theme();
    let (hover, ink) = (theme.list_hover, theme.foreground);
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .h(zoomed(TAB))
        .flex()
        .flex_none()
        .items_center()
        .rounded(zoomed(skin(cx).row_radius))
        .text_color(theme.muted_foreground)
        .cursor_pointer()
        .hover(move |button| button.bg(hover).text_color(ink))
}

/// The top edge: a drag moves it, a double click gives the first height back.
fn edge(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement + use<> {
    let color = cx.theme().primary;
    let is_dragged = view.terminal.drag.is_some();
    div()
        .id("terminal-edge")
        .test_support()
        .group("terminal-edge")
        .absolute()
        .top(zoomed(-HANDLE / 2.0))
        .left_0()
        .w_full()
        .h(zoomed(HANDLE))
        .flex()
        .flex_col()
        .justify_center()
        .cursor_row_resize()
        .child(
            div()
                .w_full()
                .h(zoomed(LINE))
                .when(is_dragged, |line| line.bg(color))
                .group_hover("terminal-edge", move |line| line.bg(color)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                view.terminal.drag = Some(Drag {
                    from_y: event.position.y,
                    from_height: view.terminal.height,
                });
                if event.click_count == 2 {
                    view.terminal.height = FIRST_HEIGHT;
                    view.drop_terminal(cx);
                }
                cx.notify();
            }),
        )
}

/// Follows the mouse everywhere in the window while the edge is dragged.
fn tracker(view: &RepoView, cx: &mut Context<RepoView>) -> Option<impl IntoElement + use<>> {
    view.terminal.drag?;
    let entity = cx.entity().downgrade();
    let layer = canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            window.set_window_cursor_style(CursorStyle::ResizeRow);
            let moved = entity.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = moved.update(cx, |view, cx| match event.pressed_button {
                    Some(MouseButton::Left) => view.drag_terminal(event.position.y, window, cx),
                    // The button was released out of the window.
                    _ => view.drop_terminal(cx),
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let _ = entity.update(cx, |view, cx| view.drop_terminal(cx));
                }
            });
        },
    );
    Some(layer.absolute().top_0().left_0().size_full())
}

pub(super) fn running_card<E: ParentElement>(card: E, cx: &Context<RepoView>) -> E {
    let text = t!("terminal.stop.text").into_owned();
    card.child(title(t!("terminal.stop.title").into_owned()))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(text.clone())
                .child(text),
        )
        .child(buttons([
            card_button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view: &mut RepoView, _, cx| view.close_prompt(cx),
            ),
            card_button(
                "prompt-confirm",
                t!("terminal.stop.confirm"),
                Look::Danger,
                cx,
                |view, window, cx| view.stop_command(window, cx),
            ),
        ]))
}
