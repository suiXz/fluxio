//! A file in conflict on three columns: your work, the result, what comes in.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;

use fluxio_core::{
    ChangeArea, ChangeStatus, ChunkKind, CommitId, ConflictFile, ConflictShape, OperationKind,
    ReadError, RepositoryReader, SideLabel, ThreeWay,
};
use fluxio_git::actions::{GitAction, GitStage};
use fluxio_git::external_tools::has_conflict_marks;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    Editor, EditorState, GutterDecoration, GutterDecorationCollection, InputEditsEvent,
    LineDecoration, LineDecorationCollection, LineDecorationProvider, RangeDecoration,
    RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, Bounds, ClickEvent, Context, Entity, Hsla, Pixels, SharedString, Subscription,
    Task, TestSupportExt, Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{
    CONFLICT_EDITOR, ChangeBlock, MergeSimple, NextConflict, PreviousConflict, SaveConflict,
    ShowOriginal, TakeBoth, TakeLeft, TakeRight,
};
use super::branch_actions::{Look, button, button_with};
use super::conflict_margins::{
    self, Choice, block_menu, change_color, conflict_color, room, rows_in,
};
use super::conflict_sides::take_menu;
use super::file_editor::Then;
use super::highlight::language_for;
use super::repo_view::RepoView;
use super::signs::{Sign, sign_button};
use super::switch::switch;
use super::theme::skin;
use super::zoomed;
use crate::i18n::explain_read_error;
use crate::model::line_map::LineMap;
use crate::model::merge_result::{Block, BlockState, Edit, MergeResult, Side};
use crate::open_with::working_file;

/// Whole lines colored behind the text: the rows of each block, and their color.
#[derive(Default)]
struct Bands(Vec<(Range<usize>, Hsla)>);

impl LineDecorationProvider for Bands {
    fn line_decorations(&self, rows: Range<usize>, _: &gpui_kit::App) -> Vec<LineDecoration> {
        let shown =
            |band: &&(Range<usize>, Hsla)| band.0.start < rows.end && band.0.end > rows.start;
        let lines = self.0.iter().filter(shown).flat_map(|(range, color)| {
            let range = range.start.max(rows.start)..range.end.min(rows.end);
            range.map(|row| LineDecoration::new(row).with_background(*color))
        });
        lines.collect()
    }
}

/// The file being resolved; its columns are made at the first render after reading it.
pub struct OpenConflict {
    pub path: String,
    file: Option<Result<ConflictFile, String>>,
    /// The file on disk when it was read, to notice a change made elsewhere.
    disk: Option<Vec<u8>>,
    /// The file on disk when the user was told it changed: a save overwrites only that.
    overwrite_asked: Option<Option<Vec<u8>>>,
    /// The file on disk had no conflict markers left when it was read.
    outside: bool,
    /// The user was told that leaving drops their choices: the next try leaves.
    leave_asked: bool,
    columns: Option<Columns>,
    pub(super) result: Option<MergeResult>,
    _load: Option<Task<()>>,
}

pub(super) struct Columns {
    pub left: Entity<EditorState>,
    pub middle: Entity<EditorState>,
    pub right: Entity<EditorState>,
    /// The file before the changes of both sides, shown in place of the result when asked for.
    pub original: Entity<EditorState>,
    pub(super) shows_original: bool,
    original_marks: LineDecorationCollection,
    original_empty: GutterDecorationCollection,
    marks: [LineDecorationCollection; 3],
    /// The words each side changed.
    words: [RangeDecorationCollection; 3],
    /// The result as it was opened, to tell whether leaving loses anything.
    opened: String,
    empty_marks: GutterDecorationCollection,
    /// Changes Fluxio made itself, whose edit events are not the user's.
    pub(super) pending: VecDeque<(usize, usize, usize)>,
    /// Where the blocks were when last drawn: drawn again until they stop moving.
    pub(super) places: RefCell<Vec<Pixels>>,
    /// The room between the columns, as last laid out: on the left of the result, then on its right.
    pub(super) margins: Rc<Cell<[Bounds<Pixels>; 2]>>,
    /// Vertical scroll of each column when last seen, in pixels.
    scrolled: Cell<[f64; 3]>,
    /// The column was scrolled by Fluxio to follow another: its next move is not the user's.
    driven: Cell<[bool; 3]>,
    _edits: Subscription,
    _observed: [Subscription; 4],
}

impl Columns {
    pub(super) fn of(&self, side: Side) -> &Entity<EditorState> {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    /// The column of the middle as it is shown: the result, or the original.
    pub(super) fn shown_middle(&self) -> &Entity<EditorState> {
        match self.shows_original {
            true => &self.original,
            false => &self.middle,
        }
    }

    fn states(&self) -> [&Entity<EditorState>; 3] {
        [&self.left, self.shown_middle(), &self.right]
    }

    /// Makes in the result column a change the result already has.
    fn write(&mut self, edit: &Edit, window: &mut Window, cx: &mut Context<RepoView>) {
        let now = self.middle.read(cx).value();
        // Nothing would tell that this change was seen.
        if now.get(edit.range.clone()) == Some(edit.text.as_str()) {
            return;
        }
        let end = edit.range.start + edit.text.len();
        self.pending
            .push_back((edit.range.start, edit.range.end, end));
        self.middle.update(cx, |state, cx| {
            state.set_selected_range(edit.range.clone(), cx);
            state.replace(edit.text.clone(), window, cx);
        });
    }
}

impl RepoView {
    pub fn conflict_path(&self) -> Option<&str> {
        self.center.conflict().map(|open| open.path.as_str())
    }

