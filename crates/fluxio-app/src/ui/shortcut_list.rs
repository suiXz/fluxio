//! The list of the shortcuts, over the window. The keys come from the keymap: it cannot be wrong.

use gpui_kit::component::input::{Copy, Input, InputEvent, InputState, Paste, SelectAll};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    Action, AnyElement, App, Context, Entity, EventEmitter, FontWeight, Subscription,
    TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::*;
use super::branch_actions::title;
use super::commands::RepoCommand;
use super::movable::movable;
use super::shortcuts::{written, written_in};
use super::signs::{Sign, sign_button};
use super::theme::skin;
use super::workspace::Workspace;
use super::{icons, zoomed};
use crate::i18n::edit_menu;

const WIDTH: f32 = 780.0;
const HEIGHT: f32 = 510.0;

/// Shortcuts that work at the same place.
pub struct ShortcutGroup {
    pub title: String,
    pub rows: Vec<ShortcutRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    pub name: String,
    /// As this system writes them.
    pub keys: String,
}

impl ShortcutRow {
    /// Whether it is meant by a name, or by keys such as "⇧⌘K", "cmd shift k" or "k".
    fn answers(&self, typed: &str) -> bool {
        let typed = typed.trim().to_lowercase();
        let (name, keys) = (self.name.to_lowercase(), self.keys.to_lowercase());
        if name.contains(&typed) || keys.contains(&typed) {
            return true;
        }
        let spoken = spoken(&keys);
        let mut words = typed.split([' ', '+', '-']).filter(|word| !word.is_empty());
        words.all(|word| spoken.contains(&word))
    }
}

/// The words that name written keys: "⇧⌘k" is also "shift", "cmd" and "k".
fn spoken(keys: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for part in keys.split([' ', '+', '–']) {
        let mut rest = part;
        while let Some(sign) = rest.chars().next() {
            let names: &[&str] = match sign {
                '⇧' => &["shift", "maj"],
                '⌘' => &["cmd", "command"],
                '⌥' => &["alt", "option"],
                '⌃' => &["ctrl", "control"],
                _ => break,
            };
            words.extend(names);
            rest = &rest[sign.len_utf8()..];
        }
        words.push(match rest {
            "maj" => "shift",
            rest => rest,
        });
        words.push(rest);
    }
    words
}

/// What the keys of a line come from.
enum Keys {
    /// The actions, bound at this place.
    Bound(Option<&'static str>, Vec<Box<dyn Action>>),
    /// The first and the last of a row of keys.
    Between(Box<dyn Action>, Box<dyn Action>),
    /// Read by the view itself: they are not in the keymap.
    Own(&'static [&'static str]),
}

impl Keys {
    fn written(&self, cx: &App) -> Option<String> {
        let keys: Vec<_> = match self {
            Keys::Bound(place, actions) => actions
                .iter()
                .filter_map(|action| written_in(action.as_ref(), *place, cx))
                .collect(),
            Keys::Between(first, last) => {
                let first = written_in(first.as_ref(), None, cx)?;
                let last = written_in(last.as_ref(), None, cx)?;
                return Some(format!("{first} – {last}"));
            }
            Keys::Own(keys) => keys.iter().map(|keys| written(keys, cx)).collect(),
        };
        (!keys.is_empty()).then(|| keys.join("  "))
    }
}

/// Bound at a place, for one line: `at!(REPO_VIEW, UndoLast)`.
macro_rules! at {
    ($place:expr, $($action:expr),+) => {
        Keys::Bound($place, vec![$(Box::new($action)),+])
    };
}

