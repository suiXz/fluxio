use fluxio_core::{CommitId, GitRef, GraphRow, RefKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, FocusHandle, FontWeight, MouseButton,
    Pixels, SharedString, TestSupportExt, WeakEntity, Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::actions::{ToggleAuthorColumn, ToggleDateColumn, ToggleShaColumn};
use super::branch_drop::{self, LabelColors};
use super::branch_hover;
use super::column_resize::{HANDLE, handle, measure, tracker};
use super::forge;
use super::graph_cell::{CellContent, NodeStyle, graph_cell};
use super::icons;
use super::incomplete;
use super::notifications::home_path;
use super::patch_export::commit_export;
use super::picking::{PickEntry, pick_menu};
use super::ref_commands::{is_branch, ref_menu};
use super::refs_panel::stash_entries;
use super::repo_view::RepoView;
use super::selection_panel::selection_menu;
use super::sideways::wheel;
use super::tag_actions::tag_entries;
use super::theme::{lane_hsla, muted_on, selection, skin};
use super::worktree_actions::WorktreeSource;
use super::{roomy, scrolling, working, zoomed};
use crate::model::column_widths::{ColumnWidths, SizedColumn};
use crate::model::format::{
    display_summary, initials, label_line, now_seconds, relative_date, tag_summary,
};
use crate::model::graph_column::GraphColumn;
use crate::model::skin::LabelStyle;
use crate::model::snapshot::{LabelKind, RefLabel, RepoSnapshot};
use crate::settings::{Column, Columns};

pub const HEADER_HEIGHT: f32 = 24.0;
/// Widths of the columns until the user drags them.
const REFS_WIDTH: f32 = 176.0;
const AUTHOR_WIDTH: f32 = 120.0;
const DATE_WIDTH: f32 = 84.0;
const SHA_WIDTH: f32 = 60.0;
/// Narrowest column, except the graph.
const MIN_COLUMN_WIDTH: f32 = 40.0;
/// Columns too narrow for their title: an icon takes its place.
const REFS_TITLE_WIDTH: f32 = 64.0;
const GRAPH_TITLE_WIDTH: f32 = 52.0;
/// Narrowest commit message: the optional columns are cut first.
const MIN_MESSAGE_WIDTH: f32 = 160.0;
/// Lane bar then gap before the commit message.
const MESSAGE_INSET: f32 = 10.0;
/// Space on both sides of the rows, whose selection has round corners.
const LIST_INSET: f32 = 6.0;
/// The text of the commits while a branch is dragged.
const DRAG_TEXT: f32 = 0.35;
/// Names in the bubble of a label; the others are counted.
const MAX_NAMES: usize = 20;
const LABEL_HEIGHT: f32 = 20.0;
const LABEL_TEXT: f32 = 12.0;
/// Space above and below the band of a row.
const BAND_INSET: f32 = 3.0;
const LABEL_DOT: f32 = 6.0;
const LABEL_PADDING: f32 = 9.0;
/// An icon of a label, and the gap beside it.
const LABEL_ICON: f32 = 16.0;
/// Least room for a name to say something; under it, the label is a single icon.
const LABEL_NAME: f32 = 24.0;
/// Room of the number of a pull request and of its state.
const LABEL_PULL: f32 = 48.0;
const SMALL_LABEL: f32 = 28.0;
/// Room of the button that chooses the columns, over the end of the titles.
const COLUMNS_BUTTON: f32 = 28.0;
/// Space before each optional column and at the end of a row.
const COLUMN_GAP: f32 = 8.0;

/// An optional column: which one, its width, its header and its text key, and the id prefix of its cells.
struct OptionalColumn {
    column: Column,
    sized: SizedColumn,
    header_id: &'static str,
    title_key: &'static str,
    cell_id: &'static str,
}

const OPTIONAL_COLUMNS: [OptionalColumn; 3] = [
    OptionalColumn {
        column: Column::Author,
        sized: SizedColumn::Author,
        header_id: "header-author",
        title_key: "columns.author",
        cell_id: "commit-author",
    },
    OptionalColumn {
        column: Column::Date,
        sized: SizedColumn::Date,
        header_id: "header-date",
        title_key: "columns.date",
        cell_id: "commit-date",
    },
    OptionalColumn {
        column: Column::Sha,
        sized: SizedColumn::Sha,
        header_id: "header-sha",
        title_key: "columns.sha",
        cell_id: "commit-sha",
    },
];

/// Opacity of the commits a search did not find: still easy to read.
pub(super) const DIMMED: f32 = 0.62;

/// The graph column, for the lanes of the repository and the width chosen. It gives way to the others
/// in a narrow list: its lanes can pile up.
fn graph_column(view: &RepoView, cx: &App) -> GraphColumn {
    let lanes = view.snapshot().map_or(0, |s| s.graph.width());
    let room = match view.list_width {
        Some(list_width) => width_range(view, SizedColumn::Graph, list_width, cx).1,
        None => f32::INFINITY,
    };
    GraphColumn::fit(lanes, skin(cx), view.column_widths().graph, room)
}

/// Width of a column on screen, at 100 % zoom.
pub(super) fn column_width(view: &RepoView, column: SizedColumn, cx: &App) -> f32 {
    let first = match column {
        SizedColumn::Graph => return graph_column(view, cx).width,
        SizedColumn::Refs => REFS_WIDTH,
        SizedColumn::Author => AUTHOR_WIDTH,
        SizedColumn::Date => DATE_WIDTH,
        SizedColumn::Sha => SHA_WIDTH,
    };
    let chosen = view.column_widths().get(column);
    let width = chosen.map_or(first, |width| width.max(MIN_COLUMN_WIDTH));
    match (column, view.list_width) {
        // The labels can be cut, so that a narrow list keeps its messages.
        (SizedColumn::Refs, Some(list_width)) => {
            let others = GraphColumn::min_width(skin(cx)) + MIN_MESSAGE_WIDTH + COLUMN_GAP;
            width.min((list_width - others).max(MIN_COLUMN_WIDTH))
        }
        _ => width,
    }
}

/// Narrowest and widest a column may be in a list of `list_width`: the message keeps some room.
pub(super) fn width_range(
    view: &RepoView,
    column: SizedColumn,
    list_width: f32,
    cx: &App,
) -> (f32, f32) {
    let min = match column {
        SizedColumn::Graph => GraphColumn::min_width(skin(cx)),
        _ => MIN_COLUMN_WIDTH,
    };
    let refs = match column {
        SizedColumn::Refs => 0.0,
        _ => column_width(view, SizedColumn::Refs, cx),
    };
    let graph = match column {
        SizedColumn::Graph => 0.0,
        _ => GraphColumn::min_width(skin(cx)),
    };
    let after: f32 = shown_columns(view.columns())
        .map(|shown| match shown.sized == column {
            true => COLUMN_GAP,
            false => COLUMN_GAP + column_width(view, shown.sized, cx),
        })
        .sum();
    let max = list_width - refs - graph - after - MIN_MESSAGE_WIDTH - COLUMN_GAP;
    (min, max.max(min))
}

fn shown_columns(columns: Columns) -> impl Iterator<Item = &'static OptionalColumn> {
    OPTIONAL_COLUMNS
        .iter()
        .filter(move |c| columns.shows(c.column))
}