    /// The state of each conflict of the open file, in order.
    pub fn conflict_blocks(&self) -> Vec<BlockState> {
        let open = self.center.conflict();
        let result = open.and_then(|open| open.result.as_ref());
        result.map_or_else(Vec::new, |r| r.blocks().iter().map(|b| b.state).collect())
    }

    /// The text of the result column.
    pub fn conflict_text(&self, cx: &gpui_kit::App) -> Option<String> {
        let columns = self.center.conflict()?.columns.as_ref()?;
        Some(columns.middle.read(cx).value().to_string())
    }

    /// Files still in conflict, as the list of files shows them.
    pub(super) fn conflicted_paths(&self) -> Vec<String> {
        let files = self.working.files(ChangeArea::Unstaged).iter();
        let files = files.filter(|file| file.status == ChangeStatus::Conflicted);
        files.map(|file| file.path.clone()).collect()
    }

    /// The result was changed since the file was opened, and not saved.
    pub fn conflict_unsaved(&self, cx: &gpui_kit::App) -> bool {
        let open = self.center.conflict();
        let columns = open.and_then(|open| open.columns.as_ref());
        columns.is_some_and(|c| c.middle.read(cx).value().as_ref() as &str != c.opened)
    }

    /// Whether the open file may be left: nothing would be lost, or the user was already told.
    pub(super) fn may_leave_conflict(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.conflict_unsaved(cx) {
            return true;
        }
        let Some(open) = self.center.conflict_mut() else {
            return true;
        };
        if open.leave_asked {
            return true;
        }
        open.leave_asked = true;
        let title = t!("conflict.unsaved.title").into_owned();
        self.show_failure(title, t!("conflict.unsaved.text").into_owned(), cx);
        false
    }

    /// Shows a file in conflict in place of the commit list, once the open one may be left.
    pub fn open_conflict(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let again = path.clone();
        let then: Then = Box::new(move |view, window, cx| view.open_conflict(again, window, cx));
        if !self.may_leave_file(Some(then), cx) {
            return;
        }
        self.code_selection.clear();
        self.load_conflict(path, cx);
        self.diff_focus.focus(window, cx);
    }

