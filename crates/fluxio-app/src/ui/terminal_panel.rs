//! The terminals of a repository and the journal of its git commands, in a panel under the graph.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Context, CursorStyle, DispatchPhase, Entity, EntityId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Subscription,
    TestSupportExt, Window, canvas, div, prelude::*, px,
};
use rust_i18n::t;

use super::actions::{ShowJournal, ToggleTerminal};
use super::branch_actions::{Look, Prompt, button as card_button, buttons, title};
use super::file_editor::Then;
use super::journal_panel;
use super::repo_view::RepoView;
use super::search_bar::tip;
use super::signs::Sign;
use super::terminal_drawing::paper;
use super::terminal_view::{Ended, TerminalView};
use super::theme::skin;
use super::zoomed;
use crate::open_with::{AppKind, current_app};
use crate::settings::Settings;

const FIRST_HEIGHT: f32 = 270.0;
const MIN_HEIGHT: f32 = 90.0;
/// The most it takes of the window: the graph stays in view.
const MOST: f32 = 0.7;
const BAR: f32 = 36.0;
pub(super) const TAB: f32 = 26.0;
/// Height that takes the mouse, around the edge.
const HANDLE: f32 = 8.0;
const LINE: f32 = 2.0;

/// The panel, closed at first: a repository starts nothing by itself.
pub(super) struct TerminalPanel {
    /// Kept while the panel is closed: what runs in them goes on.
    terminals: Vec<OpenTerminal>,
    /// The position of the one on screen.
    active: usize,
    /// The journal is there in place of a terminal.
    on_journal: bool,
    shown: bool,
    /// At 100 % zoom.
    height: f32,
    drag: Option<Drag>,
}

struct OpenTerminal {
    view: Entity<TerminalView>,
    /// Tells it from the others of the same shell, from 1.
    number: usize,
    _ended: Subscription,
}

/// The edge being dragged.
#[derive(Clone, Copy)]
struct Drag {
    from_y: Pixels,
    from_height: f32,
}

/// Asks before stopping a command.
pub struct RunningPrompt {
    stops: Stops,
}

/// What ends with the command.
enum Stops {
    /// One terminal.
    One(EntityId),
    /// Every terminal, before what comes next.
    All(Then),
}

impl TerminalPanel {
    pub fn new(settings: &Settings) -> Self {
        Self {
            terminals: Vec::new(),
            active: 0,
            on_journal: false,
            shown: false,
            height: settings.terminal_height.unwrap_or(FIRST_HEIGHT),
            drag: None,
        }
    }

    pub fn shows_journal(&self) -> bool {
        self.shown && self.on_journal
    }

    fn position(&self, id: EntityId) -> Option<usize> {
        self.terminals.iter().position(|t| t.view.entity_id() == id)
    }

    /// The first number that no terminal has.
    fn free_number(&self) -> usize {
        let taken = |number: &usize| self.terminals.iter().any(|t| t.number == *number);
        (1..).find(|number| !taken(number)).unwrap_or(1)
    }
}

impl RepoView {
    /// The terminal on screen.
    pub fn shown_terminal(&self) -> Option<&Entity<TerminalView>> {
        let panel = &self.terminal;
        let terminal = panel.terminals.get(panel.active);
        let is_shown = panel.shown && !panel.on_journal;
        terminal.filter(|_| is_shown).map(|t| &t.view)
    }

    /// Whether closing this repository would stop a command.
    pub fn runs_a_command(&self, cx: &App) -> bool {
        let mut terminals = self.terminal.terminals.iter();
        terminals.any(|t| t.view.read(cx).is_busy())
    }

