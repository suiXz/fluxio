//! Between the columns of the conflict editor: the band that links each block to its place in the
//! result, and the buttons of the block, beside the text and never over it.

use std::ops::Range;

use fluxio_core::{Chunk, ConflictFile, ConflictShape, ThreeWay};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{EditorState, InputHitArea, RopeExt};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ContentMask, Context, Entity, Hsla, PathBuilder, Pixels,
    SharedString, TestSupportExt, WeakEntity, Window, anchored, canvas, div, point, prelude::*, px,
};
use rust_i18n::t;

use super::actions::{ChangeBlock, MergeSimple, TakeBoth, TakeLeft, TakeRight};
use super::conflict_editor::{Columns, OpenConflict, rows_of};
use super::repo_view::RepoView;
use super::shortcuts::written_for;
use super::signs::Sign;
use super::theme::skin;
use super::zoomed;
use crate::i18n::{copy_menu, edit_menu};
use crate::model::conflict_list::index_of;
use crate::model::merge_result::{Block, BlockState, MergeResult, Side};

/// Side of a button, without the zoom: a line of text holds it.
const BUTTON: f32 = 22.;
/// Room for the two buttons of a block.
const MARGIN: f32 = 2. * BUTTON + 8.;
/// Around the text of a column.
const PADDING: f32 = 4.;
/// What a block without any line still shows.
const THIN: f32 = 2.;

/// What a conflict becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Side(Side),
    Both,
    Simple,
    /// Neither side: the lines stay as they were.
    Original,
    /// Back to be chosen.
    Again,
}

/// What a button or a menu does to one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Choose(usize, Choice),
    /// Takes a change merged by itself out of the result, or puts it back.
    Toggle(usize),
    /// Takes a line of a conflict, counted from its first one, or takes it out.
    Line(usize, Side, usize),
    /// Takes the lines from one to another, the last one left out.
    Lines(usize, Side, usize, usize),
}

/// The color of a conflict, by its state.
pub(super) fn conflict_color(state: BlockState, cx: &App) -> Hsla {
    let theme = cx.theme();
    match state {
        BlockState::Open => theme.warning,
        BlockState::Edited => theme.info,
        BlockState::Taken(_)
        | BlockState::Both(_)
        | BlockState::Lines(_)
        | BlockState::Merged
        | BlockState::Original => theme.success,
    }
    .opacity(0.18)
}

/// The color of a change merged by itself, paler once it is out of the result.
pub(super) fn change_color(state: BlockState, cx: &App) -> Hsla {
    let opacity = match state {
        BlockState::Open => 0.07,
        _ => 0.16,
    };
    cx.theme().muted_foreground.opacity(opacity)
}

/// The lines of a chunk in the column of a side.
pub(super) fn rows_in(chunk: &Chunk, side: Side) -> Range<usize> {
    match side {
        Side::Left => chunk.ours.clone(),
        Side::Right => chunk.theirs.clone(),
    }
}

/// The rows of a block in the column of the middle: in the result, or in the original.
pub(super) fn middle_rows(
    three: &ThreeWay,
    columns: &Columns,
    block: &Block,
    cx: &App,
) -> Range<usize> {
    if columns.shows_original {
        return three.chunks[block.chunk].base.clone();
    }
    let rope = columns.middle.read(cx).text();
    let row = |offset| rope.offset_to_point(offset).row;
    let end = rope.offset_to_point(block.range.end);
    let start = row(block.range.start);
    // Without its line ending, the last line still counts.
    start..end.row + usize::from(end.column > 0 && !block.range.is_empty())
}

/// From where to where some rows are on the screen; the ones scrolled away are put just outside.
fn extent(state: &EditorState, rows: Range<usize>) -> [Pixels; 2] {
    let shown = state.input_bounds();
    let outside = px(2. * BUTTON);
    let middle = point(shown.center().x, shown.center().y);
    let seen = state.hit_test(middle).and_then(|hit| hit.row);
    let missing = |row: usize| match seen {
        Some(seen) if row < seen => shown.top() - outside,
        _ => shown.bottom() + outside,
    };
    let top = |row: usize| state.row_bounds(row).map(|bounds| bounds.top());
    let bottom = |row: usize| state.row_bounds(row).map(|bounds| bounds.bottom());
    let above = rows.start.checked_sub(1).and_then(bottom);
    let start = top(rows.start).or(above);
    let start = start.unwrap_or_else(|| missing(rows.start));
    if rows.is_empty() {
        return [start, start + px(THIN)];
    }
    let end = bottom(rows.end - 1).unwrap_or_else(|| missing(rows.end - 1));
    [start, end.max(start + px(THIN))]
}

