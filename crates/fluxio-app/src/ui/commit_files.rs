//! All the files of the selected commit, changed by it or not, read as their folders are opened.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use fluxio_core::{CommitId, DiffSource, EntryKind, FileChange, ReadError, TreeEntry};
use fluxio_git::actions::GitAction;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, v_virtual_list};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, Entity, FontWeight, Subscription, Task,
    TestSupportExt, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::detail_panel::{status_color, status_mark};
use super::file_tree::{folder_line, indent};
use super::folders_prompt::receive_entry;
use super::icons;
use super::repo_view::RepoView;
use super::switch::switch;
use super::theme::{selection, skin};
use super::working::files_label;
use super::{scrolling, zoomed};
use crate::i18n::{edit_menu, explain_read_error, sync_placeholder};
use crate::model::file_tree::{TreeRow, file_tree};

/// A row of the tree: a folder, or what it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    path: String,
    name: String,
    depth: usize,
    kind: EntryKind,
    open: bool,
    /// How many files a folder holds, when they were all read.
    count: Option<usize>,
}

/// What is known of the files of a commit. Folders stay open from one commit to the next.
pub(super) struct CommitFiles {
    shown: bool,
    filter: Entity<InputState>,
    _filter_changes: Subscription,
    commit: Option<CommitId>,
    open: HashSet<String>,
    /// What each folder holds, or nothing yet while it is read.
    folders: HashMap<String, Option<Vec<TreeEntry>>>,
    /// Every path, read once a filter needs them.
    all: Option<Rc<Vec<String>>>,
    rows: Rc<Vec<Row>>,
    error: Option<String>,
    _loads: Vec<Task<()>>,
    _all_load: Option<Task<()>>,
}

impl CommitFiles {
    pub fn new(window: &mut Window, cx: &mut Context<RepoView>) -> Self {
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("commit_files.filter")));
        let changes = cx.subscribe(&filter, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                view.list_commit_files(cx);
            }
        });
        Self {
            shown: false,
            filter,
            _filter_changes: changes,
            commit: None,
            open: HashSet::new(),
            folders: HashMap::new(),
            all: None,
            rows: Rc::default(),
            error: None,
            _loads: Vec::new(),
            _all_load: None,
        }
    }

    /// The rows of a folder and of the open ones in it; adds the folders still to read.
    fn add_rows(&self, folder: &str, depth: usize, rows: &mut Vec<Row>, missing: &mut Vec<String>) {
        let entries = match self.folders.get(folder) {
            Some(Some(entries)) => entries,
            Some(None) => return,
            None => return missing.push(folder.to_owned()),
        };
        for entry in entries {
            let open = entry.kind == EntryKind::Folder && self.open.contains(&entry.path);
            rows.push(Row {
                path: entry.path.clone(),
                name: entry.name.clone(),
                depth,
                kind: entry.kind,
                open,
                count: None,
            });
            if open {
                self.add_rows(&entry.path, depth + 1, rows, missing);
            }
        }
    }
}

/// The files whose path contains `lowercase`, in their folders.
fn found_rows(all: &[String], lowercase: &str) -> Vec<Row> {
    let paths = all.iter().map(String::as_str);
    let paths: Vec<&str> = paths
        .filter(|path| path.to_lowercase().contains(lowercase))
        .collect();
    let row = |row| match row {
        TreeRow::Folder(folder) => Row {
            path: folder.path,
            name: folder.name,
            depth: folder.depth,
            kind: EntryKind::Folder,
            open: folder.open,
            count: Some(folder.count),
        },
        TreeRow::File { index, depth } => {
            let path: &str = paths[index];
            Row {
                path: path.to_owned(),
                name: path.rsplit('/').next().unwrap_or(path).to_owned(),
                depth,
                kind: EntryKind::File,
                open: false,
                count: None,
            }
        }
    };
    let rows = file_tree(&paths, &HashSet::new()).into_iter();
    rows.map(row).collect()
}

impl RepoView {
    /// The commit whose files can all be shown: not a comparison, nor a stash, nor several.
    fn commit_with_files(&self) -> Option<&CommitId> {
        if self.comparison().is_some() || self.has_several() || self.listed_stash().is_some() {
            return None;
        }
        Some(&self.detail()?.commit.id)
    }

    pub(super) fn shows_all_files(&self) -> bool {
        self.commit_files.shown && self.commit_with_files().is_some()
    }

    /// Shows all the files of the commit, or only the ones it changes.
    pub fn show_all_files(&mut self, all: bool, cx: &mut Context<Self>) {
        self.commit_files.shown = all;
        cx.notify();
    }