    /// Reads the file again, from scratch, when git changed its versions.
    pub(super) fn recheck_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict() else {
            return;
        };
        let Some(Ok(shown)) = &open.file else {
            return;
        };
        let (path, versions) = (open.path.clone(), shown.versions.clone());
        let wanted = path.clone();
        let task = self.reading(move |reader| reader.conflict(&wanted), cx);
        cx.spawn(async move |this, cx| {
            let Ok(file) = task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let same_file = view.conflict_path() == Some(path.as_str());
                if same_file && file.versions != versions {
                    view.load_conflict(path, cx);
                }
            });
        })
        .detach();
    }

    fn load_conflict(&mut self, path: String, cx: &mut Context<Self>) {
        let wanted = path.clone();
        let file = self.path().join(&path);
        let read = move |reader: &dyn RepositoryReader| {
            Ok((reader.conflict(&wanted)?, std::fs::read(&file).ok()))
        };
        let task = self.reading(read, cx);
        let wanted = path.clone();
        let load = cx.spawn(async move |this, cx| {
            let (file, disk) = match task.await {
                Ok((file, disk)) => (Ok(file), disk),
                Err(err) => (Err(err), None),
            };
            let _ = this.update(cx, |view, cx| {
                let file = file.map(|file| view.named_sides(file));
                let open = view.center.conflict_mut();
                let Some(open) = open.filter(|open| open.path == wanted) else {
                    return;
                };
                // Without markers, the file was already worked on elsewhere.
                open.outside = disk
                    .as_deref()
                    .is_some_and(|text| !has_conflict_marks(text));
                open.disk = disk;
                match file {
                    Err(ReadError::NotInConflict(_)) => view.close_conflict(cx),
                    file => open.file = Some(file.map_err(|err| explain_read_error(&err))),
                }
                cx.notify();
            });
        });
        self.center.show_conflict(OpenConflict {
            path,
            file: None,
            disk: None,
            overwrite_asked: None,
            outside: false,
            leave_asked: false,
            columns: None,
            result: None,
            _load: Some(load),
        });
        cx.notify();
    }

    /// Opens the file in conflict, or the list of them when there are several.
    pub fn resolve_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = self.conflicted_paths();
        match paths.len() {
            0 => {}
            1 => self.open_conflict(paths.remove(0), window, cx),
            _ => self.show_conflict_list(window, cx),
        }
    }

    /// Closes the editor once its file is not in conflict any more.
    pub(super) fn drop_stale_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.conflict_path() else {
            return;
        };
        // A stash applied with conflicts leaves no merge in progress: only the list tells.
        if !self.conflicted_paths().iter().any(|p| p == path) {
            self.close_conflict(cx);
        }
    }

    /// Makes the editors once the file is read: they need the window.
    fn make_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict_mut() else {
            return;
        };
        if open.columns.is_some() {
            return;
        }
        let Some(Ok(file)) = &open.file else {
            return;
        };
        let ConflictShape::Text(three) = &file.shape else {
            return;
        };
        let result = MergeResult::new(three);
        let language = language_for(&file.path).unwrap_or("text");
        let editor = |text: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut state = EditorState::new(window, cx).language(language);
                state.set_value(text, window, cx);
                state
            })
        };
        let left = editor(three.ours.concat(), window, cx);
        let middle = editor(result.text().to_owned(), window, cx);
        let right = editor(three.theirs.concat(), window, cx);
        let original = editor(three.base.concat(), window, cx);
        let (original_marks, original_empty) = original.update(cx, |state, cx| {
            let bands = Rc::new(Bands::default());
            let marks = state.create_line_decorations_collection(bands, cx);
            let empty = state.create_gutter_decorations_collection(vec![], cx);
            (marks, empty)
        });
        let marks = [&left, &middle, &right].map(|e| {
            e.update(cx, |state, cx| {
                state.create_line_decorations_collection(Rc::new(Bands::default()), cx)
            })
        });
        let words = [&left, &middle, &right].map(|e| {
            e.update(cx, |state, cx| {
                state.create_range_decorations_collection(vec![], cx)
            })
        });
        let empty_marks = middle.update(cx, |state, cx| {
            state.create_gutter_decorations_collection(vec![], cx)
        });
        let edits = cx.subscribe(&middle, |view, _, event: &InputEditsEvent, cx| {
            view.on_result_edited(event, cx);
        });
        let shown = [(&left, 0), (&middle, 1), (&right, 2), (&original, 1)];
        let observed = shown.map(|(e, column)| {
            cx.observe(e, move |view, state, cx| {
                view.follow_scroll(column, &state, cx);
                cx.notify()
            })
        });
        let opened = result.text().to_owned();
        let path = open.path.clone();
        open.result = Some(result);
        open.columns = Some(Columns {
            left,
            middle,
            right,
            original,
            shows_original: false,
            original_marks,
            original_empty,
            marks,
            words,
            opened,
            empty_marks,
            pending: VecDeque::new(),
            places: RefCell::default(),
            margins: Rc::default(),
            scrolled: Cell::new([0.; 3]),
            driven: Cell::new([false; 3]),
            _edits: edits,
            _observed: observed,
        });
        if self.is_prepared(&path) {
            self.choose_many(|result, _| result.merge_every_simple(), window, cx);
            // Read before the save, but not a choice that leaving would drop.
            let open = self.center.conflict_mut();
            if let Some((Some(columns), Some(result))) =
                open.map(|open| (open.columns.as_mut(), open.result.as_ref()))
            {
                columns.opened = result.text().to_owned();
            }
        }
        self.paint_blocks(cx);
    }

    fn three(&self) -> Option<&ThreeWay> {
        match &self.center.conflict()?.file.as_ref()?.as_ref().ok()?.shape {
            ConflictShape::Text(three) => Some(three),
            _ => None,
        }
    }

    /// The first row shown in each column, with its fraction scrolled past.
    pub fn conflict_top_rows(&self, cx: &gpui_kit::App) -> Option<[f64; 3]> {
        let columns = self.center.conflict()?.columns.as_ref()?;
        let mut rows = [0.; 3];
        for (row, state) in rows.iter_mut().zip(columns.states()) {
            let state = state.read(cx);
            *row = -state.scroll_y_f64() / f64::from(f32::from(state.line_height()?));
        }
        Some(rows)
    }

    /// The rows that face each other: the edges of every chunk, in the three columns.
    fn line_map(&self, cx: &gpui_kit::App) -> Option<LineMap> {
        let three = self.three()?;
        let open = self.center.conflict()?;
        let (columns, result) = (open.columns.as_ref()?, open.result.as_ref()?);
        let rope = columns.middle.read(cx).text();
        let row = |offset: usize| rope.offset_to_point(offset).row;
        if columns.shows_original {
            let edges = three.chunks.iter().flat_map(|chunk| {
                [
                    [chunk.ours.start, chunk.base.start, chunk.theirs.start],
                    [chunk.ours.end, chunk.base.end, chunk.theirs.end],
                ]
            });
            return Some(LineMap::new(edges.collect()));
        }
        let blocks = result.blocks().iter().chain(result.changes());
        let blocks: HashMap<usize, &Block> = blocks.map(|block| (block.chunk, block)).collect();
        let (mut anchors, mut middle) = (Vec::new(), 0);
        for (index, chunk) in three.chunks.iter().enumerate() {
            let (start, end) = match blocks.get(&index) {
                Some(block) => (row(block.range.start), row(block.range.end)),
                None => {
                    let lines = match chunk.kind {
                        ChunkKind::Theirs => chunk.theirs.len(),
                        _ => chunk.ours.len(),
                    };
                    (middle, middle + lines)
                }
            };
            anchors.push([chunk.ours.start, start, chunk.theirs.start]);
            anchors.push([chunk.ours.end, end, chunk.theirs.end]);
            middle = end;
        }
        Some(LineMap::new(anchors))
    }

    /// When the user scrolls one column, the two others follow to the lines facing its top.
    fn follow_scroll(
        &mut self,
        column: usize,
        moved: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) {
        let open = self.center.conflict();
        let Some(columns) = open.and_then(|open| open.columns.as_ref()) else {
            return;
        };
        let states = columns.states();
        // The one of the two middle columns that is not shown.
        if states[column] != moved {
            return;
        }
        let (mut seen, mut driven) = (columns.scrolled.get(), columns.driven.get());
        let leader = states[column].read(cx);
        let (y, height) = (leader.scroll_y_f64(), leader.line_height());
        if (y - seen[column]).abs() < 0.5 {
            return;
        }
        seen[column] = y;
        columns.scrolled.set(seen);
        // Where Fluxio put it, maybe clamped at the end: nothing to pass on.
        if std::mem::take(&mut driven[column]) {
            columns.driven.set(driven);
            return;
        }
        let (Some(height), Some(map)) = (height, self.line_map(cx)) else {
            return;
        };
        let height = f64::from(f32::from(height));
        let row = -y / height;
        for other in (0..3).filter(|c| *c != column) {
            let target = (-map.map(column, other, row) * height).min(0.);
            if (target - seen[other]).abs() < 0.5 {
                continue;
            }
            seen[other] = target;
            driven[other] = true;
            states[other].update(cx, |state, cx| state.set_scroll_y_f64(target, cx));
        }
        columns.scrolled.set(seen);
        columns.driven.set(driven);
    }

    /// Whether the column of the middle shows the file before the changes of both sides.
    pub fn shows_original(&self) -> bool {
        let columns = self.center.conflict().and_then(|c| c.columns.as_ref());
        columns.is_some_and(|columns| columns.shows_original)
    }

    fn columns_mut(&mut self) -> Option<&mut Columns> {
        self.center.conflict_mut()?.columns.as_mut()
    }

    /// Shows the original in place of the result, or the result again, facing the left column.
    pub(super) fn show_original(&mut self, shows: bool, cx: &mut Context<Self>) {
        if self.shows_original() == shows {
            return;
        }
        let Some(open) = self.columns_mut() else {
            return;
        };
        open.shows_original = shows;
        cx.notify();
        let (Some(map), Some(open)) = (self.line_map(cx), self.columns_mut()) else {
            return;
        };
        let left = open.left.read(cx);
        let Some(height) = left.line_height().map(|h| f64::from(f32::from(h))) else {
            return;
        };
        let row = -left.scroll_y_f64() / height;
        let target = (-map.map(0, 1, row) * height).min(0.);
        let (mut seen, mut driven) = (open.scrolled.get(), open.driven.get());
        // Its own move is not the user's.
        let middle = open.shown_middle().clone();
        driven[1] = (middle.read(cx).scroll_y_f64() - target).abs() >= 0.5;
        seen[1] = middle.read(cx).scroll_y_f64();
        open.scrolled.set(seen);
        open.driven.set(driven);
        middle.update(cx, |state, cx| state.set_scroll_y_f64(target, cx));
    }

    /// The open file, its columns and its result, once they are there.
    pub(super) fn open_conflict_parts(&self) -> Option<(&ThreeWay, &Columns, &MergeResult)> {
        let open = self.center.conflict()?;
        Some((self.three()?, open.columns.as_ref()?, open.result.as_ref()?))
    }

    /// Makes the choice of a conflict in the result.
    pub(super) fn choose(
        &mut self,
        block: usize,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(three) = self.three().cloned() else {
            return;
        };
        let Some(open) = self.center.conflict_mut() else {
            return;
        };
        let (Some(columns), Some(result)) = (open.columns.as_mut(), open.result.as_mut()) else {
            return;
        };
        if columns.shows_original {
            // Seen in the result, where it goes.
            self.show_original(false, cx);
            return self.choose(block, choice, window, cx);
        }
        let Some(current) = result.blocks().get(block).map(|b| b.state) else {
            return;
        };
        let edit = match choice {
            Choice::Side(side) => result.take(block, side, &three),
            // Again: the other order.
            Choice::Both => match current {
                BlockState::Both(first) => result.take_both(block, first.other(), &three),
                BlockState::Lines(_) => match result.swap_lines(block, &three) {
                    Some(edit) => edit,
                    None => result.take_both(block, Side::Left, &three),
                },
                _ => result.take_both(block, Side::Left, &three),
            },
            Choice::Simple => match result.merge_simple(block) {
                Some(edit) => edit,
                None => return,
            },
            Choice::Original => result.put_original(block, true, &three),
            Choice::Again => result.put_original(block, false, &three),
        };
        columns.write(&edit, window, cx);
        self.paint_blocks(cx);
        cx.notify();
    }

    /// Changes several conflicts at once, as one change for undo.
    pub(super) fn choose_many(
        &mut self,
        change: impl FnOnce(&mut MergeResult, &ThreeWay) -> Option<Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(three) = self.three().cloned() else {
            return;
        };
        let Some(open) = self.center.conflict_mut() else {
            return;
        };
        let (Some(columns), Some(result)) = (open.columns.as_mut(), open.result.as_mut()) else {
            return;
        };
        if let Some(edit) = change(result, &three) {
            columns.write(&edit, window, cx);
        }
        self.show_original(false, cx);
        self.paint_blocks(cx);
        cx.notify();
    }

    /// The conflict the cursor of the result is in, else the next one, else the last one.
    pub fn current_conflict(&self, cx: &gpui_kit::App) -> Option<usize> {
        let open = self.center.conflict()?;
        let (columns, result) = (open.columns.as_ref()?, open.result.as_ref()?);
        let cursor = columns.middle.read(cx).cursor();
        let blocks = result.blocks();
        let inside = |b: &crate::model::merge_result::Block| {
            b.range.contains(&cursor) || b.range.end == cursor
        };
        blocks
            .iter()
            .position(inside)
            .or_else(|| blocks.iter().position(|b| b.range.start > cursor))
            .or_else(|| blocks.len().checked_sub(1))
    }

    /// Puts the cursor of the result at the start of the conflict after, or before, the current one.
    fn step_conflict(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict() else {
            return;
        };
        let (Some(columns), Some(result)) = (open.columns.as_ref(), open.result.as_ref()) else {
            return;
        };
        let blocks = result.blocks();
        if blocks.is_empty() {
            return;
        }
        let cursor = columns.middle.read(cx).cursor();
        let inside = blocks
            .iter()
            .position(|b| b.range.contains(&cursor) || b.range.end == cursor);
        let count = blocks.len();
        let target = match (inside, forward) {
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
            (None, true) => blocks
                .iter()
                .position(|b| b.range.start > cursor)
                .unwrap_or(0),
            (None, false) => blocks
                .iter()
                .rposition(|b| b.range.end < cursor)
                .unwrap_or(count - 1),
        };
        let start = blocks[target].range.start;
        columns.middle.update(cx, |state, cx| {
            state.set_selected_range(start..start, cx);
        });
        if let (true, Some(three)) = (columns.shows_original, self.three()) {
            let before = three.chunks[blocks[target].chunk].base.start;
            let start = three.base[..before].iter().map(String::len).sum::<usize>();
            columns.original.update(cx, |state, cx| {
                state.set_selected_range(start..start, cx);
            });
        }
        let shown = columns.shown_middle().clone();
        shown.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    /// Takes a side, or both, for the current conflict.
    fn choose_current(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(block) = self.current_conflict(cx) {
            self.choose(block, choice, window, cx);
        }
    }

    /// Writes the result and marks the file resolved, then goes to the next file in conflict.
    pub fn save_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.path().to_path_buf();
        let Some(open) = self.center.conflict() else {
            return;
        };
        let complete = open.result.as_ref().is_some_and(MergeResult::is_complete);
        if open.columns.is_none() || !complete {
            return;
        }
        let path = open.path.clone();
        if self.is_acting() {
            self.say_busy(cx);
            return;
        }
        let Some(open) = self.center.conflict_mut() else {
            return;
        };
        let Some(columns) = open.columns.as_ref() else {
            return;
        };
        let file = root.join(&path);
        // Only a plain file of the repository: never through a link.
        let plain = std::fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_file());
        if working_file(&root, &path).is_none() || !plain {
            let title = t!("conflict.save_failed", path = path).into_owned();
            self.show_failure(title, t!("conflict.not_a_file").into_owned(), cx);
            return;
        }
        let text = columns.middle.read(cx).value().to_string();
        let now = std::fs::read(&file).ok();
        let changed = now != open.disk;
        if (changed || open.outside) && open.overwrite_asked.as_ref() != Some(&now) {
            open.overwrite_asked = Some(now);
            let (title, text) = match changed {
                true => (
                    "conflict.changed_on_disk.title",
                    "conflict.changed_on_disk.text",
                ),
                false => (
                    "conflict.edited_outside.title",
                    "conflict.edited_outside.text",
                ),
            };
            let title = t!(title, path = path).into_owned();
            self.show_failure(title, t!(text).into_owned(), cx);
            return;
        }
        if let Err(err) = std::fs::write(&file, text) {
            let title = t!("conflict.save_failed", path = path).into_owned();
            self.show_failure(title, err.to_string(), cx);
            return;
        }
        self.saving_conflict = Some(path.clone());
        self.run_action(
            GitAction::Stage {
                paths: vec![path.clone()],
            },
            cx,
        );
        let next = self.conflicted_paths().into_iter().find(|p| *p != path);
        match next {
            // Saved: nothing is lost by leaving.
            Some(next) => {
                self.close_conflict(cx);
                self.open_conflict(next, window, cx)
            }
            None => self.close_conflict(cx),
        }
    }

    /// Resolves the open file with one whole version, or deletes it, then goes to the next file.
    fn resolve_whole(&mut self, keep: Option<Side>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict() else {
            return;
        };
        let Some(Ok(file)) = &open.file else {
            return;
        };
        let keep = keep.map(|side| match (side == Side::Left) == file.left_is_ours {
            true => GitStage::Ours,
            false => GitStage::Theirs,
        });
        let path = open.path.clone();
        // A submodule keeps the commit of the side chosen; git has no file to check out.
        let commit = |stage| {
            let index = match stage {
                GitStage::Ours => 1,
                GitStage::Theirs => 2,
            };
            file.versions[index].clone().map(CommitId::new)
        };
        let submodule = match keep {
            Some(stage) if self.is_submodule(&path) => commit(stage),
            _ => None,
        };
        if self.is_acting() {
            self.say_busy(cx);
            return;
        }
        let action = match submodule {
            Some(commit) => GitAction::ResolveSubmodule {
                path: path.clone(),
                commit,
            },
            None => resolve_with(keep, vec![path.clone()]),
        };
        self.run_action(action, cx);
        let next = self.conflicted_paths().into_iter().find(|p| *p != path);
        match next {
            Some(next) => self.open_conflict(next, window, cx),
            None => self.close_conflict(cx),
        }
    }

    /// Git runs one action at a time: nothing is written while another one is running.
    pub(super) fn say_busy(&mut self, cx: &mut Context<Self>) {
        let title = t!("conflict.busy.title").into_owned();
        self.show_failure(title, t!("conflict.busy.text").into_owned(), cx);
    }

    /// Opens the file in conflict before or after this one.
    fn step_file(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.conflicted_paths();
        let Some(at) = self
            .conflict_path()
            .and_then(|p| paths.iter().position(|q| q == p))
        else {
            return;
        };
        let next = match forward {
            true => (at + 1) % paths.len(),
            false => (at + paths.len() - 1) % paths.len(),
        };
        if next != at {
            self.open_conflict(paths[next].clone(), window, cx);
        }
    }

    /// Follows what the user typed in the result.
    fn on_result_edited(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict_mut() else {
            return;
        };
        // A warning is about the result it saw.
        open.leave_asked = false;
        open.overwrite_asked = None;
        let (Some(columns), Some(result)) = (open.columns.as_mut(), open.result.as_mut()) else {
            return;
        };
        for (edit, after) in event.edits() {
            let key = (edit.start_byte, edit.old_end_byte, edit.new_end_byte);
            if columns.pending.front() == Some(&key) {
                columns.pending.pop_front();
                continue;
            }
            let after = after.to_string();
            result.edited(
                edit.start_byte,
                edit.old_end_byte,
                edit.new_end_byte,
                &after,
            );
        }
        self.paint_blocks(cx);
    }

    /// Colors each conflict by its state, in the three columns.
    pub(super) fn paint_blocks(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.center.conflict() else {
            return;
        };
        let (Some(columns), Some(result), Some(Ok(file))) =
            (&open.columns, &open.result, &open.file)
        else {
            return;
        };
        let ConflictShape::Text(three) = &file.shape else {
            return;
        };
        let rope = columns.middle.read(cx).text();
        let mut sides: [Bands; 3] = Default::default();
        let mut empty = Vec::new();
        let (mut before, mut before_empty) = (Bands::default(), Vec::new());
        let mut paint_before = |chunk: &fluxio_core::Chunk, color| match chunk.base.is_empty() {
            true => {
                let at = three.base[..chunk.base.start].iter().map(String::len).sum();
                before_empty.push(GutterDecoration::new(at..at).with_color(color));
            }
            false => before.0.push((chunk.base.clone(), color)),
        };
        let mut words: [Vec<RangeDecoration>; 3] = Default::default();
        let shown = |range| RangeDecoration::new(range).with_style(RangeDecorationStyle::Fill);
        let bytes_before = |lines: &[String]| lines.iter().map(String::len).sum::<usize>();
        for (index, block) in result.blocks().iter().enumerate() {
            let chunk = &three.chunks[block.chunk];
            let color = conflict_color(block.state, cx);
            paint_before(chunk, color);
            for (column, side) in [(0, Side::Left), (2, Side::Right)] {
                let rows = rows_in(chunk, side);
                // Line by line, only what is taken keeps its color.
                match block.state {
                    BlockState::Lines(_) => {
                        let taken = result.taken_lines(index, side, three).into_iter();
                        let taken = taken.map(|line| rows.start + line);
                        sides[column]
                            .0
                            .extend(taken.map(|row| (row..row + 1, color)));
                    }
                    _ => sides[column].0.push((rows, color)),
                }
            }
            let starts = [
                (0, Side::Left, bytes_before(&three.ours[..chunk.ours.start])),
                (
                    2,
                    Side::Right,
                    bytes_before(&three.theirs[..chunk.theirs.start]),
                ),
            ];
            for (column, side, start) in starts {
                let ranges = result.side_words(index, side).iter();
                words[column].extend(ranges.map(|w| shown(start + w.start..start + w.end)));
            }
            words[1].extend(result.result_words(index).into_iter().map(shown));
            match block.range.is_empty() {
                true => empty.push(GutterDecoration::new(block.range.clone()).with_color(color)),
                false => {
                    sides[1].0.push((rows_of(rope, &block.range), color));
                }
            }
        }
        for (index, block) in result.changes().iter().enumerate() {
            let chunk = &three.chunks[block.chunk];
            let color = change_color(block.state, cx);
            paint_before(chunk, color);
            let column = match result.change_side(index) {
                Side::Left => 0,
                Side::Right => 2,
            };
            let rows = rows_in(chunk, result.change_side(index));
            sides[column].0.push((rows, color));
            match block.range.is_empty() {
                true => empty.push(GutterDecoration::new(block.range.clone()).with_color(color)),
                false => sides[1].0.push((rows_of(rope, &block.range), color)),
            }
        }
        for (marks, bands) in columns.marks.iter().zip(sides) {
            marks.set_provider(Rc::new(bands), cx);
        }
        for (marks, words) in columns.words.iter().zip(words) {
            marks.set(words, cx);
        }
        columns.empty_marks.set(empty, cx);
        columns.original_marks.set_provider(Rc::new(before), cx);
        columns.original_empty.set(before_empty, cx);
    }
}

