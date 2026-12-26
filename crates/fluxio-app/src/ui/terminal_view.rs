//! A terminal on screen: its keys, its mouse and its text, drawn by `terminal_drawing`.

use std::cell::Cell;
use std::ffi::OsString;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use fluxio_terminal::{Button, Key, Modifiers as Held, Mouse, Pick, Screen, Shell, Spot, Terminal};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_kit::component::input::{Copy, Paste, SelectAll};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::{
    Bounds, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Global,
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Size, Subscription, Task, TestSupportExt, UTF16Selection, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::TERMINAL;
use super::terminal_drawing::{self, colors, paper};
use super::{shell, zoomed};
use crate::i18n::current_language;
use crate::settings::Language;

/// Around the text.
const PADDING: (f32, f32, f32) = (2.0, 14.0, 12.0);
/// How often a terminal is looked at where it cannot call.
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// Every terminal runs this rather than the shell of the user, and is looked at from time to time:
/// for the tests, which cannot be called from another thread.
pub struct TestShell {
    pub command: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

impl Global for TestShell {}

/// The shell has ended.
pub struct Ended;

impl EventEmitter<Ended> for TerminalView {}

pub struct TerminalView {
    shell: Shell,
    /// Started at the first frame, once its size is known.
    state: State,
    pub(super) focus: FocusHandle,
    /// Text being composed, not sent yet.
    composed: String,
    /// Where the cells are, at the last frame.
    layout: Cell<Option<Layout>>,
    held: Option<HeldMouse>,
    /// Part of a line that the wheel has turned.
    turned: f32,
    feed: UnboundedSender<()>,
    _news: Task<()>,
    _keys: Subscription,
    _focus: [Subscription; 2],
}

enum State {
    Waiting,
    Running(Terminal),
    Failed(String),
}

/// What moves with the button held.
#[derive(Clone, Copy)]
enum HeldMouse {
    Selection,
    /// The program follows the mouse.
    Program(Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub bounds: Bounds<Pixels>,
    pub cell: Size<Pixels>,
}

impl Layout {
    fn columns(&self) -> usize {
        ((self.bounds.size.width / self.cell.width) as usize).max(2)
    }

    fn rows(&self) -> usize {
        ((self.bounds.size.height / self.cell.height) as usize).max(1)
    }

    /// Outside of the terminal, the nearest cell.
    fn spot(&self, at: Point<Pixels>) -> Spot {
        let at = at - self.bounds.origin;
        let column = (at.x / self.cell.width).max(0.0);
        Spot {
            column: column as usize,
            row: ((at.y / self.cell.height).max(0.0) as usize).min(self.rows() - 1),
            right_half: column.fract() >= 0.5,
        }
    }
}

impl TerminalView {
    pub fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = match current_language() {
            Language::Fr => "fr_FR.UTF-8",
            Language::En => "en_US.UTF-8",
        };
        let mut shell = Shell::of_user(&folder, language);
        let is_test = cx.try_global::<TestShell>().map(|test| {
            shell.command.clone_from(&test.command);
            shell.env.clone_from(&test.env);
        });
        let focus = cx.focus_handle();
        let (feed, heard) = unbounded();
        let this = cx.entity().downgrade();
        let handle = window.window_handle();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let taken = this.update(cx, |view, cx| {
                view.focus.is_focused(window) && view.press(&event.keystroke, cx)
            });
            if let Ok(true) = taken {
                cx.stop_propagation();
            }
        });
        let focused = |here| {
            move |view: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                if let State::Running(terminal) = &view.state {
                    terminal.focus(here);
                }
                cx.notify();
            }
        };
        Self {
            shell,
            state: State::Waiting,
            composed: String::new(),
            layout: Cell::default(),
            held: None,
            turned: 0.0,
            feed,
            _news: Self::follow(heard, is_test.is_some(), cx),
            _keys: keys,
            _focus: [
                cx.on_focus(&focus, window, focused(true)),
                cx.on_blur(&focus, window, focused(false)),
            ],
            focus,
        }
    }

    /// Draws again when the screen changes, and tells when the shell ends.
    fn follow(mut news: UnboundedReceiver<()>, is_test: bool, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                match is_test {
                    true => cx.background_executor().timer(LOOK_EVERY).await,
                    false if news.next().await.is_none() => return,
                    false => {}
                }
                let there = this.update(cx, |view, cx| {
                    cx.notify();
                    let ended = view.terminal().is_some_and(Terminal::has_ended);
                    if ended {
                        cx.emit(Ended);
                    }
                    !ended
                });
                if !there.unwrap_or(false) {
                    return;
                }
            }
        })
    }

    /// The name of the shell, like `zsh`.
    pub fn name(&self) -> String {
        self.shell.name()
    }

    pub fn terminal(&self) -> Option<&Terminal> {
        match &self.state {
            State::Running(terminal) => Some(terminal),
            State::Waiting | State::Failed(_) => None,
        }
    }

    /// Whether closing it would stop a command.
    pub fn is_busy(&self) -> bool {
        self.terminal().is_some_and(Terminal::is_busy)
    }

    pub(super) fn composed(&self) -> &str {
        &self.composed
    }

    /// Fits the terminal to its place, and starts it the first time.
    pub(super) fn fit(&mut self, layout: Layout, cx: &mut Context<Self>) -> Option<Screen> {
        self.layout.set(Some(layout));
        let (columns, rows) = (layout.columns(), layout.rows());
        if matches!(self.state, State::Waiting) {
            let feed = self.feed.clone();
            let started = Terminal::start(&self.shell, (columns, rows), colors(cx), move |_| {
                let _ = feed.unbounded_send(());
            });
            self.state = match started {
                Ok(terminal) => State::Running(terminal),
                Err(err) => State::Failed(err.to_string()),
            };
        }
        let terminal = self.terminal()?;
        terminal.resize(columns, rows);
        // They follow the theme.
        terminal.set_colors(colors(cx));
        Some(terminal.screen())
    }

    /// Gives a key to the shell; false for the shortcuts of Fluxio and the keys that type a text.
    fn press(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(held) = held_with(key, shell::is_mac(cx)) else {
            return false;
        };
        // What is composed takes the keys until it is done.
        if !self.composed.is_empty() {
            return false;
        }
        let name = key.key.as_str();
        self.terminal()
            .is_some_and(|terminal| terminal.press(Key { name, held }))
    }

    fn on_copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal().and_then(Terminal::selected_text) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(terminal), Some(text)) = (self.terminal(), text) {
            terminal.paste(&text);
        }
    }

    fn on_select_all(&mut self, _: &SelectAll, _: &mut Window, _: &mut Context<Self>) {
        if let Some(terminal) = self.terminal() {
            terminal.select_all();
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        let (Some(terminal), Some(layout)) = (self.terminal(), self.layout.get()) else {
            return;
        };
        let spot = layout.spot(event.position);
        // As everywhere, Shift selects in a program that takes the mouse.
        if !event.modifiers.shift && terminal.mouse(Mouse::Press(Button::Left), spot) {
            self.held = Some(HeldMouse::Program(Button::Left));
            return;
        }
        let pick = match event.click_count {
            0 | 1 => Pick::Letters,
            2 => Pick::Words,
            _ => Pick::Lines,
        };
        terminal.start_selection(spot, pick);
        self.held = Some(HeldMouse::Selection);
        cx.notify();
    }

    /// Follows the mouse everywhere in the window while the button is held.
    pub(super) fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (Some(held), Some(layout)) = (self.held, self.layout.get()) else {
            return;
        };
        let Some(terminal) = self.terminal() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button was released out of the window.
            self.held = None;
            return;
        }
        let spot = layout.spot(event.position);
        match held {
            HeldMouse::Program(button) => {
                terminal.mouse(Mouse::Drag(button), spot);
            }
            HeldMouse::Selection => {
                if event.position.y < layout.bounds.top() {
                    terminal.scroll(1);
                } else if event.position.y > layout.bounds.bottom() {
                    terminal.scroll(-1);
                }
                terminal.move_selection(spot);
            }
        }
        cx.notify();
    }

    pub(super) fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let held = self.held.take();
        if let (Some(HeldMouse::Program(button)), Some(terminal), Some(layout)) =
            (held, self.terminal(), self.layout.get())
        {
            terminal.mouse(Mouse::Release(button), layout.spot(event.position));
        }
        if held.is_some() {
            cx.notify();
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.get() else {
            return;
        };
        let height = layout.cell.height;
        let turned = self.turned + event.delta.pixel_delta(height).y / height;
        let lines = turned.trunc();
        self.turned = turned - lines;
        if let Some(terminal) = self.terminal().filter(|_| lines != 0.0) {
            terminal.wheel(lines as i32, layout.spot(event.position));
            cx.notify();
        }
    }

    /// Where the text being typed goes.
    fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.layout.get()?;
        let cursor = self.terminal()?.cursor()?;
        let corner = Point::new(
            layout.cell.width * cursor.column as f32,
            layout.cell.height * cursor.row as f32,
        );
        Some(Bounds::new(layout.bounds.origin + corner, layout.cell))
    }
}