    /// Follows the selected commit.
    pub(super) fn follow_commit_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let filter = self.commit_files.filter.clone();
        sync_placeholder(&filter, "commit_files.filter", window, cx);
        if !self.shows_all_files() || self.commit_with_files() == self.commit_files.commit.as_ref()
        {
            return;
        }
        let commit = self.commit_with_files().cloned();
        let files = &mut self.commit_files;
        files.commit = commit;
        files.folders.clear();
        files.all = None;
        files._loads.clear();
        files._all_load = None;
        self.list_commit_files(cx);
    }

    fn filter_text(&self, cx: &App) -> String {
        let text = self.commit_files.filter.read(cx).value();
        text.trim().to_lowercase()
    }

    /// Lists what is read, and reads what is missing; the rows on screen stay until then.
    fn list_commit_files(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(commit) = self.commit_files.commit.clone() else {
            return;
        };
        let filter = self.filter_text(cx);
        let files = &mut self.commit_files;
        if !filter.is_empty() {
            match files.all.clone() {
                Some(all) => files.rows = Rc::new(found_rows(&all, &filter)),
                None => self.read_all_files(commit, cx),
            }
            return;
        }
        let (mut rows, mut missing) = (Vec::new(), Vec::new());
        files.add_rows("", 0, &mut rows, &mut missing);
        if matches!(files.folders.get(""), Some(Some(_))) {
            files.rows = Rc::new(rows);
        }
        for folder in missing {
            self.read_folder(&commit, folder, cx);
        }
    }

    fn read_folder(&mut self, commit: &CommitId, folder: String, cx: &mut Context<Self>) {
        self.commit_files.folders.insert(folder.clone(), None);
        let (reader, commit) = (self.reader.clone(), commit.clone());
        let path = folder.clone();
        let task = cx.background_spawn(async move { reader.commit_folder(&commit, &path) });
        let load = cx.spawn(async move |this, cx| {
            let read = task.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(entries) = view.read_or_say(read) {
                    view.commit_files.folders.insert(folder, Some(entries));
                }
                view.list_commit_files(cx);
            });
        });
        // Dropped when another commit is shown.
        self.commit_files._loads.push(load);
    }

    fn read_all_files(&mut self, commit: CommitId, cx: &mut Context<Self>) {
        if self.commit_files._all_load.is_some() {
            return;
        }
        let reader = self.reader.clone();
        let task = cx.background_spawn(async move { reader.commit_files(&commit) });
        self.commit_files._all_load = Some(cx.spawn(async move |this, cx| {
            let read = task.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(all) = view.read_or_say(read) {
                    view.commit_files.all = Some(Rc::new(all));
                    view.list_commit_files(cx);
                }
                cx.notify();
            });
        }));
    }

    fn read_or_say<T>(&mut self, read: Result<T, ReadError>) -> Option<T> {
        self.commit_files.error = read.as_ref().err().map(explain_read_error);
        read.ok()
    }

    /// Opens a folder or folds it; what a filter found stays open.
    fn toggle_commit_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.filter_text(cx).is_empty() {
            return;
        }
        let open = &mut self.commit_files.open;
        if !open.remove(path) {
            open.insert(path.to_owned());
        }
        self.list_commit_files(cx);
    }

    /// Asks where to write the file, as it is in the commit.
    fn save_copy(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(commit) = self.commit_with_files().cloned() else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or(&path);
        let folder = std::env::home_dir().unwrap_or_else(|| self.path().to_path_buf());
        let picked = cx.prompt_for_new_path(&folder, Some(name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(to))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.run_action(GitAction::SaveCopy { commit, path, to }, cx)
            });
        })
        .detach();
    }
}

/// The files the commit changes, or all of them; nothing where there is no choice.
pub(super) fn choice(
    view: &RepoView,
    changes: &[FileChange],
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    view.commit_with_files()?;
    let changed = match changes.len() {
        1 => t!("commit_files.changed.one", count = 1),
        count => t!("commit_files.changed.other", count = count),
    };
    let options = [
        ("changed-files", false, changed.into()),
        ("all-files", true, t!("commit_files.all").into()),
    ];
    let choice = switch(
        options,
        view.shows_all_files(),
        RepoView::show_all_files,
        cx,
    );
    Some(div().flex().child(choice).into_any_element())
}

/// The filter, then the tree.
pub(super) fn render(
    view: &RepoView,
    panel: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let files = &view.commit_files;
    let (muted, field) = (cx.theme().muted_foreground, cx.theme().muted);
    let panel = panel.child(
        Input::new(&files.filter)
            .id("commit-files-filter")
            .prefix(Icon::new(icons::SEARCH).small().text_color(muted))
            .bordered(false)
            .rounded(zoomed(skin(cx).button_radius))
            .bg(field)
            .context_menu(edit_menu),
    );
    let note = match (&files.error, files.rows.is_empty()) {
        (Some(error), _) => Some(error.clone()),
        (None, false) => None,
        (None, true) if files.all.is_some() => Some(t!("commit_files.none").into_owned()),
        (None, true) => Some("…".to_owned()),
    };
    if let Some(note) = note {
        let note = div()
            .id("commit-files-note")
            .test_support()
            .aria_label(note.clone())
            .text_color(muted)
            .child(note);
        return panel.child(note).into_any_element();
    }
    let rows = files.rows.clone();
    let sizes = Rc::new(vec![
        size(px(1.), px(skin(cx).file_row * view.zoom()));
        rows.len()
    ]);
    let list = v_virtual_list(
        cx.entity(),
        "commit-files",
        sizes,
        move |view, range, _, cx| {
            rows[range]
                .iter()
                .map(|row| render_row(view, row, cx))
                .collect()
        },
    );
    panel
        .child(scrolling(
            "commit-files-scroll",
            list,
            &view.files_scroll,
            px(0.),
        ))
        .into_any_element()
}