/// Width of the columns, which scroll sideways when the list is narrower, and how far they are scrolled.
#[derive(Clone, Copy)]
struct Span {
    width: Pixels,
    scrolled: Pixels,
    overflows: bool,
}

fn span(view: &RepoView, cx: &App) -> Span {
    let refs = column_width(view, SizedColumn::Refs, cx);
    let graph = column_width(view, SizedColumn::Graph, cx);
    let after: f32 = shown_columns(view.columns())
        .map(|shown| COLUMN_GAP + column_width(view, shown.sized, cx))
        .sum();
    let needed = refs + graph + MIN_MESSAGE_WIDTH + after + COLUMN_GAP;
    let room = view.list_width.unwrap_or(f32::INFINITY);
    let overflows = needed > room;
    // The last title stops before the button of the columns.
    let width = match overflows {
        true => needed + COLUMNS_BUTTON - COLUMN_GAP,
        false => view.list_width.unwrap_or(0.0),
    };
    let width = px(width * view.zoom());
    let room = px(view.list_width.unwrap_or(0.0) * view.zoom());
    Span {
        width,
        scrolled: view.sideways.fit(width, room),
        overflows,
    }
}

impl Span {
    /// The end of a row, after its last column.
    fn end(&self) -> f32 {
        match self.overflows {
            true => COLUMNS_BUTTON,
            false => COLUMN_GAP,
        }
    }

    /// Lays `content` on the whole width, where it is scrolled to.
    fn place(&self, content: impl IntoElement) -> Div {
        div()
            .relative()
            .h_full()
            .map(|place| match self.overflows {
                true => place.left(-self.scrolled).w(self.width),
                false => place.w_full(),
            })
            .child(content)
    }

    fn row(&self, row: AnyElement) -> AnyElement {
        match self.overflows {
            true => div()
                .size_full()
                .overflow_hidden()
                .child(self.place(row))
                .into_any_element(),
            false => row,
        }
    }
}