type Line = (std::borrow::Cow<'static, str>, Keys);

fn repository() -> Vec<Line> {
    let place = Some(REPO_VIEW);
    let run = |command| at!(place, RunCommand(command));
    vec![
        (t!("fetch.menu"), run(RepoCommand::Fetch)),
        (t!("pull.button"), run(RepoCommand::Pull)),
        (t!("push.button"), run(RepoCommand::Push)),
        (t!("branch.create.menu"), run(RepoCommand::NewBranch)),
        (t!("stash.push.confirm"), run(RepoCommand::Stash)),
        (t!("stage.all"), run(RepoCommand::StageAll)),
        (t!("commit.message.go"), run(RepoCommand::Message)),
        (t!("commit.button"), Keys::Own(&["secondary-enter"])),
        (
            t!("commit.push.button"),
            at!(Some(COMMIT_FORM), CommitAndPush),
        ),
        (t!("menu.repo.undo"), at!(place, UndoLast)),
        (t!("menu.repo.redo"), at!(place, RedoLast)),
        (t!("terminal.menu"), at!(place, ToggleTerminal)),
        (t!("palette.refs_panel"), at!(place, ToggleRefsPanel)),
        (t!("shortcuts.close"), at!(place, CloseOverlay)),
    ]
}

fn history() -> Vec<Line> {
    let list = Some(COMMIT_LIST);
    vec![
        (
            t!("shortcuts.commits"),
            at!(list, SelectPrevious, SelectNext),
        ),
        (t!("shortcuts.extend"), at!(list, ExtendUp, ExtendDown)),
        (
            t!("shortcuts.move"),
            at!(list, MoveCommitUp, MoveCommitDown),
        ),
        (t!("shortcuts.columns"), at!(list, ScrollLeft, ScrollRight)),
        (t!("shortcuts.search"), at!(Some(REPO_VIEW), Search)),
        (
            t!("shortcuts.filter_refs"),
            at!(Some(REPO_VIEW), FocusRefsFilter),
        ),
        (t!("reflog.menu"), at!(Some(REPO_VIEW), ShowReflog)),
    ]
}

fn files() -> Vec<Line> {
    let place = Some(CODE_VIEW);
    vec![
        (t!("shortcuts.files"), at!(place, PreviousFile, NextFile)),
        (
            t!("shortcuts.folders"),
            at!(place, FoldFolder, UnfoldFolder),
        ),
        (t!("file_search.placeholder"), at!(Some(REPO_VIEW), Search)),
        (t!("search.next"), at!(place, FindNext)),
        (t!("search.previous"), at!(place, FindPrevious)),
        (t!("shortcuts.wrap"), at!(place, ToggleDiffWrap)),
        (t!("shortcuts.whole_file"), at!(place, ToggleWholeFile)),
        (t!("shortcuts.copy"), at!(place, Copy)),
        (t!("shortcuts.select_all"), at!(place, SelectAll)),
        (t!("shortcuts.save_file"), at!(Some(FILE_EDITOR), SaveFile)),
    ]
}

fn everywhere() -> Vec<Line> {
    vec![
        (t!("shortcuts.title"), at!(None, ShowShortcuts)),
        (t!("palette.menu"), at!(None, TogglePalette)),
        (t!("menu.app.settings"), at!(None, OpenSettings)),
        (t!("menu.file.open_repo"), at!(None, OpenRepo)),
        (t!("menu.file.clone_repo"), at!(None, CloneRepo)),
        (t!("menu.file.new_repo"), at!(None, NewRepo)),
        (t!("menu.file.new_tab"), at!(None, NewTab)),
        (t!("menu.file.close_tab"), at!(None, CloseTab)),
        (t!("menu.file.close_window"), at!(None, CloseWindow)),
        (t!("shortcuts.tabs"), at!(None, PreviousTab, NextTab)),
        (
            t!("shortcuts.tab"),
            Keys::Between(Box::new(SelectTab(0)), Box::new(SelectTab(LAST_TAB))),
        ),
        (t!("menu.view.zoom_in"), at!(None, ZoomIn)),
        (t!("menu.view.zoom_out"), at!(None, ZoomOut)),
        (t!("menu.view.actual_size"), at!(None, ZoomReset)),
        (t!("menu.button"), at!(None, ToggleMenu)),
        (t!("menu.app.quit"), at!(None, Quit)),
    ]
}

fn conflicts() -> Vec<Line> {
    let place = Some(CONFLICT_EDITOR);
    vec![
        (
            t!("shortcuts.conflicts"),
            at!(place, PreviousConflict, NextConflict),
        ),
        (t!("shortcuts.sides"), at!(place, TakeLeft, TakeRight)),
        (t!("shortcuts.both"), at!(place, TakeBoth)),
        (t!("conflict.merge_simple_short"), at!(place, MergeSimple)),
        (t!("shortcuts.original"), at!(place, ShowOriginal)),
        (t!("conflict.save"), at!(place, SaveConflict)),
    ]
}

fn rebase() -> Vec<Line> {
    vec![
        (t!("shortcuts.commits"), Keys::Own(&["up", "down"])),
        (t!("shortcuts.move"), Keys::Own(&["alt-up", "alt-down"])),
        (t!("shortcuts.keep"), Keys::Own(&["p", "r", "e"])),
        (t!("shortcuts.join"), Keys::Own(&["s", "f", "d"])),
        (t!("rebase.start"), Keys::Own(&["enter"])),
    ]
}

fn terminal() -> Vec<Line> {
    let place = Some(TERMINAL);
    vec![
        (t!("shortcuts.copy"), at!(place, Copy)),
        (t!("shortcuts.paste"), at!(place, Paste)),
        (t!("shortcuts.select_all"), at!(place, SelectAll)),
    ]
}

/// Every shortcut in the current language, in the two columns of the window.
pub fn shortcut_columns(cx: &App) -> [Vec<ShortcutGroup>; 2] {
    let group = |title: std::borrow::Cow<'static, str>, lines: Vec<Line>| ShortcutGroup {
        title: title.into_owned(),
        rows: lines
            .into_iter()
            .filter_map(|(name, keys)| {
                Some(ShortcutRow {
                    name: name.trim_end_matches('…').to_owned(),
                    keys: keys.written(cx)?,
                })
            })
            .collect(),
    };
    [
        vec![
            group(t!("menu.repo.title"), repository()),
            group(t!("shortcuts.group.history"), history()),
            group(t!("shortcuts.group.files"), files()),
        ],
        vec![
            group(t!("shortcuts.group.everywhere"), everywhere()),
            group(t!("shortcuts.group.conflicts"), conflicts()),
            group(t!("shortcuts.group.rebase"), rebase()),
            group(t!("shortcuts.group.terminal"), terminal()),
        ],
    ]
}