/// The place of a block beside the result: on its side, then in the result.
struct Link {
    side: [Pixels; 2],
    result: [Pixels; 2],
    color: Hsla,
}

/// A button of a margin, in window coordinates.
struct Spot {
    id: (&'static str, usize),
    x: Pixels,
    y: Pixels,
    gesture: Gesture,
    mark: AnyElement,
}

/// The room of the buttons and of the bands of a side; it remembers where it is.
pub(super) fn room(side: Side, columns: &Columns) -> impl IntoElement {
    let margins = columns.margins.clone();
    let measure = move |bounds, _: &mut Window, _: &mut App| {
        let mut all = margins.get();
        all[index_of(side)] = bounds;
        margins.set(all);
    };
    div()
        .flex_none()
        .w(zoomed(MARGIN))
        .child(canvas(measure, |_, _, _, _| {}).size_full())
}

/// What stands between the columns, over them for the pointer but not for the eye.
pub(super) fn render(
    open: &OpenConflict,
    file: &ConflictFile,
    columns: &Columns,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> Vec<AnyElement> {
    let (ConflictShape::Text(three), Some(result)) = (&file.shape, &open.result) else {
        return Vec::new();
    };
    let mut drawn = Vec::new();
    let mut places = Vec::new();
    for side in [Side::Left, Side::Right] {
        let (links, spots) = margin(side, three, result, columns, cx);
        let edges = links.iter().flat_map(|link| [link.side, link.result]);
        places.extend(edges.flatten());
        let room = columns.margins.get()[index_of(side)];
        places.extend([room.left(), room.right()]);
        drawn.push(bands(side, links, columns, cx));
        drawn.extend(spots.into_iter().map(|spot| spot_button(spot, cx)));
        drawn.extend(line_buttons(side, three, result, columns, cx));
    }
    // The editors lay their lines out in this frame: what follows them is right in the next one.
    if columns.places.replace(places.clone()) != places {
        cx.on_next_frame(window, |_, _, cx| cx.notify());
    }
    drawn
}

fn margin(
    side: Side,
    three: &ThreeWay,
    result: &MergeResult,
    columns: &Columns,
    cx: &App,
) -> (Vec<Link>, Vec<Spot>) {
    let source = columns.of(side).read(cx);
    let middle = columns.shown_middle().read(cx);
    let link = |block: &Block, color| Link {
        side: extent(source, rows_in(&three.chunks[block.chunk], side)),
        result: extent(middle, middle_rows(three, columns, block, cx)),
        color,
    };
    let button = zoomed(BUTTON).to_pixels(cx.theme().font_size);
    let room = columns.margins.get()[index_of(side)];
    let ends = (
        room.left() + px(PADDING),
        room.right() - button - px(PADDING),
    );
    let (beside, facing) = match side {
        Side::Left => ends,
        Side::Right => (ends.1, ends.0),
    };
    let shown = middle.input_bounds();
    // At the first line shown of the block; none once the block is scrolled away.
    let height = |[start, end]: [Pixels; 2]| {
        let y = start.max(shown.top());
        (end > shown.top() && y + px(BUTTON / 2.) < shown.bottom()).then_some(y)
    };
    let arrow = match side {
        Side::Left => "»",
        Side::Right => "«",
    };
    let (mut links, mut spots) = (Vec::new(), Vec::new());
    for (index, block) in result.blocks().iter().enumerate() {
        let link = link(block, conflict_color(block.state, cx));
        let take = match side {
            Side::Left => "conflict-take-left",
            Side::Right => "conflict-take-right",
        };
        let mut spot = |id, x, y: Option<Pixels>, choice, mark| {
            spots.extend(y.map(|y| Spot {
                id: (id, index),
                x,
                y,
                gesture: Gesture::Choose(index, choice),
                mark,
            }));
        };
        let y = height(link.side);
        spot(
            take,
            beside,
            y,
            Choice::Side(side),
            arrow.into_any_element(),
        );
        let y = height(link.result);
        match side {
            _ if columns.shows_original => {}
            Side::Left if result.is_simple(index) => {
                let wand = Sign::Wand.into_any_element();
                spot("conflict-simple", facing, y, Choice::Simple, wand)
            }
            Side::Left => {}
            Side::Right => {
                let both = "⇅".into_any_element();
                spot("conflict-both", facing, y, Choice::Both, both)
            }
        }
        links.push(link);
    }
    for (index, block) in result.changes().iter().enumerate() {
        if result.change_side(index) != side {
            continue;
        }
        let link = link(block, change_color(block.state, cx));
        let mark = match block.state {
            BlockState::Taken(_) => Sign::Close.into_any_element(),
            _ => arrow.into_any_element(),
        };
        spots.extend(height(link.side).map(|y| Spot {
            id: ("conflict-change", index),
            x: beside,
            y,
            gesture: Gesture::Toggle(index),
            mark,
        }));
        links.push(link);
    }
    (links, spots)
}

/// Draws the bands of a margin, from the text of one column to the text of the other.
fn bands(side: Side, links: Vec<Link>, columns: &Columns, cx: &App) -> AnyElement {
    let middle = columns.shown_middle().read(cx).input_bounds();
    let before = match side {
        Side::Left => columns.left.read(cx).input_bounds(),
        Side::Right => middle,
    };
    let room = columns.margins.get()[index_of(side)];
    let padding = zoomed(PADDING).to_pixels(cx.theme().font_size);
    let (left, right) = (before.right(), room.right() + padding);
    let shown = Bounds::from_corners(point(left, middle.top()), point(right, middle.bottom()));
    let paint = move |_, _, window: &mut Window, _: &mut App| {
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            for link in links {
                let (from, to) = match side {
                    Side::Left => (link.side, link.result),
                    Side::Right => (link.result, link.side),
                };
                let is_hidden =
                    |[start, end]: [Pixels; 2]| end <= shown.top() || start >= shown.bottom();
                if !(is_hidden(from) && is_hidden(to)) {
                    paint_band([left, right], from, to, link.color, window);
                }
            }
        });
    };
    canvas(|_, _, _| {}, paint)
        .absolute()
        .size_full()
        .into_any_element()
}