/// Column headers, then the virtualized commit rows.
pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> impl IntoElement {
    let refs_end = column_width(view, SizedColumn::Refs, cx);
    let graph_end = refs_end + column_width(view, SizedColumn::Graph, cx);
    let span = span(view, cx);
    let handles = div()
        .size_full()
        .child(handle(SizedColumn::Refs, refs_end, view, cx))
        .child(handle(SizedColumn::Graph, graph_end, view, cx))
        .child(optional_handles(view, graph_end, span.end(), cx));
    let list = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .child(header(view, span, cx))
        .child(scrolling(
            "commit-scroll",
            v_virtual_list(
                cx.entity(),
                "commit-rows",
                view.row_sizes.clone(),
                move |view, range, _, cx| {
                    let above = view.rows_above();
                    let row_at = |i: usize| i.saturating_sub(above);
                    let shown = row_at(range.start)..row_at(range.end);
                    let first = shown.start;
                    view.ready_texts(shown.clone(), cx);
                    let lines = view.snapshot().map(|s| s.graph.rows(shown));
                    let lines = lines.unwrap_or_default();
                    range
                        .map(|i| match i.checked_sub(above) {
                            Some(row) => match lines.get(row - first) {
                                Some(line) => span.row(render_row(view, row, line, span.end(), cx)),
                                None => incomplete::render_row(view, cx),
                            },
                            None => span.row(working::render_row(view, cx)),
                        })
                        .collect()
                },
            ),
            &view.scroll,
            px(0.),
        ))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .child(span.place(handles)),
        )
        .child(measure(view, cx))
        .child(wheel(view, cx))
        .children(tracker(view, cx))
        .horizontal_scrollbar(&view.sideways);
    div().size_full().px(zoomed(LIST_INSET)).child(list)
}

/// The edges of the optional columns, all along the list: laid out like the header, with nothing else in it.
fn optional_handles(
    view: &RepoView,
    graph_end: f32,
    end: f32,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let edges: Vec<_> = shown_columns(view.columns())
        .map(|c| {
            let width = column_width(view, c.sized, cx);
            div()
                .relative()
                .h_full()
                .w(zoomed(width))
                .flex_none()
                .ml(zoomed(COLUMN_GAP))
                // Its left edge, in the middle of the gap before it.
                .child(handle(c.sized, -COLUMN_GAP / 2.0, view, cx))
        })
        .collect();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .pl(zoomed(graph_end))
        .pr(zoomed(end))
        .child(div().flex_1().min_w(zoomed(MIN_MESSAGE_WIDTH)))
        .children(edges)
}

/// Titles aligned on the row cells; right click or the button opens the column menu.
fn header(view: &RepoView, span: Span, cx: &mut Context<RepoView>) -> impl IntoElement {
    let columns = view.columns();
    let menu = ColumnMenu {
        columns,
        resized: view.column_widths() != ColumnWidths::default(),
        list_focus: view.list_focus.clone(),
        view: cx.entity().downgrade(),
    };
    let graph_width = column_width(view, SizedColumn::Graph, cx);
    let muted = cx.theme().muted_foreground;
    let optional: Vec<_> = shown_columns(columns)
        .map(|c| (c, column_width(view, c.sized, cx)))
        .collect();
    let cell = |id: &'static str, text: &SharedString| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .h_full()
            .flex()
            .items_center()
            .truncate()
    };
    let title = |id: &'static str, key: &str| {
        let text: SharedString = t!(key).into_owned().into();
        cell(id, &text).child(div().min_w_0().truncate().child(text))
    };
    let refs_title: SharedString = t!("columns.refs").into_owned().into();
    let refs_width = column_width(view, SizedColumn::Refs, cx);
    let graph_title: SharedString = t!("columns.graph").into_owned().into();
    let button_menu = menu.clone();
    let titles = div()
        .size_full()
        .flex()
        .items_center()
        .pr(zoomed(span.end()))
        .child(
            cell("header-refs", &refs_title)
                .w(zoomed(refs_width))
                .flex_none()
                .map(|cell| match refs_width < REFS_TITLE_WIDTH {
                    true => cell
                        .pl_1()
                        .child(small_label().child(Icon::new(icons::TAG).xsmall())),
                    false => cell
                        .pl_2()
                        .child(div().min_w_0().truncate().child(refs_title.clone())),
                }),
        )
        .child(
            cell("header-graph", &graph_title)
                .w(zoomed(graph_width))
                .flex_none()
                .map(|cell| match graph_width < GRAPH_TITLE_WIDTH {
                    true => cell
                        .justify_center()
                        .child(Icon::new(icons::BRANCH).xsmall()),
                    false => cell.pl(zoomed(HANDLE)).child(graph_title.clone()),
                }),
        )
        .child(
            title("header-message", "columns.message")
                .flex_1()
                .min_w(zoomed(MIN_MESSAGE_WIDTH))
                .pl(zoomed(MESSAGE_INSET)),
        )
        .children(optional.into_iter().map(|(c, width)| {
            title(c.header_id, c.title_key)
                .w(zoomed(width))
                .flex_none()
                .ml(zoomed(COLUMN_GAP))
        }));
    div()
        .id("commit-header")
        .test_support()
        .relative()
        .h(zoomed(HEADER_HEIGHT))
        .w_full()
        .flex_none()
        .text_xs()
        .text_color(muted)
        .child(
            div()
                .size_full()
                // Scrolled titles stop before the button.
                .when(span.overflows, |titles| {
                    titles.w(px(view.list_width.unwrap_or(0.0) - COLUMNS_BUTTON) * view.zoom())
                })
                .overflow_hidden()
                .child(span.place(titles)),
        )
        .child(
            div()
                .id("columns-menu")
                .test_support()
                .absolute()
                .right_1()
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .child(
                    Button::new("columns-button")
                        .icon(icons::COLUMNS_MENU)
                        .ghost()
                        .xsmall()
                        .tooltip(t!("columns.menu_tooltip"))
                        .dropdown_menu(move |menu, _, _| button_menu.fill(menu)),
                ),
        )
        .context_menu(move |popup, _, _| menu.fill(popup))
}