/// What the operation does, with the names of its two sides.
pub(super) fn operation_text(view: &RepoView, left: &SideLabel, right: &SideLabel) -> String {
    let operation = view.snapshot().and_then(|s| s.operation.as_ref());
    let (left, right) = (&left.name, &right.name);
    let text = match operation.map(|operation| operation.kind) {
        Some(OperationKind::Rebase) => t!("conflict.rebase_of", left = left, right = right),
        Some(OperationKind::CherryPick) => {
            t!("conflict.cherry_pick_of", left = left, right = right)
        }
        Some(OperationKind::Revert) => t!("conflict.revert_on", left = left),
        _ => t!("conflict.merge_of", left = left, right = right),
    };
    text.into_owned()
}

/// Where the merge is, how far, and what is left.
fn header_details(view: &RepoView, open: &OpenConflict, file: &ConflictFile) -> String {
    let paths = view.conflicted_paths();
    let position = paths
        .iter()
        .position(|p| *p == open.path)
        .map_or(1, |i| i + 1);
    let what = operation_text(view, &file.left, &file.right);
    let left = open.result.as_ref().map_or(0, MergeResult::open_count);
    let count = match left {
        1 => t!("conflict.left.one", count = left),
        _ => t!("conflict.left.other", count = left),
    };
    let place = t!(
        "conflict.position",
        index = position,
        total = paths.len().max(position)
    );
    [what, place.into_owned(), count.into_owned()].join(" — ")
}

