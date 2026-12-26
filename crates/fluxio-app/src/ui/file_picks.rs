//! Choosing several uncommitted files, and what can be done with them together.

use fluxio_core::{ChangeArea, ChangeStatus, DiffSource, FileChange};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, Modifiers, TestSupportExt, WeakEntity, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::actions::{ExtendDown, ExtendUp};
use super::file_tree::FilePlace;
use super::ignoring;
use super::patch_export::entry;
use super::repo_view::RepoView;
use super::theme::{selection, skin};
use super::working::{files_label, index_action, small_button};
use super::zoomed;

/// The files a stash takes, chosen among the uncommitted ones.
#[derive(Clone, Debug, Default)]
pub(super) struct StashFiles {
    /// What git is given: a renamed file goes with its two names.
    pub paths: Vec<String>,
    /// What is shown.
    pub names: Vec<String>,
    /// Files among them that are staged in part.
    halves: Vec<String>,
    /// Staged files that stay.
    left_staged: usize,
}

impl StashFiles {
    /// What becomes of the other files, then of the ones staged in part.
    pub fn notes(&self) -> Vec<String> {
        let others = match self.left_staged {
            0 => t!("stash.files.others"),
            1 => t!("stash.files.staged.one", count = 1),
            count => t!("stash.files.staged.other", count = count),
        };
        let halves = match self.halves.as_slice() {
            [] => None,
            [path] => Some(t!("stash.files.half.one", path = path)),
            paths => Some(t!("stash.files.half.other", count = paths.len())),
        };
        [Some(others), halves]
            .into_iter()
            .flatten()
            .map(|note| note.into_owned())
            .collect()
    }
}

impl RepoView {
    /// How many files of a group are chosen.
    pub fn chosen_file_count(&self, area: ChangeArea) -> usize {
        self.working.selection.count(area)
    }

    pub(super) fn has_several_files(&self) -> bool {
        let area = self.working.selection.area();
        self.on_working() && area.is_some_and(|area| self.chosen_file_count(area) > 1)
    }

    /// Goes back to no file chosen.
    pub(super) fn leave_files(&mut self, cx: &mut Context<Self>) {
        self.working.selection.clear();
        cx.notify();
    }

    /// Git makes no stash before the first commit.
    pub(super) fn has_commit(&self) -> bool {
        self.snapshot().is_some_and(|s| s.head.target().is_some())
    }

    fn chosen_files(&self, area: ChangeArea) -> Vec<&FileChange> {
        let files = self.working.files(area).iter();
        files
            .filter(|file| self.working.selection.holds(area, &file.path))
            .collect()
    }

    /// What a menu opened on `path` acts on: the chosen files when it is one of several.
    pub(super) fn files_from(&self, area: ChangeArea, path: &str) -> Vec<&FileChange> {
        let chosen = self.chosen_files(area);
        if chosen.len() > 1 && chosen.iter().any(|file| file.path == path) {
            return chosen;
        }
        let mut files = self.working.files(area).iter();
        files.find(|file| file.path == path).into_iter().collect()
    }

    /// A click on a file: ⌘, or Ctrl, adds it or takes it out, ⇧ goes on to it; its diff is shown.
    pub(super) fn click_file(
        &mut self,
        area: ChangeArea,
        path: &str,
        keys: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = &self.shown_files(FilePlace::Group(area));
        let Some(index) = files.iter().position(|file| file.path == path) else {
            return;
        };
        let conflict = files[index].status == ChangeStatus::Conflicted;
        let mut chosen = self.working.selection.clone();
        if keys.secondary(cx) {
            chosen.toggle(area, files, index);
        } else if keys.shift {
            chosen.extend_to(area, files, index);
        } else {
            chosen.choose(area, path);
        }
        self.working.selection = chosen;
        match conflict {
            true => self.open_conflict(path.to_owned(), window, cx),
            false => self.show_diff(path.to_owned(), DiffSource::Working(area), window, cx),
        }
        cx.notify();
    }