/// Menu of the headers: check items for the optional columns, whose actions go to the commit list,
/// then the way back to the first widths.
#[derive(Clone)]
struct ColumnMenu {
    columns: Columns,
    resized: bool,
    list_focus: FocusHandle,
    view: WeakEntity<RepoView>,
}

impl ColumnMenu {
    fn fill(&self, menu: PopupMenu) -> PopupMenu {
        let view = self.view.clone();
        menu.action_context(self.list_focus.clone())
            .menu_with_check(
                t!("columns.menu.author"),
                self.columns.author,
                Box::new(ToggleAuthorColumn),
            )
            .menu_with_check(
                t!("columns.menu.date"),
                self.columns.date,
                Box::new(ToggleDateColumn),
            )
            .menu_with_check(
                t!("columns.menu.sha"),
                self.columns.sha,
                Box::new(ToggleShaColumn),
            )
            .separator()
            .item(
                PopupMenuItem::new(t!("columns.menu.reset_widths"))
                    .disabled(!self.resized)
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| view.reset_column_widths(cx));
                    }),
            )
    }
}

/// Box as wide as a label that is a single icon, for a title above them.
fn small_label() -> Div {
    div().w(zoomed(SMALL_LABEL)).flex().justify_center()
}

/// What the commit menu can copy for one row.
struct CommitCopies {
    sha: String,
    short_sha: String,
    summary: String,
    refs: Vec<String>,
}

/// Right-click menu of a commit: copies its SHA, summary or one of its branch and tag names.
/// Ends with what the commit of the row can be compared with: the files on disk, and the commit
/// selected before the right click, by its name.
fn commit_menu(
    menu: PopupMenu,
    copies: &CommitCopies,
    create_branch: (WeakEntity<RepoView>, CommitId),
    is_head: bool,
    stash: Option<GitRef>,
    compare: (WeakEntity<RepoView>, usize, Option<String>, bool),
    picks: Vec<PickEntry>,
) -> PopupMenu {
    let copy = |label: SharedString, text: &str| {
        let text = text.to_owned();
        PopupMenuItem::new(label).on_click(move |_, _, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
    };
    let mut menu = menu
        .item(copy(t!("commit_menu.copy_sha").into(), &copies.sha))
        .item(copy(
            t!("commit_menu.copy_short_sha").into(),
            &copies.short_sha,
        ))
        .item(copy(t!("commit_menu.copy_summary").into(), &copies.summary));
    if !copies.refs.is_empty() {
        menu = menu.separator();
        for name in &copies.refs {
            menu = menu.item(copy(t!("commit_menu.copy_ref", name = name).into(), name));
        }
    }
    let (view, at) = create_branch;
    if !picks.is_empty() {
        menu = pick_menu(menu, picks, &view);
    }
    if is_head {
        let view = view.clone();
        menu = menu
            .separator()
            .item(
                PopupMenuItem::new(t!("commit.amend.menu")).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| view.amend_last_commit(cx));
                }),
            );
    }
    let is_stash = stash.is_some();
    menu = match stash {
        Some(stash) => stash_entries(menu.separator(), &stash, &view),
        None => {
            let (tag_view, tag_at) = (view.clone(), at.clone());
            let (worktree_view, worktree_at) = (view.clone(), at.clone());
            menu.separator()
                .item(PopupMenuItem::new(t!("branch.create.menu")).on_click(
                    move |_, window, cx| {
                        let _ =
                            view.update(cx, |view, cx| view.ask_new_branch(at.clone(), window, cx));
                    },
                ))
                .item(
                    PopupMenuItem::new(t!("tag.create.menu")).on_click(move |_, window, cx| {
                        let at = tag_at.clone();
                        let _ = tag_view.update(cx, |view, cx| view.ask_new_tag(at, window, cx));
                    }),
                )
                .item(
                    PopupMenuItem::new(t!("worktree.create.menu_commit")).on_click(
                        move |_, window, cx| {
                            let source = WorktreeSource::Commit(worktree_at.clone());
                            let _ = worktree_view
                                .update(cx, |view, cx| view.ask_new_worktree(source, window, cx));
                        },
                    ),
                )
        }
    };
    let (entity, row, name, is_merge) = compare;
    let now = entity.clone();
    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(t!("compare.with_now")).on_click(move |_, _, cx: &mut App| {
                let _ = now.update(cx, |view, cx| view.compare_row_with_now(row, cx));
            }),
        );
    if !is_stash {
        menu = menu.item(commit_export(&entity, is_merge));
    }
    if let Some(name) = name {
        menu = menu.item(
            PopupMenuItem::new(t!("commit_menu.compare_with", name = name)).on_click(
                move |_, _, cx: &mut App| {
                    let _ = entity.update(cx, |view, cx| view.compare_with_previous(row, cx));
                },
            ),
        );
    }
    menu
}

