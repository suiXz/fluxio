//! The changed files, as a list or in their folders.

use std::collections::HashSet;

use fluxio_core::{ChangeArea, ChangeStatus, FileChange};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Modifiers, ScrollStrategy, Stateful, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{FoldFolder, NextFile, PreviousFile, UnfoldFolder};
use super::icons;
use super::repo_view::RepoView;
use super::switch::switch;
use super::theme::skin;
use super::working::{files_label, index_action, small_button};
use super::zoomed;
use crate::model::file_tree::{Folder, TreeRow, file_tree, is_inside};
use crate::settings::FileLayout;

/// Space before a row, for each folder it is in.
const INDENT: f32 = 16.0;

/// A list of files: the ones of a commit or a comparison, or one of the uncommitted groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FilePlace {
    Commit,
    Group(ChangeArea),
}

/// How the files are laid out, and the folders that are folded.
#[derive(Default)]
pub(super) struct FileFolders {
    pub layout: FileLayout,
    folded: HashSet<(FilePlace, String)>,
    /// The folder the keyboard is on, instead of a file.
    current: Option<(FilePlace, String)>,
}

impl FileFolders {
    pub fn new(layout: FileLayout) -> Self {
        Self {
            layout,
            ..Default::default()
        }
    }

    fn is_on(&self, place: FilePlace, folder: &str) -> bool {
        let current = self.current.as_ref();
        current.is_some_and(|(at, path)| *at == place && path == folder)
    }
}

impl RepoView {
    pub fn file_layout(&self) -> FileLayout {
        self.folders.layout
    }

    /// Shows the files as a list or in their folders, everywhere, and remembers it.
    pub fn set_file_layout(&mut self, layout: FileLayout, cx: &mut Context<Self>) {
        if layout == self.folders.layout {
            return;
        }
        self.change_settings(|settings| settings.file_layout = layout, cx);
        self.folders.layout = layout;
        self.folders.current = None;
        cx.notify();
    }

    pub(super) fn files_in(&self, place: FilePlace) -> &[FileChange] {
        match place {
            FilePlace::Commit => self.listed_changes().unwrap_or_default(),
            FilePlace::Group(area) => self.working.files(area),
        }
    }

    /// The rows of a list of files, as they are laid out.
    pub(super) fn file_rows(&self, place: FilePlace) -> Vec<TreeRow> {
        let files = self.files_in(place);
        let flat = |index| TreeRow::File { index, depth: 0 };
        match (self.folders.layout, place) {
            (FileLayout::Tree, _) => {
                let folded = self.folders.folded.iter();
                let folded = folded.filter(|(at, _)| *at == place);
                let folded = folded.map(|(_, path)| path.as_str()).collect();
                let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
                file_tree(&paths, &folded)
            }
            (FileLayout::List, FilePlace::Commit) => {
                self.file_order().into_iter().map(flat).collect()
            }
            (FileLayout::List, FilePlace::Group(_)) => (0..files.len()).map(flat).collect(),
        }
    }

    /// The files that have a row, in the order of the rows.
    pub(super) fn shown_files(&self, place: FilePlace) -> Vec<FileChange> {
        let files = self.files_in(place);
        let index = |row| match row {
            TreeRow::File { index, .. } => Some(index),
            TreeRow::Folder(_) => None,
        };
        let rows = self.file_rows(place).into_iter().filter_map(index);
        rows.map(|index| files[index].clone()).collect()
    }