fn paint_band(
    [left, right]: [Pixels; 2],
    from: [Pixels; 2],
    to: [Pixels; 2],
    color: Hsla,
    window: &mut Window,
) {
    let half = left + (right - left) / 2.;
    let mut path = PathBuilder::fill();
    path.move_to(point(left, from[0]));
    path.cubic_bezier_to(
        point(right, to[0]),
        point(half, from[0]),
        point(half, to[0]),
    );
    path.line_to(point(right, to[1]));
    path.cubic_bezier_to(
        point(left, from[1]),
        point(half, to[1]),
        point(half, from[1]),
    );
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The number of each line of a conflict of several, as a button that takes it.
fn line_buttons(
    side: Side,
    three: &ThreeWay,
    result: &MergeResult,
    columns: &Columns,
    cx: &Context<RepoView>,
) -> Vec<AnyElement> {
    let source = columns.of(side).read(cx);
    let (shown, width) = (source.input_bounds(), source.line_number_width());
    let theme = cx.theme();
    let (hover, border) = (theme.list_hover, theme.border);
    let mut buttons = Vec::new();
    for index in 0..result.blocks().len() {
        if !result.has_lines(index, three) {
            continue;
        }
        let rows = rows_in(&three.chunks[result.blocks()[index].chunk], side);
        let taken = result.taken_lines(index, side, three);
        for (line, row) in rows.enumerate() {
            let Some(place) = source.row_bounds(row) else {
                continue;
            };
            if place.top() < shown.top() - px(1.) || place.top() + px(BUTTON) > shown.bottom() {
                continue;
            }
            let is_taken = taken.contains(&line);
            let label = match is_taken {
                true => t!("conflict.line.leave", line = row + 1),
                false => t!("conflict.line.take", line = row + 1),
            };
            let tip = SharedString::from(label.to_string());
            let (fill, ink) = match is_taken {
                true => (theme.success, theme.background),
                false => (theme.background, theme.foreground),
            };
            let sign = match is_taken {
                true => Sign::Check,
                false => Sign::Add,
            };
            let id = match side {
                Side::Left => "conflict-line-left",
                Side::Right => "conflict-line-right",
            };
            let gesture = Gesture::Line(index, side, line);
            let button = div()
                .id((id, row))
                .test_support()
                .aria_label(label)
                .w(width - px(PADDING))
                .h(zoomed(BUTTON - 4.))
                .px_1()
                .flex()
                .items_center()
                .justify_between()
                .rounded(zoomed(skin(cx).button_radius))
                .border_1()
                .border_color(border)
                .bg(fill)
                .text_color(ink)
                .text_xs()
                .cursor_pointer()
                .when(!is_taken, |button| button.hover(move |b| b.bg(hover)))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                    view.change_block(gesture, window, cx)
                }))
                .child(sign.sized(8.))
                .child((row + 1).to_string());
            let at = point(place.left(), place.top());
            buttons.push(anchored().position(at).child(button).into_any_element());
        }
    }
    buttons
}