fn render_row(view: &RepoView, row: &Row, cx: &mut Context<RepoView>) -> AnyElement {
    match row.kind {
        EntryKind::Folder => {
            let id = ElementId::Name(format!("tree-folder:{}", row.path).into());
            let count = row.count.map(files_label);
            let path = row.path.clone();
            folder_line(id, &row.path, &row.name, row.depth, row.open, count, cx)
                .test_support()
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_commit_folder(&path, cx)))
                .into_any_element()
        }
        EntryKind::File => file_row(view, row, cx),
        EntryKind::Submodule => {
            let muted = cx.theme().muted_foreground;
            line(row, cx)
                .test_support()
                .child(Icon::new(icons::SUBMODULE).xsmall().text_color(muted))
                .child(div().min_w_0().truncate().child(row.name.clone()))
                .into_any_element()
        }
    }
}

fn line(row: &Row, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(ElementId::Name(format!("tree-file:{}", row.path).into()))
        .aria_label(row.path.clone())
        .h(zoomed(skin(cx).file_row))
        .w_full()
        .pl(zoomed(8. + indent(row.depth)))
        .pr(zoomed(8.))
        .rounded(zoomed(skin(cx).row_radius))
        .flex()
        .gap_2()
        .items_center()
}

/// A file, with a letter when the commit changes it.
fn file_row(view: &RepoView, row: &Row, cx: &mut Context<RepoView>) -> AnyElement {
    let mut changes = view.listed_changes().unwrap_or_default().iter();
    let status = changes.find(|c| c.path == row.path).map(|c| c.status);
    let (hover, chosen) = (cx.theme().list_hover, selection(cx));
    let is_open = view.open_content() == Some(row.path.as_str());
    let (left_out, muted) = (view.is_left_out(&row.path), cx.theme().muted_foreground);
    let (path, entity) = (row.path.clone(), cx.entity().downgrade());
    let menu_path = row.path.clone();
    line(row, cx)
        .test_support()
        .cursor_pointer()
        .map(|line| match is_open {
            true => line.bg(chosen).aria_selected(true),
            false => line.hover(move |line| line.bg(hover)),
        })
        .on_click(cx.listener(move |view, _, window, cx| view.open_file_content(&path, window, cx)))
        .child(
            div()
                .w(zoomed(12.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .when_some(status, |mark, status| {
                    mark.text_color(status_color(status, cx))
                        .child(status_mark(status))
                }),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(left_out, |name| name.text_color(muted))
                .child(row.name.clone()),
        )
        .context_menu(move |menu, _, cx| {
            let menu = receive_entry(menu, &entity, &menu_path, cx);
            let item = |label: String, act: fn(&mut RepoView, &str, &mut Window, &mut Context<RepoView>)| {
                let (entity, path) = (entity.clone(), menu_path.clone());
                PopupMenuItem::new(label).on_click(move |_, window, cx: &mut App| {
                    let _ = entity.update(cx, |view, cx| act(view, &path, window, cx));
                })
            };
            menu.item(item(t!("version.take").into(), |view, path, _, cx| {
                if let Some(commit) = view.commit_with_files().cloned() {
                    view.take_version(&commit, path, commit.short(), false, cx)
                }
            }))
            .item(item(t!("version.save.menu").into(), |view, path, _, cx| {
                view.save_copy(path.to_owned(), cx)
            }))
            .item(item(t!("compare.with_now").into(), |view, path, window, cx| {
                if let Some(from) = view.commit_with_files().cloned() {
                    let backwards = false;
                    let source = DiffSource::Now { from, backwards };
                    view.show_diff(path.to_owned(), source, window, cx)
                }
            }))
            .separator()
            .item(item(t!("file_menu.history").into(), |view, path, _, cx| {
                view.open_history(path, cx)
            }))
            .item(item(t!("file_menu.blame").into(), |view, path, window, cx| {
                view.open_blame(path, window, cx)
            }))
            .item(item(t!("file_menu.copy_path").into(), |_, path, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(path.to_owned()))
            }))
        })
        .into_any_element()
}