pub enum ShortcutListEvent {
    Closed,
}

pub struct ShortcutList {
    filter: Entity<InputState>,
    _typing: Subscription,
}

impl EventEmitter<ShortcutListEvent> for ShortcutList {}

impl ShortcutList {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = t!("shortcuts.filter");
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        filter.update(cx, |input, cx| input.focus(window, cx));
        let typing = cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            filter,
            _typing: typing,
        }
    }
}

fn group_view(group: ShortcutGroup, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let rows = group.rows.into_iter().map(|row| {
        div()
            .id(format!("shortcut-{}-{}", group.title, row.name))
            .test_support()
            .aria_label(format!("{}, {}", row.name, row.keys))
            .flex()
            .items_center()
            .gap_2()
            .min_h(zoomed(29.))
            .child(div().flex_1().min_w_0().child(row.name))
            .child(div().flex_none().child(Kbd::label(row.keys)))
    });
    let rows: Vec<_> = rows.collect();
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(group.title),
        )
        .children(rows)
        .into_any_element()
}

impl Render for ShortcutList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.filter.read(cx).value().to_string();
        let columns = shortcut_columns(cx).map(|groups| {
            let groups = groups.into_iter().map(|mut group| {
                group.rows.retain(|row| row.answers(&typed));
                group
            });
            let groups = groups.filter(|group| !group.rows.is_empty());
            groups
                .map(|group| group_view(group, cx))
                .collect::<Vec<_>>()
        });
        let is_empty = columns.iter().all(Vec::is_empty);
        let columns = columns.map(|groups| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .children(groups)
        });
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let close = sign_button("shortcuts-close", Sign::Close, t!("shortcuts.done"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ShortcutListEvent::Closed)));
        let card = div()
            .id("shortcuts")
            .test_support()
            .w(zoomed(WIDTH))
            .max_w_full()
            .max_h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(zoomed(skin(cx).card_radius))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_sm()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(title(t!("shortcuts.title"))))
                    .child(close),
            )
            .child(
                div().flex_none().child(
                    Input::new(&self.filter)
                        .id("shortcuts-filter")
                        .prefix(Icon::new(icons::SEARCH).small().text_color(muted))
                        .context_menu(edit_menu),
                ),
            )
            .child(
                div()
                    .id("shortcuts-scroll")
                    // The same height whatever is typed: the window does not jump.
                    .h(zoomed(HEIGHT))
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(is_empty, |list| {
                        list.child(
                            div()
                                .id("shortcuts-none")
                                .test_support()
                                .text_color(muted)
                                .child(t!("shortcuts.none")),
                        )
                    })
                    .child(div().flex().items_start().gap_8().pr_3().children(columns)),
            );
        movable("shortcuts-backdrop", (), card, window, cx)
            .key_context(DIALOG)
            .on_action(cx.listener(|_, _: &CloseOverlay, _, cx| {
                cx.emit(ShortcutListEvent::Closed);
            }))
    }
}

impl Workspace {
    /// Shows the list of the shortcuts, or closes it.
    pub(super) fn on_show_shortcuts(
        &mut self,
        _: &ShowShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.dialog.as_ref().map(|(view, _)| view.clone());
        if shown.is_some_and(|view| view.downcast::<ShortcutList>().is_ok()) {
            return self.close_shortcuts(window, cx);
        }
        if self.setup.is_some() || self.dialog.is_some() || self.has_question(cx) {
            return;
        }
        self.palette = None;
        let list = cx.new(|cx| ShortcutList::new(window, cx));
        let closing = cx.subscribe_in(
            &list,
            window,
            |workspace, _, _: &ShortcutListEvent, window, cx| workspace.close_shortcuts(window, cx),
        );
        self.dialog = Some((list.into(), closing));
        cx.notify();
    }

    fn close_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = None;
        self.take_keyboard(window, cx);
        self.answer_first(window, cx);
        cx.notify();
    }
}