    /// Chooses one file more, or one less when it comes back to where the range starts.
    pub(super) fn step_files(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = self.working.selection.area() else {
            return;
        };
        let mut chosen = self.working.selection.clone();
        let Some(path) = chosen.step(&self.shown_files(FilePlace::Group(area)), down) else {
            return;
        };
        self.working.selection = chosen;
        self.scroll_to_file(FilePlace::Group(area), &path);
        self.show_diff(path, DiffSource::Working(area), window, cx);
        cx.notify();
    }

    pub(super) fn on_extend_files_down(
        &mut self,
        _: &ExtendDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.on_working() {
            true => self.step_files(true, window, cx),
            false => cx.propagate(),
        }
    }

    pub(super) fn on_extend_files_up(
        &mut self,
        _: &ExtendUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.on_working() {
            true => self.step_files(false, window, cx),
            false => cx.propagate(),
        }
    }

    /// Stages or unstages the files a menu or the bar acts on.
    fn toggle_files(&mut self, area: ChangeArea, path: &str, cx: &mut Context<Self>) {
        let action = index_action(area, self.files_from(area, path));
        self.run_action(action, cx);
    }

    /// Asks before losing the unstaged changes of the files a menu or the bar acts on.
    fn discard_files(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.files_from(ChangeArea::Unstaged, path);
        if files.len() < 2 {
            return self.ask_discard(Some(path), window, cx);
        }
        let files = files.into_iter().cloned().collect();
        self.discard_several(files, window, cx);
    }

    /// Asks before losing the unstaged changes of several files, except those in conflict.
    pub(super) fn discard_several(
        &mut self,
        mut files: Vec<FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        files.retain(|file| file.status != ChangeStatus::Conflicted);
        let label = files_label(files.len());
        let title = t!("discard.some.title", files = label).into_owned();
        let text = t!("discard.all.text", files = label).into_owned();
        self.confirm_discard(&files, title, text, window, cx);
    }

    /// Asks for the name of a stash of the files a menu or the bar acts on.
    pub fn ask_stash_files(
        &mut self,
        area: ChangeArea,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = self.stash_of(&self.files_from(area, path));
        if !files.names.is_empty() {
            self.ask_stash_of(files, window, cx);
        }
    }

    /// A stash of these files alone: git leaves out the submodules and the files in conflict.
    pub(super) fn stash_of(&self, files: &[&FileChange]) -> StashFiles {
        let staged = self.working.files(ChangeArea::Staged);
        let unstaged = self.working.files(ChangeArea::Unstaged);
        let mut taken = StashFiles::default();
        for file in files.iter().filter(|file| self.can_stash(file)) {
            let in_index = staged.iter().find(|other| other.path == file.path);
            // A file renamed in the index, chosen among the unstaged ones, keeps its old name.
            let old = [Some(*file), in_index].map(|file| file?.old_path.as_ref());
            taken.paths.push(file.path.clone());
            for old in old.into_iter().flatten() {
                if !taken.paths.contains(old) {
                    taken.paths.push(old.clone());
                }
            }
            if in_index.is_some() && unstaged.iter().any(|other| other.path == file.path) {
                taken.halves.push(file.path.clone());
            }
            taken.names.push(file.path.clone());
        }
        let stays = |file: &&FileChange| !taken.names.contains(&file.path);
        taken.left_staged = staged.iter().filter(stays).count();
        taken
    }

    pub(super) fn can_stash(&self, file: &FileChange) -> bool {
        file.status != ChangeStatus::Conflicted && !self.is_submodule(&file.path)
    }
}

