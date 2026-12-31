//! Selects text with the mouse in the diff and the blame, and copies it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Copy, SelectAll};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, Context, Div, HighlightStyle, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Stateful,
    StyledText, Task, TextLayout, canvas, combine_highlights, div, point, prelude::*, px,
};
use rust_i18n::t;

use super::actions::{CODE_VIEW, FindNext, FindPrevious};
use super::diff_view::{DiffItem, LINE_HEIGHT, SplitItem};
use super::repo_view::RepoView;
use super::zoomed;
use crate::model::text_selection::{Pane, TextPoint, TextSelection, Unit};
use crate::settings::DiffLayout;

/// Time between two moves of the list while the pointer is held above or below it.
const SCROLL_EVERY: Duration = Duration::from_millis(30);
/// Fastest of these moves, in rows.
const MAX_SCROLL_ROWS: f32 = 3.0;
/// Mark of a blank line inside the selection.
const BLANK_WIDTH: f32 = 6.0;

/// Part of a line drawn on one row: where it starts in the line, and where it is on screen.
type Piece = (usize, TextLayout);

/// How a long line goes on below: the width of its text, and where each part but the first starts.
pub(super) struct Folds {
    pub(super) width: Pixels,
    pub(super) starts: Vec<usize>,
}

/// Text selected in the open diff or blame.
#[derive(Default)]
pub(super) struct CodeSelection {
    selected: Option<TextSelection>,
    /// Where the pointer was last seen, while the button is held.
    drag: Option<Point<Pixels>>,
    _scroll: Option<Task<()>>,
    /// Lines as last drawn, to find the character under the pointer.
    layouts: RefCell<HashMap<(Pane, usize), Vec<Piece>>>,
}

impl CodeSelection {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// A caret alone, left by a click, selects nothing.
    pub(super) fn is_empty(&self) -> bool {
        self.selected.as_ref().is_none_or(TextSelection::is_empty)
    }

    /// Only the lines of the frame being drawn are kept.
    pub(super) fn start_frame(&self) {
        self.layouts.borrow_mut().clear();
    }
}

impl RepoView {
    /// Text selected with the mouse in the open diff or blame.
    pub fn selected_code(&self) -> Option<String> {
        let selected = self.code_selection.selected.as_ref()?;
        let text = || selected.text(|row| self.code_line(selected.pane(), row));
        (!selected.is_empty()).then(text)
    }

    /// Text of a row, or nothing for a hunk header or the empty side of a pair.
    fn code_line(&self, pane: Pane, row: usize) -> Option<&str> {
        if pane == Pane::Blame {
            return self.blame_line(row);
        }
        let doc = self.diff_document()?;
        let (hunk, line) = match pane {
            Pane::Unified => match *doc.items.get(row)? {
                DiffItem::Line(hunk, line) => (hunk, line),
                DiffItem::Header(_) | DiffItem::End => return None,
            },
            _ => match *doc.split_items.get(row)? {
                SplitItem::Pair(hunk, old, new) => {
                    (hunk, if pane == Pane::Old { old? } else { new? })
                }
                SplitItem::Header(_) | SplitItem::End => return None,
            },
        };
        Some(&doc.line((hunk, line))?.content)
    }

    fn code_rows(&self, pane: Pane) -> usize {
        let rows = |layout| self.diff_document().map_or(0, |doc| doc.row_count(layout));
        match pane {
            Pane::Blame => self.blame_line_count(),
            Pane::Unified => rows(DiffLayout::Unified),
            Pane::Old | Pane::New => rows(DiffLayout::Split),
        }
    }

    /// The list a column is in: its place on screen, and how far it is scrolled.
    fn code_list(&self, pane: Pane) -> (Bounds<Pixels>, Pixels) {
        let handle = match pane {
            Pane::Blame => &self.blame_scroll,
            _ => &self.diff_scroll,
        };
        let base = handle.base_handle();
        (base.bounds(), base.offset().y)
    }