/// The path, then where the merge is, as one line for the readers of the screen.
fn header_text(view: &RepoView, open: &OpenConflict, file: &ConflictFile) -> String {
    format!("{} — {}", open.path, header_details(view, open, file))
}

impl RepoView {
    fn named_sides(&self, file: ConflictFile) -> ConflictFile {
        ConflictFile {
            right: self.named_right(file.right),
            ..file
        }
    }

    /// A revert brings the opposite of a commit: its column says so.
    pub(super) fn named_right(&self, mut right: SideLabel) -> SideLabel {
        let operation = self.snapshot().and_then(|s| s.operation.as_ref());
        if let Some(operation) = operation.filter(|o| o.kind == OperationKind::Revert) {
            let sha = operation.commit.as_ref().map_or("", |id| id.short());
            right.name = t!("conflict.revert_of", sha = sha).into_owned();
        }
        if operation.is_some_and(|o| o.kind == OperationKind::Patch) {
            right.name = t!("conflict.patch").into_owned();
        }
        right
    }
}

/// Keeps a version of these files, or deletes them.
fn resolve_with(keep: Option<GitStage>, paths: Vec<String>) -> GitAction {
    let (stage, keep, delete) = match keep {
        Some(stage) => (stage, paths, Vec::new()),
        None => (GitStage::Ours, Vec::new(), paths),
    };
    GitAction::ResolveWhole {
        stage,
        keep,
        delete,
    }
}