    /// Opens the panel, and its shell the first time, or closes the panel.
    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shown_terminal().is_some() {
            true => self.close_terminal(cx),
            false => self.open_terminal(window, cx),
        }
    }

    pub(super) fn on_show_journal(
        &mut self,
        _: &ShowJournal,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_journal(cx);
    }

    /// Opens the panel on the journal, or closes the panel.
    pub fn toggle_journal(&mut self, cx: &mut Context<Self>) {
        match self.terminal.shows_journal() {
            true => self.close_terminal(cx),
            false => self.show_journal(cx),
        }
    }

    pub(super) fn show_journal(&mut self, cx: &mut Context<Self>) {
        if self.is_blank() {
            return;
        }
        // The terminal that had the keyboard is not there any more.
        self.refocus |= self.shown_terminal().is_some();
        self.terminal.on_journal = true;
        self.terminal.shown = true;
        cx.notify();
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
        match self.terminal.terminals.is_empty() {
            true => self.add_terminal(window, cx),
            false => self.show_terminal(self.terminal.active, window, cx),
        }
    }

    /// Opens one more terminal, after the others.
    pub fn add_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.path().to_owned();
        let view = cx.new(|cx| TerminalView::new(folder, window, cx));
        let ended = cx.subscribe_in(&view, window, |view, terminal, _: &Ended, window, cx| {
            view.remove_terminal(terminal.entity_id(), window, cx);
        });
        let number = self.terminal.free_number();
        self.terminal.terminals.push(OpenTerminal {
            view,
            number,
            _ended: ended,
        });
        self.show_terminal(self.terminal.terminals.len() - 1, window, cx);
    }

    fn show_terminal(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal.active = index;
        self.terminal.on_journal = false;
        self.terminal.shown = true;
        self.refocus = false;
        if let Some(terminal) = self.shown_terminal() {
            let focus = terminal.read(cx).focus.clone();
            focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Takes a terminal out, and its shell with it; the panel closes with the last one.
    fn remove_terminal(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.terminal;
        let Some(index) = panel.position(id) else {
            return;
        };
        let gone = panel.terminals.remove(index);
        if index < panel.active || panel.active == panel.terminals.len() {
            panel.active = panel.active.saturating_sub(1);
        }
        cx.notify();
        if panel.on_journal {
            return;
        }
        if panel.terminals.is_empty() {
            return self.close_terminal(cx);
        }
        // The keyboard may be elsewhere by now.
        if panel.shown && gone.view.read(cx).focus.is_focused(window) {
            self.show_terminal(self.terminal.active, window, cx);
        }
    }

    /// Closes one terminal, once the user agrees when a command runs in it.
    fn end_terminal(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let terminal = self.terminal.position(id);
        let terminal = terminal.map(|index| &self.terminal.terminals[index].view);
        if terminal.is_some_and(|terminal| terminal.read(cx).is_busy()) {
            return self.ask_stop(Stops::One(id), cx);
        }
        self.remove_terminal(id, window, cx);
    }

    fn close_terminal(&mut self, cx: &mut Context<Self>) {
        self.terminal.drag = None;
        if std::mem::take(&mut self.terminal.shown) {
            self.refocus = true;
            cx.notify();
        }
    }

    /// Asks before stopping the commands; `then` goes on once the user agrees.
    pub(super) fn ask_stop_commands(&mut self, then: Then, cx: &mut Context<Self>) {
        self.ask_stop(Stops::All(then), cx);
    }

    fn ask_stop(&mut self, stops: Stops, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Running(RunningPrompt { stops }));
        cx.notify();
    }

    pub fn stop_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Running(prompt)) = self.prompt.take() else {
            return;
        };
        cx.notify();
        match prompt.stops {
            Stops::One(id) => self.remove_terminal(id, window, cx),
            Stops::All(then) => {
                self.terminal.terminals.clear();
                self.terminal.active = 0;
                self.close_terminal(cx);
                then(self, window, cx);
            }
        }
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
    let content = match view.terminal.shows_journal() {
        true => journal_panel::render(view, cx),
        false => view.shown_terminal()?.clone().into_any_element(),
    };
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
        .child(bar(view, cx))
        .child(div().flex_1().min_h_0().child(content))
        .child(edge(view, cx))
        .children(tracker(view, cx));
    Some(panel.into_any_element())
}

/// The tab of a terminal: a click shows it, and its cross ends it when it is not the only one.
fn tab(
    view: &RepoView,
    index: usize,
    open: &OpenTerminal,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (hover, muted) = (theme.list_hover, theme.muted_foreground);
    let is_active = index == view.terminal.active && !view.terminal.on_journal;
    let is_alone = view.terminal.terminals.len() == 1;
    let id = open.view.entity_id();
    let shell = open.view.read(cx).name();
    let name = SharedString::from(match open.number {
        1 => shell,
        number => format!("{shell} {number}"),
    });
    div()
        .id(("terminal-tab", index))
        .test_support()
        .aria_label(name.clone())
        .aria_selected(is_active)
        .h(zoomed(TAB))
        .px(zoomed(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .map(|tab| match is_active {
            true => tab.bg(theme.accent),
            false => tab.text_color(muted).hover(move |tab| tab.bg(hover)),
        })
        .on_click(cx.listener(move |view, _, window, cx| view.show_terminal(index, window, cx)))
        .child(name)
        .when(is_active && !is_alone, |tab| {
            tab.child(
                div()
                    .id("terminal-end")
                    .test_support()
                    .aria_label(t!("terminal.end"))
                    .rounded_full()
                    .text_color(muted)
                    .hover(move |cross| cross.bg(hover))
                    .tooltip(tip(t!("terminal.end").into_owned().into()))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.end_terminal(id, window, cx);
                    }))
                    .child(Sign::Close),
            )
        })
}

fn bar(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement + use<> {
    let terminals = view.terminal.terminals.iter().enumerate();
    let tabs: Vec<_> = terminals
        .map(|(index, open)| tab(view, index, open, cx))
        .collect();
    let on_journal = view.terminal.on_journal;
    let filters = on_journal.then(|| journal_panel::filters(view, cx));
    let external = current_app(AppKind::Terminal, cx).filter(|_| !on_journal);
    let external = external.map(|app| {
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
                .id("terminal-tabs")
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .overflow_x_scroll()
                .children(tabs),
        )
        .child(
            bar_button("terminal-new", t!("terminal.new").into_owned(), cx)
                .w(zoomed(TAB))
                .justify_center()
                .tooltip(tip(t!("terminal.new").into_owned().into()))
                .on_click(cx.listener(|view, _, window, cx| view.add_terminal(window, cx)))
                .child(Sign::Add),
        )
        .child(
            div()
                .flex_none()
                .w(px(1.))
                .h(zoomed(16.))
                .mx_1()
                .bg(cx.theme().border),
        )
        .child(journal_tab(on_journal, cx))
        .child(div().flex_1())
        .children(filters.into_iter().flatten())
        .children(external)
        .child(
            bar_button("terminal-close", t!("terminal.close").into_owned(), cx)
                .w(zoomed(TAB))
                .justify_center()
                .tooltip(tip(t!("terminal.close").into_owned().into()))
                .on_click(cx.listener(|view, _, _, cx| view.close_terminal(cx)))
                .child(Sign::Close),
        )
}

fn journal_tab(is_active: bool, cx: &Context<RepoView>) -> impl IntoElement + use<> {
    bar_button("journal-tab", t!("journal.title").into_owned(), cx)
        .aria_selected(is_active)
        .px(zoomed(10.))
        .when(is_active, |tab| {
            let theme = cx.theme();
            tab.bg(theme.accent).text_color(theme.foreground)
        })
        .on_click(cx.listener(|view, _, _, cx| view.show_journal(cx)))
        .child(t!("journal.title").into_owned())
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