/// Under the menu of a commit, the menu of each branch that is on it.
fn branch_menus(
    menu: PopupMenu,
    id: &CommitId,
    view: &WeakEntity<RepoView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let branches: Vec<GitRef> = view.upgrade().map_or(Vec::new(), |view| {
        let refs = view.read(cx).snapshot().map_or(&[][..], |s| &s.refs);
        let on_it = refs.iter().filter(|r| r.target == *id && is_branch(r));
        on_it.cloned().collect()
    });
    if branches.is_empty() {
        return menu;
    }
    branches.into_iter().fold(menu.separator(), |menu, branch| {
        let (name, view) = (branch.name.clone(), view.clone());
        menu.submenu(name, window, cx, move |menu, _, cx| {
            ref_menu(menu, &branch, &view, cx)
        })
    })
}

/// Start of a row that is not a commit: its graph cell, then its text.
pub(super) fn row_frame(
    view: &RepoView,
    row: &GraphRow,
    content: CellContent<'_>,
    text: SharedString,
    selected: bool,
    cx: &App,
) -> Div {
    let refs_width = column_width(view, SizedColumn::Refs, cx);
    div()
        .h(zoomed(skin(cx).commit_row))
        .w_full()
        .flex()
        .items_center()
        .pr(zoomed(COLUMN_GAP))
        .rounded(zoomed(skin(cx).row_radius))
        .text_size(zoomed(skin(cx).text))
        .relative()
        .when(selected && !skin(cx).has_bands(), |row| {
            row.bg(selection(cx))
        })
        .children(lane_band(view, usize::MAX, row.lane, selected, cx))
        .child(div().w(zoomed(refs_width)).h_full().flex_none())
        .child(graph_cell(
            usize::MAX,
            row,
            content,
            graph_column(view, cx).scaled(view.zoom()),
            cx,
        ))
        .child(message_cell(text, cx))
}

/// The color of its lane behind a row, from its node to its end, where the theme draws one.
fn lane_band(
    view: &RepoView,
    row: usize,
    lane: usize,
    selected: bool,
    cx: &App,
) -> Option<AnyElement> {
    let look = skin(cx);
    let opacity = match selected {
        true => look.selected_band_opacity,
        false => look.band_opacity,
    };
    look.has_bands().then(|| {
        let refs_width = column_width(view, SizedColumn::Refs, cx);
        let node_x = graph_column(view, cx).node_x(lane);
        div()
            .id(("lane-band", row))
            .test_support()
            .absolute()
            .left(zoomed(refs_width + node_x))
            .right_0()
            .top(zoomed(BAND_INSET))
            .bottom(zoomed(BAND_INSET))
            .rounded_full()
            .bg(lane_hsla(lane, cx).opacity(opacity))
            .into_any_element()
    })
}

