//! Uncommitted changes: their row above the commits, and their files in the side panel.

use std::rc::Rc;

use fluxio_core::{
    ChangeArea, ChangeStatus, CommitId, FileChange, Head, ReadError, WorkingChanges,
};
use fluxio_git::actions::GitAction;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, v_virtual_list};
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, ScrollStrategy, SharedString, TestSupportExt,
    Window, div, point, prelude::*, px, size,
};
use rust_i18n::t;

use super::actions::RunCommand;
use super::commands::RepoCommand;
use super::commit_form;
use super::commit_list::row_frame;
use super::detail_panel::{FileRow, change_row};
use super::file_picks;
use super::file_tree::{FilePlace, folder_row, layout_switch};
use super::file_versions::Taking;
use super::graph_cell::{CellContent, NodeStyle};
use super::patch_export::entry;
use super::repo_view::RepoView;
use super::shortcuts::written_for;
use super::signs::Sign;
use super::theme::{muted_on, skin};
use super::{scrolling, zoomed};
use crate::i18n::explain_read_error;
use crate::model::file_selection::FileSelection;
use crate::model::file_tree::TreeRow;
use crate::settings::FileLayout;

/// After a reading, the files rest this many times as long, however often they change.
const REST: u32 = 10;

/// A group always shows its name and at least one file.
const MIN_GROUP_HEIGHT: f32 = 64.0;

const AREAS: [ChangeArea; 2] = [ChangeArea::Unstaged, ChangeArea::Staged];

/// What the repository view knows about the uncommitted changes.
#[derive(Default)]
pub struct Working {
    changes: WorkingChanges,
    /// Their row is selected, instead of a commit.
    selected: bool,
    /// The files may have changed since the last reading.
    stale: bool,
    pub(super) error: Option<String>,
    /// Files chosen in one of the groups.
    pub(super) selection: FileSelection,
    /// How many files the running stash takes; 0 for all of them.
    pub(super) stashing: usize,
    /// The version of a file being taken from a commit.
    pub(super) taking: Option<Taking>,
    /// A change of `.gitignore` or `.gitattributes`.
    pub(super) _rules: Option<gpui_kit::Task<()>>,
    _load: Option<gpui_kit::Task<()>>,
}

impl Working {
    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Whether the content of some of them is still on the server.
    pub(super) fn has_missing(&self) -> bool {
        let mut files = self.changes.unstaged.iter().chain(&self.changes.staged);
        files.any(|change| change.is_missing)
    }

    pub(super) fn deselect(&mut self) {
        self.selected = false;
        self.selection.clear();
    }

