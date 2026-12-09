//! A file in conflict on three columns: your work, the result, what comes in.

use std::collections::VecDeque;

use fluxio_core::{
    ChangeArea, ChangeStatus, ConflictFile, ConflictShape, OperationKind, ReadError,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    Editor, EditorState, GutterDecoration, GutterDecorationCollection, InputEditsEvent,
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::{
    AnyElement, Context, Entity, Hsla, SharedString, Subscription, Task, TestSupportExt, Window,
    div, prelude::*,
};
use rust_i18n::t;

use super::highlight::language_for;
use super::repo_view::RepoView;
use crate::i18n::explain_read_error;
use crate::model::merge_result::{BlockState, MergeResult};

/// The file being resolved; its columns are made at the first render after reading it.
pub struct OpenConflict {
    pub path: String,
    file: Option<Result<ConflictFile, String>>,
    columns: Option<Columns>,
    result: Option<MergeResult>,
    _load: Option<Task<()>>,
}

pub(super) struct Columns {
    pub left: Entity<EditorState>,
    pub middle: Entity<EditorState>,
    pub right: Entity<EditorState>,
    marks: [RangeDecorationCollection; 3],
    empty_marks: GutterDecorationCollection,
    /// Changes Fluxio made itself, whose edit events are not the user's.
    pub(super) pending: VecDeque<(usize, usize, usize)>,
    _edits: Subscription,
    _observed: [Subscription; 3],
}

impl RepoView {
    pub fn conflict_path(&self) -> Option<&str> {
        self.conflict.as_ref().map(|open| open.path.as_str())
    }

    /// The state of each conflict of the open file, in order.
    pub fn conflict_blocks(&self) -> Vec<BlockState> {
        let result = self.conflict.as_ref().and_then(|open| open.result.as_ref());
        result.map_or_else(Vec::new, |r| r.blocks().iter().map(|b| b.state).collect())
    }

    /// The text of the result column.
    pub fn conflict_text(&self, cx: &gpui_kit::App) -> Option<String> {
        let columns = self.conflict.as_ref()?.columns.as_ref()?;
        Some(columns.middle.read(cx).value().to_string())
    }

    /// Files still in conflict, as the list of files shows them.
    pub(super) fn conflicted_paths(&self) -> Vec<String> {
        let files = self.working.files(ChangeArea::Unstaged).iter();
        let files = files.filter(|file| file.status == ChangeStatus::Conflicted);
        files.map(|file| file.path.clone()).collect()
    }

    /// Shows a file in conflict in place of the commit list.
    pub fn open_conflict(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_diff(cx);
        let reader = self.reader.clone();
        let wanted = path.clone();
        let task = cx.background_spawn(async move { reader.conflict(&wanted) });
        let wanted = path.clone();
        let load = cx.spawn(async move |this, cx| {
            let file = task.await;
            let _ = this.update(cx, |view, cx| {
                let Some(open) = view.conflict.as_mut().filter(|o| o.path == wanted) else {
                    return;
                };
                match file {
                    Err(ReadError::NotInConflict(_)) => view.conflict = None,
                    file => open.file = Some(file.map_err(|err| explain_read_error(&err))),
                }
                cx.notify();
            });
        });
        self.conflict = Some(OpenConflict {
            path,
            file: None,
            columns: None,
            result: None,
            _load: Some(load),
        });
        self.diff_focus.focus(window, cx);
        cx.notify();
    }

    /// Opens the first file in conflict.
    pub fn resolve_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.conflicted_paths().into_iter().next() {
            self.open_conflict(path, window, cx);
        }
    }

    pub fn close_conflict(&mut self, cx: &mut Context<Self>) {
        if self.conflict.take().is_some() {
            self.refocus_list = true;
            cx.notify();
        }
    }

    /// Closes the editor once its file is not in conflict any more.
    pub(super) fn drop_stale_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.conflict_path() else {
            return;
        };
        let operation = self.snapshot().and_then(|s| s.operation);
        let listed = !self.conflicted_paths().iter().any(|p| p == path);
        if operation.is_none() || listed {
            self.close_conflict(cx);
        }
    }

    /// Makes the editors once the file is read: they need the window.
    fn make_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.conflict.as_mut() else {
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
        let marks = [&left, &middle, &right].map(|e| {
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
        let observed = [&left, &middle, &right].map(|e| cx.observe(e, |_, _, cx| cx.notify()));
        open.result = Some(result);
        open.columns = Some(Columns {
            left,
            middle,
            right,
            marks,
            empty_marks,
            pending: VecDeque::new(),
            _edits: edits,
            _observed: observed,
        });
        self.paint_blocks(cx);
    }

    /// Follows what the user typed in the result.
    fn on_result_edited(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(open) = self.conflict.as_mut() else {
            return;
        };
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
        let theme = cx.theme();
        let color = |state: BlockState| -> Hsla {
            match state {
                BlockState::Open => theme.warning,
                BlockState::Taken(_) | BlockState::Both(_) => theme.success,
                BlockState::Edited => theme.info,
            }
            .opacity(0.18)
        };
        let Some(open) = self.conflict.as_ref() else {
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
        let bytes = |lines: &[String], range: &std::ops::Range<usize>| {
            let start: usize = lines[..range.start].iter().map(String::len).sum();
            let len: usize = lines[range.clone()].iter().map(String::len).sum();
            start..start + len
        };
        let fill = |range, color| {
            RangeDecoration::new(range)
                .with_style(RangeDecorationStyle::Fill)
                .with_color(color)
        };
        let mut sides = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for block in result.blocks() {
            let chunk = &three.chunks[block.chunk];
            let color = color(block.state);
            sides.0.push(fill(bytes(&three.ours, &chunk.ours), color));
            sides
                .2
                .push(fill(bytes(&three.theirs, &chunk.theirs), color));
            match block.range.is_empty() {
                true => sides
                    .3
                    .push(GutterDecoration::new(block.range.clone()).with_color(color)),
                false => sides.1.push(fill(block.range.clone(), color)),
            }
        }
        let [left, middle, right] = &columns.marks;
        left.set(sides.0, cx);
        middle.set(sides.1, cx);
        right.set(sides.2, cx);
        columns.empty_marks.set(sides.3, cx);
    }
}

fn header_text(view: &RepoView, open: &OpenConflict, file: &ConflictFile) -> String {
    let paths = view.conflicted_paths();
    let position = paths
        .iter()
        .position(|p| *p == open.path)
        .map_or(1, |i| i + 1);
    let operation = view.snapshot().and_then(|s| s.operation).map(|o| o.kind);
    let what = match operation {
        Some(OperationKind::Rebase) => {
            t!(
                "conflict.rebase_of",
                left = file.left.name,
                right = file.right.name
            )
        }
        _ => t!(
            "conflict.merge_of",
            left = file.left.name,
            right = file.right.name
        ),
    };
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
    [
        open.path.clone(),
        what.into_owned(),
        place.into_owned(),
        count.into_owned(),
    ]
    .join(" — ")
}

fn side_title(label: &fluxio_core::SideLabel) -> String {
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
    id: &'static str,
    title_id: &'static str,
    title: String,
    state: &Entity<EditorState>,
    readonly: bool,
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
        .border_1()
        .border_color(cx.theme().border)
        .rounded_md()
        .overflow_hidden()
        .child(
            div()
                .id(title_id)
                .test_support()
                .aria_label(title.clone())
                .flex_none()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .text_xs()
                .truncate()
                .child(title),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(state).readonly(readonly).h_full()),
        )
        .into_any_element()
}

pub(super) fn render(
    view: &mut RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    view.make_columns(window, cx);
    let theme = cx.theme();
    let Some(open) = view.conflict.as_ref() else {
        return div().into_any_element();
    };
    let body: AnyElement = match (&open.file, &open.columns) {
        (None, _) => div().into_any_element(),
        (Some(Err(message)), _) => div()
            .p_4()
            .text_color(theme.danger)
            .child(message.clone())
            .into_any_element(),
        (Some(Ok(file)), Some(columns)) => {
            let header = SharedString::from(header_text(view, open, file));
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .id("conflict-file")
                        .test_support()
                        .aria_label(header.clone())
                        .flex_none()
                        .text_sm()
                        .truncate()
                        .child(header),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .gap_2()
                        .child(column(
                            "conflict-left",
                            "conflict-left-title",
                            side_title(&file.left),
                            &columns.left,
                            true,
                            cx,
                        ))
                        .child(column(
                            "conflict-result",
                            "conflict-result-title",
                            t!("conflict.result").into_owned(),
                            &columns.middle,
                            false,
                            cx,
                        ))
                        .child(column(
                            "conflict-right",
                            "conflict-right-title",
                            side_title(&file.right),
                            &columns.right,
                            true,
                            cx,
                        )),
                )
                .into_any_element()
        }
        // Deleted on one side, or binary: chosen as a whole.
        (Some(Ok(_)), None) => div().into_any_element(),
    };
    div()
        .id("conflict-editor")
        .test_support()
        .track_focus(&view.diff_focus)
        .size_full()
        .p_2()
        .child(body)
        .into_any_element()
}