/// The text on one line.
fn message_cell(text: SharedString, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w(zoomed(MIN_MESSAGE_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .pl(zoomed(MESSAGE_INSET))
        .when(skin(cx).strong_messages, |cell| {
            cell.font_weight(FontWeight::SEMIBOLD)
        })
        .child(div().flex_1().min_w_0().truncate().child(text))
}

fn render_row(
    view: &RepoView,
    row: usize,
    line: &GraphRow,
    end: f32,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let Some(snapshot) = view.snapshot() else {
        return div().into_any_element();
    };
    let commit = &snapshot.commits[row];
    let summary: SharedString = display_summary(&commit.summary, snapshot.is_stash(row))
        .to_owned()
        .into();
    let selected = view.is_chosen(row);
    // The commits a search did not find step back; the lines of the graph stay whole.
    let opacity = view.row_opacity(row);
    // While a branch is dragged, only the labels count.
    let text_opacity = view.is_dragging(cx).then_some(DRAG_TEXT).or(opacity);
    let lane = line.lane;
    let node = if snapshot.is_stash(row) {
        NodeStyle::Stash
    } else if commit.parents.len() >= 2 {
        NodeStyle::MergeDot
    } else {
        NodeStyle::Initials(initials(&commit.author.name))
    };
    let copies = CommitCopies {
        sha: commit.id.to_string(),
        short_sha: commit.id.short().to_owned(),
        summary: summary.to_string(),
        refs: snapshot
            .labels(row)
            .iter()
            .filter(|l| l.kind != LabelKind::Head)
            .map(|l| l.text.clone())
            .collect(),
    };
    let id = commit.id.clone();
    let is_head = snapshot.head.target() == Some(&commit.id);
    let is_merge = commit.parents.len() > 1;
    let opened = (!snapshot.is_stash(row)).then(|| commit.id.clone());
    let mut stashes = snapshot.refs.iter().filter(|r| r.kind == RefKind::Stash);
    let stash = stashes.find(|r| r.target == commit.id).cloned();
    let columns = view.columns();
    let entity = cx.entity().downgrade();
    let theme = cx.theme();
    let hover = theme.list_hover;
    let muted = muted_on(selected, cx);
    let now = now_seconds();
    let optional_text = |column: Column| match column {
        Column::Author => commit.author.name.clone(),
        Column::Date => relative_date(commit.author.time, now),
        Column::Sha => commit.id.short().to_owned(),
    };

    div()
        .id(("commit-row", row))
        .test_support()
        .aria_label(summary.clone())
        .h(zoomed(skin(cx).commit_row))
        .w_full()
        .flex()
        .items_center()
        .pr(zoomed(end))
        .rounded(zoomed(skin(cx).row_radius))
        .text_size(zoomed(skin(cx).text))
        .relative()
        .map(|row| match selected {
            true if skin(cx).has_bands() => row,
            true => row.bg(selection(cx)),
            false => row.hover(move |row| row.bg(hover)),
        })
        .children(lane_band(view, row, lane, selected, cx).filter(|_| !view.is_faded(row)))
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            // With a key held, the clicks only select.
            let is_double = event.click_count() == 2 && !event.modifiers().modified();
            if let Some(id) = opened.clone().filter(|_| is_double) {
                return view.ask_checkout(id, window, cx);
            }
            view.list_focus.focus(window, cx);
            view.click_row(row, event.modifiers(), cx);
        }))
        .child(
            div()
                .flex_none()
                .h_full()
                .when_some(opacity, |cell, opacity| cell.opacity(opacity))
                .child(refs_cell(
                    row,
                    snapshot.labels(row),
                    lane,
                    view,
                    cx,
                    tag_label(snapshot, names_of(snapshot.labels(row))),
                    busy_label(view, names_of(snapshot.labels(row))),
                )),
        )
        .child({
            let content = CellContent {
                node,
                dotted: snapshot.dotted(row),
                opacity,
                bright: view.bright_line(),
            };
            graph_cell(
                row,
                line,
                content,
                graph_column(view, cx).scaled(view.zoom()),
                cx,
            )
        })
        .child(
            message_cell(summary, cx)
                .id(("commit-message", row))
                .test_support()
                .when_some(text_opacity, |cell, opacity| cell.opacity(opacity)),
        )
        .children(shown_columns(columns).map(|c| {
            div()
                .id((c.cell_id, row))
                .test_support()
                .w(zoomed(column_width(view, c.sized, cx)))
                .flex_none()
                .ml(zoomed(COLUMN_GAP))
                .truncate()
                .text_color(muted)
                .when_some(
                    text_opacity.filter(|_| view.is_dragging(cx) || view.is_faded(row)),
                    |cell, opacity| cell.opacity(opacity),
                )
                .child(optional_text(c.column))
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |view, _, window, cx| {
                view.list_focus.focus(window, cx);
                if view.has_several() && view.is_chosen(row) {
                    return;
                }
                view.remember_compare_base(row);
                view.select_row(row, cx);
            }),
        )
        .context_menu(move |menu, window, cx| {
            let menu = roomy(menu, window);
            if let Some(view) = entity.upgrade()
                && view.read(cx).has_several()
            {
                let view = view.read(cx);
                let entries = view.selection_entries();
                return selection_menu(menu, &entity, &view.chosen_commits(), entries);
            }
            let selected_before = entity
                .upgrade()
                .and_then(|view| view.read(cx).compare_base_label());
            let compare = (entity.clone(), row, selected_before, is_merge);
            let picks = match (&stash, entity.upgrade()) {
                (None, Some(view)) => view.read(cx).pick_entries(&id),
                _ => Vec::new(),
            };
            let menu = commit_menu(
                menu,
                &copies,
                (entity.clone(), id.clone()),
                is_head,
                stash.clone(),
                compare,
                picks,
            );
            branch_menus(menu, &id, &entity, window, cx)
        })
        .into_any_element()
}

/// The branches and tags of a row: HEAD gives its place to them, and stays alone without any.
fn names_of(labels: &[RefLabel]) -> &[RefLabel] {
    match labels {
        [head, names @ ..] if head.kind == LabelKind::Head && !names.is_empty() => names,
        _ => labels,
    }
}