pub(super) fn side_title(label: &SideLabel) -> String {
    let name = match label.name.is_empty() {
        true => t!("conflict.other_version").into_owned(),
        false => label.name.clone(),
    };
    match label.summary.is_empty() {
        true => name,
        false => format!("{name} · {}", label.summary),
    }
}

fn column(
    // Of the column, and of its title.
    (id, title_id): (&'static str, &'static str),
    title: String,
    state: &Entity<EditorState>,
    // None for the column of the middle.
    side: Option<Side>,
    is_read_only: bool,
    action: AnyElement,
    cx: &Context<RepoView>,
) -> AnyElement {
    let title = SharedString::from(title);
    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .p_1()
        .bg(cx.theme().sidebar)
        .rounded(zoomed(skin(cx).panel_radius))
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .px_2()
                // The same in the three columns, so that their lines are level.
                .h(zoomed(34.))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(title_id)
                        .test_support()
                        .aria_label(title.clone())
                        .flex_1()
                        .min_w_0()
                        .text_size(zoomed(skin(cx).text))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(title),
                )
                .child(action),
        )
        .child(
            div().flex_1().min_h_0().child(
                Editor::new(state)
                    .appearance(false)
                    .readonly(is_read_only)
                    .context_menu(block_menu(side, cx.weak_entity(), state))
                    .h_full(),
            ),
        )
        .into_any_element()
}