    pub(super) fn files(&self, area: ChangeArea) -> &[FileChange] {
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

    /// Reads the files at once, without waiting for the end of their rest.
    pub(super) fn read_files_now(&mut self, cx: &mut Context<Self>) {
        self.working._load = None;
        self.files_changed(cx);
    }

    /// Shows the files and the commit form, even when there is no file.
    pub(super) fn open_working_panel(&mut self, cx: &mut Context<Self>) {
        self.working.selected = true;
        self.selected = None;
        self.pulls.leave();
        self.comparison = None;
        self.history = None;
        cx.notify();
    }

    /// Goes back to HEAD when the panel has nothing to show any more.
    pub(super) fn leave_empty_panel(&mut self, cx: &mut Context<Self>) {
        let has_row = self.snapshot().is_some_and(|s| s.has_working());
        if has_row || !self.working.selected || self.form.is_amending() {
            return;
        }
        self.working.deselect();
        if let Some(row) = self.snapshot().and_then(|s| s.head_row()) {
            self.select_row(row, cx);
            self.follow_head = true;
        }
    }

    /// Stages an unstaged file, or unstages a staged one.
    pub fn toggle_staged(&mut self, area: ChangeArea, path: &str, cx: &mut Context<Self>) {
        let mut files = self.working.files(area).iter();
        if let Some(change) = files.find(|change| change.path == path) {
            let action = index_action(area, [change]);
            self.run_action(action, cx);
        }
    }

    /// Stages or unstages every file of a group; a conflict is left for the user to resolve.
    pub fn toggle_all_staged(&mut self, area: ChangeArea, cx: &mut Context<Self>) {
        let files = self.working.files(area).iter();
        let action = index_action(area, files.filter(|f| f.status != ChangeStatus::Conflicted));
        self.run_action(action, cx);
    }

    /// Reads the files in the background if they changed, one reading at a time.
    pub(super) fn read_files(&mut self, cx: &mut Context<Self>) {
        if !self.working.stale || self.working._load.is_some() {
            return;
        }
        self.working.stale = false;
        let reader = self.reader.clone();
        let executor = cx.background_executor().clone();
        let task = cx.background_spawn(async move {
            // Not part of the reading: it does not make the files rest.
            reader.get_ready();
            // The clock of the timer below: in the tests, a slow computer does not move it.
            let start = executor.now();
            let files = reader.working_changes();
            (files, executor.now() - start)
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
                self.working.error = Some(explain_read_error(&err));
                return;
            }
        };
        self.working.error = None;
        self.working.changes = changes;
        if let Some(area) = self.working.selection.area() {
            let mut chosen = std::mem::take(&mut self.working.selection);
            chosen.retain(self.working.files(area));
            self.working.selection = chosen;
        }
        self.follow_disk(cx);
        self.read_conflict_list(cx);
        self.reshape(cx);
    }

    /// Keeps the commits on screen where they are, once the row has come or gone.
    pub(super) fn follow_working_row(&self, had_row: bool) {
        let has_row = self.snapshot().is_some_and(|s| s.has_working());
        let base = self.scroll.base_handle();
        let offset = base.offset();
        if had_row == has_row || offset.y >= px(0.) {
            return;
        }
        let row = px(self.row_height());
        let y = match has_row {
            true => offset.y - row,
            false => offset.y + row,
        };
        base.set_offset(point(offset.x, y.min(px(0.))));
    }

    /// Selects the row of the uncommitted changes.
    pub fn select_working(&mut self, cx: &mut Context<Self>) {
        if !self.snapshot().is_some_and(|s| s.has_working()) {
            return;
        }
        self.pulls.leave();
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

/// Moves files out of `area`: a renamed file takes its old name along.
pub(super) fn index_action<'a>(
    area: ChangeArea,
    files: impl IntoIterator<Item = &'a FileChange>,
) -> GitAction {
    let names = files
        .into_iter()
        .flat_map(|f| [Some(&f.path), f.old_path.as_ref()]);
    let paths = names.flatten().cloned().collect();
    match area {
        ChangeArea::Unstaged => GitAction::Stage { paths },
        ChangeArea::Staged => GitAction::Unstage { paths },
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
        opacity: view.working_opacity(),
        bright: view.bright_line().filter(|_| view.is_working_faded()),
    };
    let (muted, entity) = (muted_on(view.on_working(), cx), cx.entity().downgrade());
    row_frame(
        view,
        graph_row,
        content,
        title.clone(),
        view.on_working(),
        cx,
    )
    .id("working-row")
    .test_support()
    .aria_label(format!("{title}, {count}"))
    .on_click(cx.listener(|view, _, window, cx| {
        view.list_focus.focus(window, cx);
        view.select_working(cx);
    }))
    .child(div().flex_none().text_xs().text_color(muted).child(count))
    .context_menu(move |menu, _, _| {
        menu.item(entry(&entity, |view, window, cx| {
            view.export_uncommitted(window, cx)
        }))
    })
    .into_any_element()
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
    panel
        .child(
            div()
                .flex()
                .justify_between()
                .items_start()
                .gap_2()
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
                .child(layout_switch(view, cx)),
        )
        .children(AREAS.map(|area| group(view, area, cx)))
        .child(commit_form::render(view, cx))
        .into_any_element()
}

/// Side of a button that only has a sign.
const SIGN_BUTTON: f32 = 20.;

/// A small button that does not open the row it is in.
pub(super) fn small_button(
    id: ElementId,
    label: String,
    text: impl Into<SharedString>,
    cx: &Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> AnyElement {
    small_frame(id, label, cx, action)
        .px_1p5()
        .child(text.into())
        .into_any_element()
}

/// The same with a sign alone, in the center of a square.
pub(super) fn small_sign(
    id: ElementId,
    label: String,
    sign: Sign,
    cx: &Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> AnyElement {
    small_frame(id, label, cx, action)
        .size(zoomed(SIGN_BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .child(sign)
        .into_any_element()
}

fn small_frame(
    id: ElementId,
    label: String,
    cx: &Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    let theme = cx.theme();
    let (border, hover) = (theme.border, theme.list_hover);
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .flex_none()
        .rounded(zoomed(skin(cx).button_radius))
        .border_1()
        .border_color(border)
        .text_xs()
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(cx.listener(move |view, _, window, cx| {
            cx.stop_propagation();
            action(view, window, cx)
        }))
}

fn file_row(
    view: &RepoView,
    area: ChangeArea,
    index: usize,
    depth: Option<usize>,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let Some(change) = view.working.files(area).get(index) else {
        return div().into_any_element();
    };
    let id = match area {
        ChangeArea::Unstaged => "unstaged-file",
        ChangeArea::Staged => "staged-file",
    };
    let path = change.path.clone();
    let conflict = change.status == ChangeStatus::Conflicted;
    let (button, sign, label) = match area {
        // Staging a file in conflict is how git learns it is resolved.
        ChangeArea::Unstaged if conflict => (
            "stage-file",
            Sign::Check,
            t!("working.mark_resolved", path = path).into_owned(),
        ),
        ChangeArea::Unstaged => (
            "stage-file",
            Sign::Add,
            format!("{} {path}", t!("stage.file")),
        ),
        ChangeArea::Staged => (
            "unstage-file",
            Sign::Remove,
            format!("{} {path}", t!("unstage.file")),
        ),
    };
    let toggled = path.clone();
    let button = small_sign(
        (button, index).into(),
        label,
        sign,
        cx,
        move |view, _, cx| view.toggle_staged(area, &toggled, cx),
    );
    let row = FileRow {
        id: (id, index).into(),
        has_history: view.working_file_origin(&change.path).is_some(),
        button: Some(button),
        area: Some(area),
        chosen: view.working.selection.holds(area, &change.path),
        versions: None,
        depth,
    };
    change_row(view, row, change, cx, move |view, keys, window, cx| {
        view.click_file(area, &path, keys, window, cx)
    })
}

/// One group: its name and its button, then its files in a frame that scrolls on its own.
fn group(view: &RepoView, area: ChangeArea, cx: &mut Context<RepoView>) -> AnyElement {
    let (ids, title, verb, scroll) = match area {
        ChangeArea::Unstaged => (
            [
                "unstaged-header",
                "stage-all",
                "unstaged-files",
                "unstaged-scroll",
            ],
            t!("working.unstaged"),
            t!("stage.all"),
            &view.files_scroll,
        ),
        ChangeArea::Staged => (
            [
                "staged-header",
                "unstage-all",
                "staged-files",
                "staged-scroll",
            ],
            t!("working.staged"),
            t!("unstage.all"),
            &view.staged_scroll,
        ),
    };
    let [header, all, files, scrolled] = ids;
    let count = view.working.files(area).len();
    let place = FilePlace::Group(area);
    let rows = view.file_rows(place);
    let sizes = Rc::new(vec![
        size(px(1.), px(skin(cx).file_row * view.zoom()));
        rows.len()
    ]);
    let is_tree = view.file_layout() == FileLayout::Tree;
    let list = v_virtual_list(cx.entity(), files, sizes, move |view, range, _, cx| {
        let row = |row: &TreeRow| match row {
            TreeRow::Folder(folder) => folder_row(view, place, folder.clone(), cx),
            TreeRow::File { index, depth } => {
                file_row(view, area, *index, is_tree.then_some(*depth), cx)
            }
        };
        rows[range].iter().map(row).collect()
    });
    let button = (count > 0).then(|| {
        let action = move |view: &mut RepoView, _: &mut Window, cx: &mut Context<RepoView>| {
            view.toggle_all_staged(area, cx)
        };
        let tip = (area == ChangeArea::Unstaged)
            .then(|| written_for(&RunCommand(RepoCommand::StageAll), cx))
            .flatten()
            .map(|keys| format!("{verb}  {keys}"));
        let button = small_button(all.into(), verb.to_string(), verb.into_owned(), cx, action);
        div()
            .id(format!("{all}-tip"))
            .when_some(tip, |frame, tip| {
                frame.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(button)
    });
    let files = view.working.files(area).iter();
    let can_discard = area == ChangeArea::Unstaged
        && files
            .into_iter()
            .any(|f| f.status != ChangeStatus::Conflicted);
    let discard = can_discard.then(|| {
        let text = t!("discard.all.button");
        let ask = |view: &mut RepoView, window: &mut Window, cx: &mut Context<RepoView>| {
            view.ask_discard(None, window, cx)
        };
        let button = small_button(
            "discard-all".into(),
            text.to_string(),
            text.into_owned(),
            cx,
            ask,
        );
        div().text_color(cx.theme().danger).child(button)
    });
    let theme = cx.theme();
    div()
        .flex_1()
        .min_h(zoomed(MIN_GROUP_HEIGHT))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id(header)
                .test_support()
                .aria_label(format!("{title}, {count}"))
                .min_h(zoomed(skin(cx).file_row))
                .flex_none()
                .flex()
                // In a narrow panel the buttons go below: the name is never cut.
                .flex_wrap()
                .items_center()
                .gap_1()
                .px(zoomed(8.))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(count.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .children(discard)
                        .children(button),
                ),
        )
        .child(div().flex_1().min_h_0().flex().flex_col().child(scrolling(
            scrolled,
            list,
            scroll,
            px(0.),
        )))
        .children(file_picks::bar(view, area, cx))
        .into_any_element()
}