    pub(super) fn scroll_to_file(&self, place: FilePlace, path: &str) {
        let files = self.files_in(place);
        let row = self.file_rows(place).into_iter().position(
            |row| matches!(row, TreeRow::File { index, .. } if files[index].path == path),
        );
        let scroll = match place {
            FilePlace::Group(ChangeArea::Staged) => &self.staged_scroll,
            _ => &self.files_scroll,
        };
        if let Some(row) = row {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    /// The keyboard goes back to the open file.
    pub(super) fn leave_folder(&mut self) {
        self.folders.current = None;
    }

    fn folder_files(&self, area: ChangeArea, folder: &str) -> Vec<&FileChange> {
        let files = self.working.files(area).iter();
        files.filter(|file| is_inside(&file.path, folder)).collect()
    }

    fn fold(&mut self, place: FilePlace, folder: &str, fold: bool, cx: &mut Context<Self>) {
        let key = (place, folder.to_owned());
        match fold {
            true => self.folders.folded.insert(key.clone()),
            false => self.folders.folded.remove(&key),
        };
        self.folders.current = Some(key);
        // No action on a file that is out of sight.
        if let FilePlace::Group(area) = place
            && self.working.selection.area() == Some(area)
        {
            let shown = self.shown_files(place);
            self.working.selection.retain(&shown);
        }
        cx.notify();
    }

    fn click_folder(
        &mut self,
        place: FilePlace,
        folder: &Folder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_center(window, cx);
        self.fold(place, &folder.path, folder.open, cx);
    }

    /// Stages or unstages the files of a folder; a conflict is left for the user to resolve.
    fn toggle_folder_files(&mut self, area: ChangeArea, folder: &str, cx: &mut Context<Self>) {
        let files = self.folder_files(area, folder).into_iter();
        let action = index_action(area, files.filter(|f| f.status != ChangeStatus::Conflicted));
        self.run_action(action, cx);
    }

    /// Whether this file of a commit is the open one; in a stash, a lit file is a chosen one.
    pub(super) fn is_open_in_commit(&self, path: &str) -> bool {
        self.open_file() == Some((path, None)) && self.listed_stash().is_none()
    }

    /// The list the keyboard is in, and the file open from it.
    fn current_file(&self) -> Option<(FilePlace, String)> {
        let (path, area) = self.open_file()?;
        let place = area.map_or(FilePlace::Commit, FilePlace::Group);
        let listed = self.files_in(place).iter().any(|file| file.path == path);
        listed.then(|| (place, path.to_owned()))
    }

    /// Opens the file after the current row, or before it.
    fn open_beside(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((place, path)) = self.folders.current.clone().or_else(|| self.current_file())
        else {
            return false;
        };
        let files = self.files_in(place);
        let rows = self.file_rows(place);
        let here = rows.iter().position(|row| match row {
            TreeRow::Folder(folder) => folder.path == path,
            TreeRow::File { index, .. } => files[*index].path == path,
        });
        let Some(here) = here else {
            return false;
        };
        let file = |row: &TreeRow| match row {
            TreeRow::File { index, .. } => Some(files[*index].path.clone()),
            TreeRow::Folder(_) => None,
        };
        let next = match down {
            true => rows[here + 1..].iter().find_map(file),
            false => rows[..here].iter().rev().find_map(file),
        };
        if let Some(next) = next {
            self.scroll_to_file(place, &next);
            match place {
                FilePlace::Commit => self.open_diff(next, window, cx),
                FilePlace::Group(area) => {
                    self.click_file(area, &next, Modifiers::default(), window, cx)
                }
            }
        }
        true
    }

    pub(super) fn on_next_file(
        &mut self,
        _: &NextFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_beside(true, window, cx) {
            cx.propagate();
        }
    }

    pub(super) fn on_previous_file(
        &mut self,
        _: &PreviousFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_beside(false, window, cx) {
            cx.propagate();
        }
    }

    /// Folds the current folder, or the one around it.
    pub(super) fn on_fold_folder(
        &mut self,
        _: &FoldFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.folders.current.clone().or_else(|| self.current_file());
        let Some((place, path)) = current else {
            return cx.propagate();
        };
        let open = self
            .file_rows(place)
            .into_iter()
            .filter_map(|row| match row {
                TreeRow::Folder(folder) if folder.open => Some(folder.path),
                _ => None,
            });
        let around = open
            .filter(|folder| *folder == path || is_inside(&path, folder))
            .max_by_key(String::len);
        match around {
            Some(folder) => self.fold(place, &folder, true, cx),
            None => cx.propagate(),
        }
    }

    pub(super) fn on_unfold_folder(
        &mut self,
        _: &UnfoldFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.folders.current.clone() {
            Some((place, folder)) => self.fold(place, &folder, false, cx),
            None => cx.propagate(),
        }
    }
}

/// List or tree, for all the files of the application.
pub(super) fn layout_switch(view: &RepoView, cx: &mut Context<RepoView>) -> impl IntoElement {
    let options = [
        (
            "files-as-list",
            FileLayout::List,
            t!("files_layout.list").into(),
        ),
        (
            "files-as-tree",
            FileLayout::Tree,
            t!("files_layout.tree").into(),
        ),
    ];
    switch(options, view.file_layout(), RepoView::set_file_layout, cx)
}

/// Space before a row that is this deep.
pub(super) fn indent(depth: usize) -> f32 {
    depth as f32 * INDENT
}

/// The row of a folder: how many files it holds, if known, is shown when it is folded.
pub(super) fn folder_line(
    id: ElementId,
    path: &str,
    name: &str,
    depth: usize,
    open: bool,
    count: Option<String>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.list_hover);
    let chevron = match open {
        true => icons::UNFOLDED,
        false => icons::FOLDED,
    };
    let label = match &count {
        Some(count) => format!("{path}, {count}"),
        None => path.to_owned(),
    };
    div()
        .id(id)
        .aria_label(label)
        .aria_expanded(open)
        .h(zoomed(skin(cx).file_row))
        .w_full()
        .pl(zoomed(8. + indent(depth)))
        .pr(zoomed(8.))
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .hover(move |row| row.bg(hover))
        .flex()
        .gap_2()
        .items_center()
        .child(Icon::new(chevron).xsmall().text_color(muted))
        .child(Icon::new(icons::FOLDER).small().text_color(muted))
        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
        .children(
            count
                .filter(|_| !open)
                .map(|count| div().flex_none().text_xs().text_color(muted).child(count)),
        )
}

pub(super) fn folder_row(
    view: &RepoView,
    place: FilePlace,
    folder: Folder,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let hover = cx.theme().list_hover;
    let (kind, area) = match place {
        FilePlace::Commit => ("folder", None),
        FilePlace::Group(ChangeArea::Unstaged) => ("unstaged-folder", Some(ChangeArea::Unstaged)),
        FilePlace::Group(ChangeArea::Staged) => ("staged-folder", Some(ChangeArea::Staged)),
    };
    let files = area.map_or(Vec::new(), |area| view.folder_files(area, &folder.path));
    let free = files.iter().any(|f| f.status != ChangeStatus::Conflicted);
    let can_stash = view.has_commit() && files.iter().any(|file| view.can_stash(file));
    let button = area.filter(|_| free).map(|area| {
        let (id, sign, verb) = match area {
            ChangeArea::Unstaged => ("stage-folder", "+", t!("stage.file")),
            ChangeArea::Staged => ("unstage-folder", "−", t!("unstage.file")),
        };
        let path = folder.path.clone();
        small_button(
            ElementId::Name(format!("{id}:{path}").into()),
            format!("{verb} {path}"),
            sign,
            cx,
            move |view, _, cx| view.toggle_folder_files(area, &path, cx),
        )
    });
    let count = files_label(folder.count);
    let clicked = folder.clone();
    let (entity, path) = (cx.entity().downgrade(), folder.path.clone());
    let id = ElementId::Name(format!("{kind}:{}", folder.path).into());
    let Folder {
        path: whole,
        name,
        depth,
        open,
        ..
    } = &folder;
    let row = folder_line(id, whole, name, *depth, *open, Some(count), cx)
        .test_support()
        .when(view.folders.is_on(place, whole), |row| row.bg(hover))
        .on_click(
            cx.listener(move |view, _, window, cx| view.click_folder(place, &clicked, window, cx)),
        )
        .children(button);
    let Some(area) = area else {
        return row.into_any_element();
    };
    row.context_menu(move |menu, _, _| {
        let item = |label: String,
                    act: fn(
            &mut RepoView,
            ChangeArea,
            &str,
            &mut Window,
            &mut Context<RepoView>,
        )| {
            let (entity, path) = (entity.clone(), path.clone());
            PopupMenuItem::new(label).on_click(move |_, window, cx: &mut App| {
                let _ = entity.update(cx, |view, cx| act(view, area, &path, window, cx));
            })
        };
        let stash = item(
            t!("stash.files.menu").into_owned(),
            |view, area, folder, window, cx| {
                let files = view.stash_of(&view.folder_files(area, folder));
                view.ask_stash_of(files, window, cx)
            },
        );
        menu.item(stash.disabled(!can_stash))
            .when(area == ChangeArea::Unstaged, |menu| {
                let discard = item(
                    t!("discard.some.button").into_owned(),
                    |view, area, folder, window, cx| {
                        let files = view.folder_files(area, folder).into_iter();
                        let files = files.cloned().collect();
                        view.discard_several(files, window, cx)
                    },
                );
                menu.item(discard.disabled(!free))
            })
    })
    .into_any_element()
}