/// The keys held with one that the shell may take: ⌘, or Ctrl with Shift, is for Fluxio, like the
/// keys that change the tab or show the terminal.
fn held_with(key: &Keystroke, is_mac: bool) -> Option<Held> {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = key.modifiers;
    let single = key.key.chars().count() == 1;
    let is_fluxio = platform || (control && (key.key == "tab" || key.key == "`"));
    // Copy and paste: Ctrl+C stops a command.
    let is_fluxio = is_fluxio || (!is_mac && control && shift && single);
    // Alt types letters on a Mac, and AltGr is Ctrl with Alt on Windows.
    let types = single && alt && (is_mac && !control || control && key.key_char.is_some());
    // The usual way through words on a Mac.
    (!is_fluxio && !types).then_some(Held {
        shift,
        alt,
        control,
    })
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.composed.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let length = self.composed.encode_utf16().count();
        (length > 0).then_some(0..length)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composed.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composed.clear();
        if let Some(terminal) = self.terminal().filter(|_| !text.is_empty()) {
            terminal.type_text(text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        text.clone_into(&mut self.composed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds()
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (top, sides, bottom) = PADDING;
        let entity = cx.entity().downgrade();
        let failure = match &self.state {
            State::Failed(err) => Some(t!("terminal.failed", error = err).into_owned()),
            State::Waiting | State::Running(_) => None,
        };
        div()
            .id("terminal")
            .test_support()
            .aria_label(self.name())
            .size_full()
            .pt(zoomed(top))
            .px(zoomed(sides))
            .pb(zoomed(bottom))
            .bg(paper(cx))
            .cursor_text()
            .track_focus(&self.focus)
            .key_context(TERMINAL)
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_select_all))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_wheel))
            .map(|terminal| match failure {
                Some(failure) => terminal.child(shell::failure_line("terminal-error", failure, cx)),
                None => terminal.child(terminal_drawing::render(cx.entity())),
            })
            .context_menu(move |menu, _, cx| {
                let selects = entity.upgrade().is_some_and(|view| {
                    let terminal = view.read(cx).terminal();
                    terminal.and_then(Terminal::selected_text).is_some()
                });
                let item = |text: String, run: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let entity = entity.clone();
                    PopupMenuItem::new(text).on_click(move |_, window, cx| {
                        let _ = entity.update(cx, |view, cx| {
                            run(view, window, cx);
                            view.focus.focus(window, cx);
                        });
                    })
                };
                let copy = item(t!("edit_menu.copy").into_owned(), |view, window, cx| {
                    view.on_copy(&Copy, window, cx);
                });
                let paste = item(t!("edit_menu.paste").into_owned(), |view, window, cx| {
                    view.on_paste(&Paste, window, cx);
                });
                let all = item(
                    t!("edit_menu.select_all").into_owned(),
                    |view, window, cx| {
                        view.on_select_all(&SelectAll, window, cx);
                    },
                );
                menu.item(copy.disabled(!selects))
                    .item(paste)
                    .separator()
                    .item(all)
            })
    }
}