fn spot_button(spot: Spot, cx: &Context<RepoView>) -> AnyElement {
    let Spot {
        id,
        x,
        y,
        gesture,
        mark,
    } = spot;
    let (label, keys) = match gesture {
        Gesture::Choose(_, Choice::Side(Side::Left)) => {
            (t!("conflict.take_left"), written_for(&TakeLeft, cx))
        }
        Gesture::Choose(_, Choice::Side(Side::Right)) => {
            (t!("conflict.take_right"), written_for(&TakeRight, cx))
        }
        Gesture::Choose(_, Choice::Both) => (t!("conflict.take_both"), written_for(&TakeBoth, cx)),
        Gesture::Choose(_, Choice::Simple) => {
            (t!("conflict.merge_simple"), written_for(&MergeSimple, cx))
        }
        Gesture::Choose(_, Choice::Original) => (t!("conflict.keep_original"), None),
        Gesture::Choose(_, Choice::Again) => (t!("conflict.choose_again"), None),
        Gesture::Toggle(_) => (t!("conflict.toggle_change"), None),
        Gesture::Line(..) | Gesture::Lines(..) => (t!("conflict.line.take_this"), None),
    };
    let tip = match keys {
        Some(keys) => format!("{label} ({keys})"),
        None => label.to_string(),
    };
    let tip = SharedString::from(tip);
    let hover = cx.theme().list_hover;
    let button = div()
        .id(id)
        .test_support()
        .aria_label(label)
        .w(zoomed(BUTTON))
        .h(zoomed(BUTTON - 4.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(zoomed(skin(cx).button_radius))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .text_xs()
        .cursor_pointer()
        .hover(move |button| button.bg(hover))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            view.change_block(gesture, window, cx)
        }))
        .child(mark);
    anchored()
        .position(point(x, y))
        .child(button)
        .into_any_element()
}

/// Right-click menu of a column: what the block under the pointer can become, then the text.
pub(super) fn block_menu(
    column: Option<Side>,
    view: WeakEntity<RepoView>,
    state: &Entity<EditorState>,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    let state = state.downgrade();
    move |menu, window, cx| {
        let row = state.upgrade().and_then(|state| {
            let state = state.read(cx);
            let hit = state.context_menu_hit()?;
            match hit.area {
                InputHitArea::Text { offset, .. } => Some(state.text().offset_to_point(offset).row),
                _ => hit.row,
            }
        });
        let view = view.upgrade();
        let gestures = row.zip(view).map_or_else(Vec::new, |(row, view)| {
            view.read(cx).gestures_at(column, row, cx)
        });
        let has_block = !gestures.is_empty();
        let mut menu = menu;
        for (label, gesture) in gestures {
            menu = menu.menu(label, Box::new(ChangeBlock(gesture)));
        }
        if has_block {
            menu = menu.separator();
        }
        match column {
            Some(_) => copy_menu(menu),
            None => edit_menu(menu, window, cx),
        }
    }
}

