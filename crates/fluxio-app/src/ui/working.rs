//! Uncommitted changes: their row above the commits, and their files in the side panel.

use std::rc::Rc;
use std::time::Instant;

use fluxio_core::{
    ChangeArea, ChangeStatus, CommitId, FileChange, Head, ReadError, WorkingChanges,
};
use gpui_kit::component::{ActiveTheme, v_virtual_list};
use gpui_kit::{
    AnyElement, Context, ScrollStrategy, SharedString, TestSupportExt, div, point, prelude::*, px,
    size,
};
use rust_i18n::t;

use super::commit_list::row_frame;
use super::detail_panel::{FILE_ROW, FileRow, change_row};
use super::graph_cell::{CellContent, NodeStyle};
use super::repo_view::{DiffSource, ROW_HEIGHT, RepoView};
use super::{PANEL_PADDING, scrolling, zoomed};

/// After a reading, the files rest this many times as long, however often they change.
const REST: u32 = 10;

const AREAS: [ChangeArea; 2] = [ChangeArea::Unstaged, ChangeArea::Staged];

/// What the repository view knows about the uncommitted changes.
#[derive(Default)]
pub struct Working {
    changes: WorkingChanges,
    /// Their row is selected, instead of a commit.
    selected: bool,
    /// The row has just gone and left the selection on HEAD, which a commit may be moving.
    left_on_head: bool,
    /// The files may have changed since the last reading.
    stale: bool,
    pub(super) error: Option<String>,
    _load: Option<gpui_kit::Task<()>>,
}

impl Working {
    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub(super) fn deselect(&mut self) {
        self.selected = false;
        self.left_on_head = false;
    }

    /// Whether the selection must follow HEAD, asked once when it moves.
    pub(super) fn take_left_on_head(&mut self) -> bool {
        std::mem::take(&mut self.left_on_head)
    }

    fn files(&self, area: ChangeArea) -> &[FileChange] {
        match area {
            ChangeArea::Unstaged => &self.changes.unstaged,
            ChangeArea::Staged => &self.changes.staged,
        }
    }

    /// Name of a file in the last commit; none if it was never committed.
    fn committed_path(&self, path: &str) -> Option<String> {
        for area in [ChangeArea::Staged, ChangeArea::Unstaged] {
            let change = self.files(area).iter().find(|change| change.path == path);
            match change {
                Some(change) if change.status == ChangeStatus::Added => return None,
                Some(change) if change.old_path.is_some() => return change.old_path.clone(),
                _ => {}
            }
        }
        Some(path.to_owned())
    }
}

impl RepoView {
    /// Whether the row of the uncommitted changes is selected.
    pub fn on_working(&self) -> bool {
        self.working.selected
    }

    /// Reads the files again as soon as the repository is on screen.
    pub(super) fn files_changed(&mut self, cx: &mut Context<Self>) {
        self.working.stale = true;
        cx.notify();
    }

    /// Reads the files in the background if they changed, one reading at a time.
    pub(super) fn read_files(&mut self, cx: &mut Context<Self>) {
        if !self.working.stale || self.working._load.is_some() {
            return;
        }
        self.working.stale = false;
        let reader = self.reader.clone();
        let task = cx.background_spawn(async move {
            let start = Instant::now();
            (reader.working_changes(), start.elapsed())
        });
        self.working._load = Some(cx.spawn(async move |this, cx| {
            let (result, elapsed) = task.await;
            let _ = this.update(cx, |view, cx| view.apply_files(result, cx));
            cx.background_executor().timer(elapsed * REST).await;
            let _ = this.update(cx, |view, cx| {
                view.working._load = None;
                if view.working.stale {
                    cx.notify();
                }
            });
        }));
    }

    fn apply_files(&mut self, result: Result<WorkingChanges, ReadError>, cx: &mut Context<Self>) {
        cx.notify();
        let changes = match result {
            Ok(changes) => changes,
            Err(err) => {
                self.working.error = Some(err.to_string());
                return;
            }
        };
        self.working.error = None;
        self.working.changes = changes;
        self.refresh_working_diff(cx);
        self.show_working_row(cx);
    }

    /// Adds or removes the row; the commits on screen do not move.
    fn show_working_row(&mut self, cx: &mut Context<Self>) {
        let shown = !self.working.is_empty();
        let Some(snapshot) = self.take_snapshot_if(|s| s.has_working() != shown) else {
            return;
        };
        self.set_snapshot(snapshot.with_working(shown));
        let base = self.scroll.base_handle();
        let offset = base.offset();
        if offset.y < px(0.) {
            let row = px(ROW_HEIGHT * self.zoom);
            let y = if shown {
                offset.y - row
            } else {
                offset.y + row
            };
            base.set_offset(point(offset.x, y.min(px(0.))));
        }
        if !shown && self.working.selected {
            self.working.selected = false;
            let head = self.snapshot().and_then(|s| s.head_row());
            if let Some(row) = head {
                self.select_row(row, cx);
                self.working.left_on_head = true;
            }
        }
    }