/// Over the column of the middle: the result, or the file as it was before both sides.
fn middle_switch(shows_original: bool, cx: &mut Context<RepoView>) -> AnyElement {
    let options = [
        ("conflict-show-result", false, t!("conflict.result")),
        ("conflict-show-original", true, t!("conflict.original")),
    ];
    let options = options.map(|(id, value, label)| (id, value, label.into()));
    switch(options, shows_original, RepoView::show_original, cx).into_any_element()
}

pub(super) fn render(
    view: &mut RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    view.make_columns(window, cx);
    let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
    let Some(open) = view.center.conflict() else {
        return div().into_any_element();
    };
    let body: AnyElement = match (&open.file, &open.columns) {
        (None, _) => div().into_any_element(),
        (Some(Err(message)), _) => div()
            .p_4()
            .text_color(danger)
            .child(message.clone())
            .into_any_element(),
        (Some(Ok(file)), Some(columns)) => {
            let header = SharedString::from(header_text(view, open, file));
            let margins = conflict_margins::render(open, file, columns, window, cx);
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("conflict-file")
                                .test_support()
                                .aria_label(header.clone())
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .truncate()
                                        .child(open.path.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(header_details(view, open, file)),
                                ),
                        )
                        // At the top: messages stack at the bottom right.
                        .child(actions(view, open, cx)),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(column(
                            ("conflict-left", "conflict-left-title"),
                            side_title(&file.left),
                            &columns.left,
                            Some(Side::Left),
                            true,
                            take_menu(Side::Left, file, cx),
                            cx,
                        ))
                        .child(room(Side::Left, columns))
                        .child(column(
                            ("conflict-result", "conflict-result-title"),
                            match columns.shows_original {
                                true => t!("conflict.original").into_owned(),
                                false => t!("conflict.result").into_owned(),
                            },
                            columns.shown_middle(),
                            None,
                            columns.shows_original,
                            middle_switch(columns.shows_original, cx),
                            cx,
                        ))
                        .child(room(Side::Right, columns))
                        .child(column(
                            ("conflict-right", "conflict-right-title"),
                            side_title(&file.right),
                            &columns.right,
                            Some(Side::Right),
                            true,
                            take_menu(Side::Right, file, cx),
                            cx,
                        ))
                        .children(margins),
                )
                .into_any_element()
        }
        // Deleted on one side, or binary: chosen as a whole.
        (Some(Ok(file)), None) => whole(file, cx),
    };
    div()
        .id("conflict-editor")
        .test_support()
        .track_focus(&view.diff_focus)
        .key_context(CONFLICT_EDITOR)
        .on_action(
            cx.listener(|view, _: &NextConflict, window, cx| view.step_conflict(true, window, cx)),
        )
        .on_action(cx.listener(|view, _: &PreviousConflict, window, cx| {
            view.step_conflict(false, window, cx)
        }))
        .on_action(cx.listener(|view, _: &TakeLeft, window, cx| {
            view.choose_current(Choice::Side(Side::Left), window, cx)
        }))
        .on_action(cx.listener(|view, _: &TakeRight, window, cx| {
            view.choose_current(Choice::Side(Side::Right), window, cx)
        }))
        .on_action(cx.listener(|view, _: &TakeBoth, window, cx| {
            view.choose_current(Choice::Both, window, cx)
        }))
        .on_action(cx.listener(|view, _: &MergeSimple, window, cx| {
            view.choose_current(Choice::Simple, window, cx)
        }))
        .on_action(cx.listener(|view, _: &ShowOriginal, _, cx| {
            view.show_original(!view.shows_original(), cx)
        }))
        .on_action(cx.listener(|view, action: &ChangeBlock, window, cx| {
            view.change_block(action.0, window, cx)
        }))
        .on_action(cx.listener(|view, _: &SaveConflict, window, cx| view.save_conflict(window, cx)))
        .size_full()
        .p_2()
        .child(body)
        .into_any_element()
}