/// Under a group with several files chosen: how many, and what to do with them.
pub(super) fn bar(
    view: &RepoView,
    area: ChangeArea,
    cx: &mut Context<RepoView>,
) -> Option<AnyElement> {
    let files = view.chosen_files(area);
    if files.len() < 2 {
        return None;
    }
    let first = files[0].path.clone();
    let can_stash = view.has_commit() && files.iter().any(|file| view.can_stash(file));
    let (id, toggle_id, toggle) = match area {
        ChangeArea::Unstaged => ("unstaged-chosen", "stage-chosen", t!("stage.file")),
        ChangeArea::Staged => ("staged-chosen", "unstage-chosen", t!("unstage.file")),
    };
    let label = files_label(files.len());
    let spoken = |verb: &str| format!("{verb}, {label}");
    let path = first.clone();
    let toggle = small_button(
        toggle_id.into(),
        spoken(&toggle),
        toggle.into_owned(),
        cx,
        move |view, _, cx| view.toggle_files(area, &path, cx),
    );
    let path = first.clone();
    let stash = can_stash.then(|| {
        let text = t!("stash.files.menu");
        small_button(
            "stash-chosen".into(),
            spoken(&text),
            text.into_owned(),
            cx,
            move |view, window, cx| view.ask_stash_files(area, &path, window, cx),
        )
    });
    let discard = (area == ChangeArea::Unstaged).then(|| {
        let text = t!("discard.some.button");
        let button = small_button(
            "discard-chosen".into(),
            spoken(&text),
            text.into_owned(),
            cx,
            move |view, window, cx| view.discard_files(&first, window, cx),
        );
        div().text_color(cx.theme().danger).child(button)
    });
    let bar = div()
        .id(id)
        .test_support()
        .aria_label(label.clone())
        .flex_none()
        .flex()
        // In a narrow panel the buttons go below: the count is never cut.
        .flex_wrap()
        .items_center()
        .gap_1()
        .px(zoomed(8.))
        .py_1()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(selection(cx))
        .child(
            div()
                .flex_1()
                .flex_shrink_0()
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .child(toggle)
        .children(stash)
        .children(discard);
    Some(bar.into_any_element())
}

/// First entries of the menu of an uncommitted file; the second value tells whether they are for
/// several files, and stand alone.
pub(super) fn menu(
    menu: PopupMenu,
    entity: &WeakEntity<RepoView>,
    area: ChangeArea,
    path: &str,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> (PopupMenu, bool) {
    let Some(view) = entity.upgrade() else {
        return (menu, false);
    };
    let view = view.read(cx);
    let files = view.files_from(area, path);
    let several = files.len() > 1;
    // A conflict has a way of its own to be resolved.
    if files.iter().all(|f| f.status == ChangeStatus::Conflicted) {
        return (menu, false);
    }
    let named = |one: String, verb: &str| match several {
        true => t!(verb, files = files_label(files.len())).into_owned(),
        false => one,
    };
    let toggle = match area {
        ChangeArea::Unstaged => named(t!("stage.file").into(), "stage.some"),
        ChangeArea::Staged => named(t!("unstage.file").into(), "unstage.some"),
    };
    let item =
        |label: String,
         act: fn(&mut RepoView, ChangeArea, &str, &mut Window, &mut Context<RepoView>)| {
            let (entity, path) = (entity.clone(), path.to_owned());
            PopupMenuItem::new(label).on_click(move |_, window, cx: &mut App| {
                let _ = entity.update(cx, |view, cx| act(view, area, &path, window, cx));
            })
        };
    let can_stash = view.has_commit() && files.iter().any(|file| view.can_stash(file));
    let stash = named(t!("stash.files.menu").into(), "stash.files.menu_some");
    let ignorable = !several && view.can_ignore(area, path);
    let trackable = !several && view.can_track(area, path);
    let discard = named(t!("discard.file.menu").into(), "discard.some.menu");
    let menu = menu
        .item(item(toggle, |view, area, path, _, cx| {
            view.toggle_files(area, path, cx)
        }))
        .item(
            item(stash, |view, area, path, window, cx| {
                view.ask_stash_files(area, path, window, cx)
            })
            .disabled(!can_stash),
        );
    let (chosen, settled) = (path.to_owned(), files.iter());
    let settled = settled
        .clone()
        .all(|file| file.status != ChangeStatus::Conflicted);
    let export = entry(entity, move |view, window, cx| {
        view.export_files_of(area, &chosen, window, cx)
    });
    let menu = menu.item(export.disabled(!settled));
    let menu = menu.when(trackable, |menu| {
        let label = t!("lfs.track.menu").into_owned();
        menu.item(item(label, |view, _, path, window, cx| {
            view.ask_track(path, window, cx)
        }))
    });
    let menu = match ignorable {
        true => ignoring::submenu(menu, entity, path, window, cx),
        false => menu,
    };
    let menu = menu.when(area == ChangeArea::Unstaged, |menu| {
        menu.item(item(discard, |view, _, path, window, cx| {
            view.discard_files(path, window, cx)
        }))
    });
    (menu, several)
}