    /// Selects the row of the uncommitted changes.
    pub fn select_working(&mut self, cx: &mut Context<Self>) {
        if !self.snapshot().is_some_and(|s| s.has_working()) {
            return;
        }
        if !self.working.selected {
            self.working.selected = true;
            self.selected = None;
            self.comparison = None;
            self.history = None;
        }
        self.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Commit and name to read the history of a listed uncommitted file; none if it has no history.
    pub(super) fn working_file_origin(&self, path: &str) -> Option<(CommitId, String)> {
        let head = self.snapshot()?.head.target()?.clone();
        Some((head, self.working.committed_path(path)?))
    }
}

pub(super) fn files_label(count: usize) -> String {
    let form = if count == 1 { "one" } else { "other" };
    t!(format!("working.files.{form}"), count = count).into_owned()
}

/// First row of the commit list, linked to the checked-out commit.
pub(super) fn render_row(view: &RepoView, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(snapshot) = view.snapshot() else {
        return div().into_any_element();
    };
    let Some(graph_row) = snapshot.working_row() else {
        return div().into_any_element();
    };
    let title: SharedString = t!("working.title").into_owned().into();
    let count = files_label(view.working.changes.file_count());
    let content = CellContent {
        node: NodeStyle::Working,
        dotted: snapshot.working_dotted(),
        labelled: false,
    };
    let muted = cx.theme().muted_foreground;
    row_frame(view, graph_row, content, title.clone(), cx)
        .id("working-row")
        .test_support()
        .aria_label(format!("{title}, {count}"))
        .when(view.on_working(), |row| row.bg(cx.theme().list_active))
        .on_click(cx.listener(|view, _, window, cx| {
            view.list_focus.focus(window, cx);
            view.select_working(cx);
        }))
        .child(div().flex_none().text_xs().text_color(muted).child(count))
        .into_any_element()
}

/// A line of the side panel.
#[derive(Clone, Copy)]
enum PanelLine {
    Header(ChangeArea),
    File(ChangeArea, usize),
}

fn panel_lines(working: &Working) -> Vec<PanelLine> {
    AREAS
        .into_iter()
        .filter(|area| !working.files(*area).is_empty())
        .flat_map(|area| {
            let files = 0..working.files(area).len();
            std::iter::once(PanelLine::Header(area))
                .chain(files.map(move |i| PanelLine::File(area, i)))
        })
        .collect()
}

/// Files to commit, in two groups: not in the index yet, then in the index.
pub(super) fn render_panel(
    view: &RepoView,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let head = view.snapshot().map(|s| &s.head);
    let place = head.map(|head| match head {
        Head::Branch { name, .. } | Head::Unborn { name } => name.clone(),
        Head::Detached { target } => target.short().to_owned(),
    });
    let lines = Rc::new(panel_lines(&view.working));
    let sizes = Rc::new(vec![size(px(1.), px(FILE_ROW * view.zoom())); lines.len()]);
    let list = v_virtual_list(cx.entity(), "working-files", sizes, {
        move |view, range, _, cx| range.map(|i| panel_line(view, lines[i], cx)).collect()
    });
    panel
        .child(
            div()
                .id("working-title")
                .test_support()
                .child(t!("working.title"))
                .children(place.map(|name| {
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("working.on", name = name))
                })),
        )
        .child(scrolling(
            "working-scroll",
            list,
            &view.files_scroll,
            px(PANEL_PADDING * view.zoom()),
        ))
        .into_any_element()
}

fn panel_line(view: &RepoView, line: PanelLine, cx: &mut Context<RepoView>) -> AnyElement {
    let (area, index) = match line {
        PanelLine::Header(area) => return header(view, area, cx),
        PanelLine::File(area, index) => (area, index),
    };
    let Some(change) = view.working.files(area).get(index) else {
        return div().into_any_element();
    };
    let id = match area {
        ChangeArea::Unstaged => "unstaged-file",
        ChangeArea::Staged => "staged-file",
    };
    let path = change.path.clone();
    let row = FileRow {
        id: (id, index).into(),
        has_history: view.working_file_origin(&change.path).is_some(),
    };
    change_row(view, row, change, cx, move |view, window, cx| {
        let source = DiffSource::Working(area);
        view.show_diff(path.clone(), source, window, cx);
    })
}

fn header(view: &RepoView, area: ChangeArea, cx: &mut Context<RepoView>) -> AnyElement {
    let (id, title) = match area {
        ChangeArea::Unstaged => ("unstaged-header", t!("working.unstaged")),
        ChangeArea::Staged => ("staged-header", t!("working.staged")),
    };
    let count = view.working.files(area).len();
    div()
        .id(id)
        .test_support()
        .aria_label(format!("{title}, {count}"))
        .h(zoomed(FILE_ROW))
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(title)
        .child(count.to_string())
        .into_any_element()
}