/// Previous and next file, and the save that needs every conflict chosen.
fn actions(view: &RepoView, open: &OpenConflict, cx: &Context<RepoView>) -> AnyElement {
    let complete = open.result.as_ref().is_some_and(MergeResult::is_complete);
    let several = view.conflicted_paths().len() > 1;
    let step = |id: &'static str, sign, label: std::borrow::Cow<'static, str>, forward| {
        let tip = SharedString::from(label.to_string());
        sign_button(id, sign, label, cx)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .map(|step| match several {
                // The second click of a double click is not a second press.
                true => step.on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    if event.click_count() <= 1 {
                        view.step_file(forward, window, cx)
                    }
                })),
                false => step.opacity(0.4),
            })
    };
    let save = button(
        "conflict-save",
        t!("conflict.save"),
        if complete { Look::Main } else { Look::Off },
        cx,
        |view, window, cx| view.save_conflict(window, cx),
    );
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .child(button(
            "conflict-all-files",
            t!("conflict.all_files"),
            Look::Plain,
            cx,
            |view, window, cx| view.show_conflict_list(window, cx),
        ))
        .child(step(
            "conflict-previous-file",
            Sign::Up,
            t!("conflict.previous"),
            false,
        ))
        .child(step(
            "conflict-next-file",
            Sign::Down,
            t!("conflict.next"),
            true,
        ))
        .child(div().flex_1())
        .children(open.result.as_ref().map(|result| simple_button(result, cx)))
        .child(save)
        .into_any_element()
}

/// Merges every simple conflict left; the user reads the result before the save.
fn simple_button(result: &MergeResult, cx: &Context<RepoView>) -> AnyElement {
    let count = result.simple_count();
    let text = match count {
        0 => t!("conflict.simple.none"),
        1 => t!("conflict.simple.one"),
        _ => t!("conflict.simple.other", count = count),
    };
    let look = if count > 0 { Look::Plain } else { Look::Off };
    let sign = Some(Sign::Wand);
    button_with(
        sign,
        "conflict-merge-simple",
        text,
        look,
        cx,
        |view, window, cx| view.choose_many(|result, _| result.merge_every_simple(), window, cx),
    )
}

/// The rows a non-empty range of the text covers; a range ending a line stops on it.
pub(super) fn rows_of(rope: &Rope, range: &Range<usize>) -> Range<usize> {
    let (start, end) = (
        rope.offset_to_point(range.start),
        rope.offset_to_point(range.end),
    );
    let last = match end.column == 0 && end.row > start.row {
        true => end.row - 1,
        false => end.row,
    };
    start.row..last + 1
}

/// A file that cannot be shown in columns: the versions that exist, kept whole, or deleted.
fn whole(file: &ConflictFile, cx: &Context<RepoView>) -> AnyElement {
    let (text, left, right) = match &file.shape {
        ConflictShape::Deleted { by_left: true } => (
            t!("conflict.deleted_by", name = side_title(&file.left)),
            false,
            true,
        ),
        ConflictShape::Deleted { by_left: false } => (
            t!("conflict.deleted_by", name = side_title(&file.right)),
            true,
            false,
        ),
        _ => (t!("conflict.binary"), true, true),
    };
    let keep = |id: &'static str, label, side| {
        button(id, label, Look::Plain, cx, move |view, window, cx| {
            view.resolve_whole(Some(side), window, cx)
        })
    };
    let delete = button(
        "conflict-delete",
        t!("conflict.delete"),
        Look::Danger,
        cx,
        |view, window, cx| view.resolve_whole(None, window, cx),
    );
    let left_label = t!("conflict.keep", name = side_title(&file.left));
    let right_label = t!("conflict.keep", name = side_title(&file.right));
    div()
        .id("conflict-whole")
        .test_support()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .text_sm()
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(file.path.clone()),
        )
        .child(text)
        .child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .children(left.then(|| keep("conflict-keep-left", left_label, Side::Left)))
                .children(right.then(|| keep("conflict-keep-right", right_label, Side::Right)))
                .child(delete),
        )
        .into_any_element()
}