    /// The character nearest to a place on screen, on the rows shown.
    fn code_point(&self, pane: Pane, at: Point<Pixels>) -> TextPoint {
        let (list, scrolled) = self.code_list(pane);
        let bottom = (list.bottom() - px(1.)).max(list.top());
        let y = at.y.clamp(list.top(), bottom) - list.top() - scrolled;
        let line_height = px(LINE_HEIGHT * self.zoom());
        let equal = || (y / line_height).max(0.) as usize;
        let row = match pane {
            Pane::Blame => equal(),
            _ => self.wrapped_row(y).unwrap_or_else(equal),
        };
        let row = row.min(self.code_rows(pane).saturating_sub(1));
        let layouts = self.code_selection.layouts.borrow();
        let pieces = layouts.get(&(pane, row)).map_or(&[][..], Vec::as_slice);
        // The part under the pointer, or the nearest one.
        let below = |piece: &&Piece| at.y < piece.1.bounds().bottom();
        let piece = pieces.iter().find(below).or(pieces.last());
        let offset = piece.map_or(0, |(start, layout)| {
            let line = layout.line_layouts().into_iter().next();
            let x = at.x - layout.bounds().left();
            start + line.map_or(0, |line| line.unwrapped_layout.closest_index_for_x(x))
        });
        TextPoint::new(row, offset)
    }

    fn press_code(&mut self, pane: Pane, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let point = self.code_point(pane, event.position);
        let line = self.code_line(pane, point.row).unwrap_or_default();
        let line = line.to_owned();
        // On lines that can be staged, ⇧ belongs to them unless text is already selected.
        let extends = event.modifiers.shift
            && (!self.code_selection.is_empty() || self.splittable_area().is_none());
        let selected = self.code_selection.selected.as_mut();
        match selected.filter(|s| extends && s.pane() == pane) {
            Some(selected) => selected.extend(point, &line),
            None => {
                let unit = Unit::of_clicks(event.click_count);
                self.code_selection.selected = Some(TextSelection::start(pane, point, unit, &line));
            }
        }
        self.code_selection.drag = Some(event.position);
        cx.notify();
    }

    fn drag_code(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.code_selection.drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.release_code();
            return;
        }
        self.code_selection.drag = Some(event.position);
        self.extend_to_pointer(cx);
        if self.overshoot() != 0. && self.code_selection._scroll.is_none() {
            self.code_selection._scroll = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(SCROLL_EVERY).await;
                    let moved = this.update(cx, |view, cx| view.scroll_to_pointer(cx));
                    if !moved.unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
    }

    fn release_code(&mut self) {
        self.code_selection.drag = None;
        self.code_selection._scroll = None;
    }

    fn extend_to_pointer(&mut self, cx: &mut Context<Self>) {
        let selection = &self.code_selection;
        let (Some(at), Some(selected)) = (selection.drag, &selection.selected) else {
            return;
        };
        let pane = selected.pane();
        let point = self.code_point(pane, at);
        let line = self.code_line(pane, point.row).unwrap_or_default();
        let line = line.to_owned();
        if let Some(selected) = &mut self.code_selection.selected {
            selected.extend(point, &line);
            cx.notify();
        }
    }

    /// Rows to scroll by: none while the pointer is over the list, more as it goes away from it.
    fn overshoot(&self) -> f32 {
        let selection = &self.code_selection;
        let (Some(at), Some(selected)) = (selection.drag, &selection.selected) else {
            return 0.;
        };
        let (list, _) = self.code_list(selected.pane());
        let away = (at.y - list.bottom()).max(px(0.)) + (at.y - list.top()).min(px(0.));
        let rows = away / px(LINE_HEIGHT * self.zoom());
        rows.clamp(-MAX_SCROLL_ROWS, MAX_SCROLL_ROWS)
    }

    /// Follows a pointer held out of the list; `false` once it is back or released.
    fn scroll_to_pointer(&mut self, cx: &mut Context<Self>) -> bool {
        // The rows drawn since the last move.
        self.extend_to_pointer(cx);
        let rows = self.overshoot();
        let Some(selected) = self.code_selection.selected.as_ref().filter(|_| rows != 0.) else {
            self.code_selection._scroll = None;
            return false;
        };
        let handle = match selected.pane() {
            Pane::Blame => &self.blame_scroll,
            _ => &self.diff_scroll,
        };
        let base = handle.base_handle();
        let (offset, last) = (base.offset(), -base.max_offset().y.abs());
        let y = offset.y - px(rows * LINE_HEIGHT * self.zoom());
        base.set_offset(point(offset.x, y.clamp(last, px(0.))));
        cx.notify();
        true
    }