/// The branches that a label stands for, by full name: a remote one, a local one, or both.
fn branch_names(label: &RefLabel) -> [Option<String>; 2] {
    let LabelKind::Branch { local, remote, .. } = &label.kind else {
        return [None, None];
    };
    let name = &label.text;
    let remote = remote.as_ref();
    [
        remote.map(|remote| format!("refs/remotes/{remote}/{name}")),
        local.then(|| format!("refs/heads/{name}")),
    ]
}

/// Every label of a row, one on each line.
fn names_tip(labels: &[RefLabel]) -> String {
    let mut lines: Vec<String> = labels.iter().take(MAX_NAMES).map(label_line).collect();
    if labels.len() > MAX_NAMES {
        lines.push(format!("+{}", labels.len() - MAX_NAMES));
    }
    lines.join("\n")
}

/// The first label of a row, when it is a tag: what it is, its name and its commit.
struct TagLabel {
    tip: String,
    name: String,
    at: CommitId,
}

fn tag_label(snapshot: &RepoSnapshot, labels: &[RefLabel]) -> Option<TagLabel> {
    let first = labels.first().filter(|l| l.kind == LabelKind::Tag)?;
    let tag = snapshot.tag(&first.text)?;
    Some(TagLabel {
        tip: tag_summary(tag),
        name: tag.name.clone(),
        at: tag.commit.clone()?,
    })
}

/// The other worktree that has the branch of the first label, said on the label.
fn busy_label(view: &RepoView, labels: &[RefLabel]) -> Option<String> {
    let first = labels.first()?;
    let LabelKind::Branch { local: true, .. } = first.kind else {
        return None;
    };
    let snapshot = view.snapshot()?;
    let worktree = snapshot.worktree_using(&first.text, view.path())?;
    Some(t!("worktree.used_by", path = home_path(&worktree.path)).into_owned())
}

/// Where a ref is, as icons after its name: on this computer, on a remote, or both.
fn places(kind: &LabelKind) -> Vec<(&'static str, IconName)> {
    match kind {
        LabelKind::Head => Vec::new(),
        LabelKind::Tag => vec![("label-tag", icons::TAG)],
        LabelKind::Branch { local, remote, .. } => {
            let here = local.then_some(("label-local", icons::LOCAL));
            let there = remote.is_some().then_some(("label-remote", icons::REMOTE));
            here.into_iter().chain(there).collect()
        }
    }
}

/// The same in words, with the full name that the label may cut.
fn branch_tip(label: &RefLabel) -> Option<String> {
    if label.kind == LabelKind::Head {
        return Some(format!("{}\n{}", label.text, t!("commit.checkout.none")));
    }
    let LabelKind::Branch {
        local,
        remote,
        head,
    } = &label.kind
    else {
        return None;
    };
    let current = head.then(|| t!("label.current").into_owned());
    let here = local.then(|| t!("label.local").into_owned());
    let there = remote
        .as_ref()
        .map(|remote| t!("label.remote", remote = remote).into_owned());
    let places = [current, here, there].into_iter().flatten();
    Some(format!(
        "{}\n{}",
        label.text,
        places.collect::<Vec<_>>().join(", ")
    ))
}