/// What the line under the pointer can become, and the lines selected with it.
fn line_gestures(
    (three, columns, result): (&ThreeWay, &Columns, &MergeResult),
    block: usize,
    side: Side,
    row: usize,
    cx: &App,
) -> Vec<(String, Gesture)> {
    if !result.has_lines(block, three) {
        return Vec::new();
    }
    let rows = rows_in(&three.chunks[result.blocks()[block].chunk], side);
    let line = row - rows.start;
    let label = match result.taken_lines(block, side, three).contains(&line) {
        true => t!("conflict.line.leave_this"),
        false => t!("conflict.line.take_this"),
    };
    let mut gestures = vec![(label.into_owned(), Gesture::Line(block, side, line))];
    let source = columns.of(side).read(cx);
    let selected = source.selected_range();
    if !selected.is_empty() {
        let selected = rows_of(source.text(), &selected);
        let (start, end) = (selected.start.max(rows.start), selected.end.min(rows.end));
        if start + 1 < end {
            let text = t!("conflict.line.take_selected", from = start + 1, to = end);
            let lines = Gesture::Lines(block, side, start - rows.start, end - rows.start);
            gestures.push((text.into_owned(), lines));
        }
    }
    gestures
}

impl RepoView {
    /// What the block at this row of a column can become; no column stands for the result.
    pub fn gestures_at(
        &self,
        column: Option<Side>,
        row: usize,
        cx: &App,
    ) -> Vec<(String, Gesture)> {
        let Some((three, columns, result)) = self.open_conflict_parts() else {
            return Vec::new();
        };
        let holds = |block: &&Block| {
            let rows = match column {
                Some(side) => rows_in(&three.chunks[block.chunk], side),
                None => middle_rows(three, columns, block, cx),
            };
            rows.contains(&row)
        };
        let is_there = |block: &Block| holds(&block);
        if let Some(index) = result.blocks().iter().position(is_there) {
            let lines = column.map_or_else(Vec::new, |side| {
                line_gestures((three, columns, result), index, side, row, cx)
            });
            let mut choices = vec![
                (t!("conflict.take_left"), Choice::Side(Side::Left)),
                (t!("conflict.take_right"), Choice::Side(Side::Right)),
                (t!("conflict.take_both"), Choice::Both),
            ];
            if result.is_simple(index) {
                choices.push((t!("conflict.merge_simple_short"), Choice::Simple));
            }
            choices.push((t!("conflict.keep_original"), Choice::Original));
            if result.blocks()[index].state != BlockState::Open {
                choices.push((t!("conflict.choose_again"), Choice::Again));
            }
            let named = |(label, choice): (std::borrow::Cow<str>, _)| {
                (label.into_owned(), Gesture::Choose(index, choice))
            };
            return lines
                .into_iter()
                .chain(choices.into_iter().map(named))
                .collect();
        }
        let is_shown = |side| column.is_none_or(|column| column == side);
        let found = result.changes().iter().enumerate();
        let mut found =
            found.filter(|(index, block)| is_shown(result.change_side(*index)) && is_there(block));
        found.next().map_or_else(Vec::new, |(index, block)| {
            let label = match block.state {
                BlockState::Taken(_) => t!("conflict.remove_change"),
                _ => t!("conflict.restore_change"),
            };
            vec![(label.into_owned(), Gesture::Toggle(index))]
        })
    }

    pub fn change_block(&mut self, gesture: Gesture, window: &mut Window, cx: &mut Context<Self>) {
        match gesture {
            Gesture::Line(block, side, line) => self.choose_many(
                |result, three| {
                    let is_there = block < result.blocks().len();
                    is_there.then(|| result.toggle_line(block, side, line, three))?
                },
                window,
                cx,
            ),
            Gesture::Lines(block, side, start, end) => self.choose_many(
                |result, three| {
                    let is_there = block < result.blocks().len();
                    is_there.then(|| result.set_lines(block, side, start..end, true, three))?
                },
                window,
                cx,
            ),
            Gesture::Choose(block, choice) => self.choose(block, choice, window, cx),
            Gesture::Toggle(change) => self.choose_many(
                |result, three| {
                    let is_there = change < result.changes().len();
                    is_there.then(|| result.toggle_change(change, three))
                },
                window,
                cx,
            ),
        }
    }
}