    /// Selects the whole text of the column in use.
    pub fn select_all_code(&mut self, cx: &mut Context<Self>) {
        let used = self.code_selection.selected.as_ref().map(|s| s.pane());
        let pane = used.unwrap_or(match (self.blame_path(), self.diff_layout()) {
            (Some(_), _) => Pane::Blame,
            (None, DiffLayout::Unified) => Pane::Unified,
            (None, DiffLayout::Split) => Pane::New,
        });
        let Some(last) = self.code_rows(pane).checked_sub(1) else {
            return;
        };
        let line = self.code_line(pane, last).unwrap_or_default();
        self.code_selection.selected = Some(TextSelection::all(pane, last, line));
        cx.notify();
    }

    /// The text under the selection, else the lines chosen to be staged.
    fn copyable_code(&self) -> Option<String> {
        self.selected_code().or_else(|| self.selected_lines_text())
    }

    /// Copies the selection; `false` when there is none.
    pub fn copy_code(&self, cx: &mut Context<Self>) -> bool {
        let text = self.copyable_code().filter(|text| !text.is_empty());
        let copied = text.is_some();
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        copied
    }

    pub(super) fn clear_code_selection(&mut self, cx: &mut Context<Self>) {
        self.code_selection.clear();
        cx.notify();
    }
}

/// Keys and pointer of a view whose text can be selected, set on its outer element.
pub(super) fn code_view(view: Stateful<Div>, cx: &mut Context<RepoView>) -> Stateful<Div> {
    let entity = cx.entity();
    // On the window: the pointer may leave the view while the button is held.
    let follow = canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let moved = entity.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.bubble() {
                    moved.update(cx, |view, cx| view.drag_code(event, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase.bubble() && event.button == MouseButton::Left {
                    entity.update(cx, |view, _| view.release_code());
                }
            });
        },
    );
    view.key_context(CODE_VIEW)
        .on_action(cx.listener(|view, _: &Copy, _, cx| {
            if !view.copy_code(cx) {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|view, _: &SelectAll, _, cx| view.select_all_code(cx)))
        .on_action(cx.listener(|view, _: &FindNext, _, cx| view.step_file_find(1, cx)))
        .on_action(cx.listener(|view, _: &FindPrevious, _, cx| view.step_file_find(-1, cx)))
        .child(follow.absolute().size_0())
}

/// Lets a press on `row` start a selection in a column.
pub(super) fn starts_selection<E: InteractiveElement + Styled>(
    row: E,
    pane: Pane,
    cx: &Context<RepoView>,
) -> E {
    row.cursor_text().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |view, event, _, cx| view.press_code(pane, event, cx)),
    )
}

/// The text of a row, with its colors and the selected part, on several rows when it is folded.
pub(super) fn code_text(
    view: &RepoView,
    (pane, row): (Pane, usize),
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    folds: Option<Folds>,
    cx: &App,
) -> AnyElement {
    let color = cx.theme().selection;
    let selected = view.code_selection.selected.as_ref();
    let selected = selected.filter(|s| s.pane() == pane);
    let selected = selected.and_then(|s| s.on_row(row, text.len()));
    let blank = selected.is_some() && text.is_empty();
    let style = HighlightStyle {
        background_color: Some(color),
        ..Default::default()
    };
    let part = selected.filter(|range| !range.is_empty());
    let highlights = match part {
        Some(part) => paint_over(highlights, [(part, style)]),
        None => highlights,
    };
    let (width, starts) = folds.map_or((None, Vec::new()), |f| (Some(f.width), f.starts));
    let ends = starts.iter().copied().chain([text.len()]);
    let ranges = [0].into_iter().chain(starts.iter().copied()).zip(ends);
    let (pieces, texts): (Vec<Piece>, Vec<StyledText>) = ranges
        .map(|(start, end)| {
            let piece = SharedString::from(text[start..end].to_owned());
            let piece = StyledText::new(piece).with_highlights(cut(&highlights, start..end));
            ((start, piece.layout().clone()), piece)
        })
        .unzip();
    let mut layouts = view.code_selection.layouts.borrow_mut();
    layouts.insert((pane, row), pieces);
    div()
        .relative()
        .overflow_hidden()
        .whitespace_nowrap()
        .map(|line| match width {
            Some(width) => line.flex_none().w(width),
            None => line.flex_1().min_w_0(),
        })
        .children(texts)
        .when(blank, |line| {
            let mark = div().absolute().left_0().top_0().bg(color);
            line.h_full().child(mark.h_full().w(zoomed(BLANK_WIDTH)))
        })
        .into_any_element()
}