/// First ref of the row, then "+N" for the others, linked to the node by a thin line.
/// A double click on it opens that first branch.
fn refs_cell(
    row: usize,
    labels: &[RefLabel],
    lane: usize,
    view: &RepoView,
    cx: &Context<RepoView>,
    tag: Option<TagLabel>,
    busy: Option<String>,
) -> AnyElement {
    let width = column_width(view, SizedColumn::Refs, cx);
    let cell = div()
        .w(zoomed(width))
        .h_full()
        .flex_none()
        .flex()
        .items_center();
    let names = names_of(labels);
    let Some(first) = names.first().cloned() else {
        return cell.into_any_element();
    };
    let first_name = first.text.clone();
    let others = (names.len() > 1).then(|| format!("+{}", names.len() - 1));
    let text = match &others {
        None => first_name.clone(),
        Some(others) => format!("{first_name} {others}"),
    };
    let is_head = matches!(
        labels[0].kind,
        LabelKind::Head | LabelKind::Branch { head: true, .. }
    );
    let icon = |(id, icon): (&'static str, IconName)| {
        div()
            .id((id, row))
            .test_support()
            .flex_none()
            .child(Icon::new(icon).xsmall())
    };
    let current = is_head.then_some(("label-current", icons::CURRENT));
    let has_pin = labels
        .iter()
        .filter_map(|label| view.label_ref(label))
        .any(|branch| view.is_pinned(&branch));
    let mut places = places(&first.kind);
    if has_pin {
        places.insert(0, ("label-pin", icons::PINNED));
    }
    let shown = places.len() + usize::from(is_head) + usize::from(busy.is_some());
    let name_room = width - 16. - 2. * LABEL_PADDING - shown as f32 * LABEL_ICON;
    let outlined = skin(cx).labels == LabelStyle::Outlined;
    let dot_room = if outlined { LABEL_DOT + 4. } else { 0. };
    let small = name_room - dot_room < LABEL_NAME;
    let pull = branch_names(&first)
        .into_iter()
        .flatten()
        .find_map(|branch| {
            let ink = LabelColors::of_lane(lane_hsla(lane, cx), is_head, cx).ink;
            forge::label_mark(view, &branch, row, ink)
        });
    let (pull, pull_tip) = pull.unzip();
    // The name needs the room more than the number, which the bubble says too.
    let pull = pull.filter(|_| name_room - dot_room - LABEL_PULL >= LABEL_NAME);
    let tip = tag.as_ref().map(|tag| tag.tip.clone()).or(busy.clone());
    let tip = match (tip, pull_tip) {
        (Some(tip), Some(pull)) => Some(format!("{tip}\n{pull}")),
        (None, Some(pull)) => {
            let branch = branch_tip(&first).unwrap_or_default();
            Some(format!("{branch}\n{pull}"))
        }
        (tip, None) => tip,
    };
    let tip = match labels.len() {
        1 => tip.map(|tip| match small {
            true => format!("{text}\n{tip}"),
            false => tip,
        }),
        // What is said of the first name only follows the list when it is the only one.
        _ => {
            let said = tip.filter(|_| names.len() == 1 || busy.is_some());
            let lines = [Some(names_tip(labels)), said].into_iter().flatten();
            Some(lines.collect::<Vec<_>>().join("\n"))
        }
    };
    let color = lane_hsla(lane, cx);
    let colors = LabelColors::of_lane(color, is_head, cx);
    let LabelColors { fill, ink, line } = colors;
    let branch = view.label_ref(&first);
    let drag = branch.as_ref().map(|branch| view.drag_state(branch, cx));
    let view = cx.entity().downgrade();
    let view_for_menu = view.clone();
    let view_for_drop = view.clone();
    cell.pl_1()
        .child(
            div()
                .id(("ref-label", row))
                .test_support()
                .aria_label(text.clone())
                .max_w(zoomed(width - 16.))
                .h(zoomed(LABEL_HEIGHT))
                .px(zoomed(LABEL_PADDING))
                .flex()
                .items_center()
                .gap_1()
                .overflow_hidden()
                .rounded(zoomed(skin(cx).label_radius))
                .bg(fill)
                .when_some(line, |label, line| label.border_1().border_color(line))
                .text_color(ink)
                .text_size(zoomed(LABEL_TEXT))
                .when(is_head, |label| label.font_weight(FontWeight::MEDIUM))
                .when_some(tip.or_else(|| branch_tip(&first)), |label, tip| {
                    label.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .when_some(branch.zip(drag), |label, (branch, drag)| {
                    let label = branch_hover::hoverable(label, &branch, view_for_drop.clone());
                    branch_drop::draggable(label, &branch, colors, drag, view_for_drop, cx)
                })
                .on_click(move |event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        // The row would take the keyboard from the question.
                        cx.stop_propagation();
                        let _ = view.update(cx, |view, cx| view.open_label(&first, window, cx));
                    }
                })
                .map(|label| match small {
                    // One whole icon: the bubble has the rest.
                    true => {
                        let icons = current.into_iter().chain(places);
                        label
                            // Without its dot, the icon has the color of the lane.
                            .when(outlined && !is_head, |label| label.text_color(color))
                            .px_0()
                            .w(zoomed(SMALL_LABEL))
                            .justify_center()
                            .children(icons.take(1).map(icon))
                    }
                    false => label
                        .when(busy.is_some(), |label| {
                            label.child(icon(("busy-label", icons::WORKTREE)))
                        })
                        .children(outlined.then(|| {
                            div()
                                .id(("label-dot", row))
                                .test_support()
                                .flex_none()
                                .size(zoomed(LABEL_DOT))
                                .rounded_full()
                                .bg(color)
                        }))
                        .children(current.map(icon))
                        .child(div().min_w_0().truncate().child(first_name))
                        .children(pull)
                        // A long name is cut, the count never is.
                        .children(others.map(|others| {
                            div()
                                .id(("label-others", row))
                                .test_support()
                                .flex_none()
                                .child(others)
                        }))
                        .children(places.into_iter().map(icon)),
                })
                .map(|label| match tag {
                    Some(tag) => label
                        .context_menu(move |menu, _, cx| {
                            tag_entries(menu, &tag.name, &tag.at, &view_for_menu, cx)
                        })
                        .into_any_element(),
                    None => label.into_any_element(),
                }),
        )
        .into_any_element()
}