/// The highlights of a part of a line, counted from its start.
fn cut(
    highlights: &[(Range<usize>, HighlightStyle)],
    part: Range<usize>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let inside = highlights.iter().map(|(range, style)| {
        let place = |at: usize| at.clamp(part.start, part.end) - part.start;
        (place(range.start)..place(range.end), *style)
    });
    inside.filter(|(range, _)| !range.is_empty()).collect()
}

/// Puts styles over others: their colors are the ones that show.
pub(super) fn paint_over(
    under: Vec<(Range<usize>, HighlightStyle)>,
    over: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let over: Vec<_> = over.into_iter().collect();
    let under = over.iter().fold(under, |under, (part, style)| {
        clear_colors(under, part, style)
    });
    combine_highlights(under, over).collect()
}

/// Drops inside `part` the colors that `over` sets: of two on the same text, GPUI keeps either one.
fn clear_colors(
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    part: &Range<usize>,
    over: &HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let pieces = highlights.into_iter().flat_map(|(range, style)| {
        let from = part.start.clamp(range.start, range.end);
        let to = part.end.clamp(from, range.end);
        let bare = HighlightStyle {
            background_color: style
                .background_color
                .filter(|_| over.background_color.is_none()),
            color: style.color.filter(|_| over.color.is_none()),
            ..style
        };
        [
            (range.start..from, style),
            (from..to, bare),
            (to..range.end, style),
        ]
    });
    pieces.filter(|(range, _)| !range.is_empty()).collect()
}

/// Right click on the text: copy the selection, or select everything.
pub(super) fn code_menu(
    menu: PopupMenu,
    entity: &gpui_kit::WeakEntity<RepoView>,
    cx: &App,
) -> PopupMenu {
    let view = entity.upgrade();
    let copyable = view.is_some_and(|view| view.read(cx).copyable_code().is_some());
    let (copied, all) = (entity.clone(), entity.clone());
    menu.item(
        PopupMenuItem::new(t!("edit_menu.copy"))
            .disabled(!copyable)
            .on_click(move |_, _, cx: &mut App| {
                let _ = copied.update(cx, |view, cx| view.copy_code(cx));
            }),
    )
    .item(
        PopupMenuItem::new(t!("edit_menu.select_all")).on_click(move |_, _, cx: &mut App| {
            let _ = all.update(cx, |view, cx| view.select_all_code(cx));
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_put_over_others_shows_its_colors() {
        let changed = HighlightStyle {
            color: Some(gpui_kit::blue()),
            background_color: Some(gpui_kit::red()),
            ..Default::default()
        };
        let selected = HighlightStyle {
            background_color: Some(gpui_kit::green()),
            ..Default::default()
        };
        let both = HighlightStyle {
            color: changed.color,
            ..selected
        };
        let painted = |part, style| paint_over(vec![(2..8, changed)], [(part, style)]);
        assert_eq!(
            painted(4..6, selected),
            [(2..4, changed), (4..6, both), (6..8, changed)]
        );
        assert_eq!(
            painted(0..5, selected),
            [(0..2, selected), (2..5, both), (5..8, changed)]
        );
        assert_eq!(
            painted(9..12, selected),
            [(2..8, changed), (9..12, selected)]
        );
        let found = HighlightStyle {
            color: Some(gpui_kit::black()),
            ..selected
        };
        assert_eq!(painted(2..8, found), [(2..8, found)]);
    }
}
