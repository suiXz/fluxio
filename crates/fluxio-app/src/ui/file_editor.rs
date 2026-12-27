//! A file of the working folder being edited, in place of its diff.

use std::ops::Range;
use std::time::Duration;

use fluxio_core::FileContent;
use fluxio_git::edit_file::{EditedFile, NotEditable, changed_lines, replace_file, text_diff};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    Editor, EditorState, GutterDecoration, GutterDecorationCollection, InputEditsEvent, Rope,
    RopeExt, TabSize,
};
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, SharedString, Subscription, Task, TestSupportExt,
    Window, div, prelude::*,
};
use rust_i18n::t;

use super::actions::{FILE_EDITOR, SaveFile};
use super::branch_actions::{Look, Prompt, button as card_button, buttons, title};
use super::diff_view::{BUTTON_HEIGHT, BUTTON_TEXT, HEADER_HEIGHT, button, header_sign};
use super::highlight::language_for;
use super::repo_view::RepoView;
use super::shortcuts::written;
use super::signs::Sign;
use super::switch::switch;
use super::theme::{code_font, skin};
use super::zoomed;
use crate::model::format::size_text;
use crate::model::indentation::indentation_of;
use crate::open_with::{AppKind, current_app, working_file};
use crate::settings::edits_files;

/// Longer texts have no syntax colors: each key typed would take too long.
const MAX_COLORED_BYTES: usize = 1_000_000;
/// The marks of the margin wait for the user to stop typing.
const MARKS_DELAY: Duration = Duration::from_millis(150);

/// What is left to do once the open file may be left.
pub(super) type Then = Box<dyn FnOnce(&mut RepoView, &mut Window, &mut Context<RepoView>)>;

/// The file being edited; its editor is made at the first render after reading it.
pub(super) struct OpenEdit {
    pub path: String,
    /// The editor is on screen, not the diff of the file.
    pub shown: bool,
    file: Option<Result<EditedFile, NotEditable>>,
    /// The file on disk as the user knows it; `None` when it is not there.
    disk: Option<Vec<u8>>,
    /// The file on disk once it was changed by something else, while the user was writing.
    elsewhere: Option<Result<(Vec<u8>, EditedFile), NotEditable>>,
    typing: Option<Typing>,
    /// Raised by each save: what was read before it is out of date.
    saves: usize,
    _load: Option<Task<()>>,
    _check: Option<Task<()>>,
}

struct Typing {
    editor: Entity<EditorState>,
    /// The text of the file on disk.
    saved: Rope,
    is_unsaved: bool,
    marks: GutterDecorationCollection,
    _edits: Subscription,
    _marking: Option<Task<()>>,
}

/// Asks what to do of a text that is not saved.
pub struct UnsavedPrompt {
    path: String,
    then: Option<Then>,
}

impl RepoView {
    /// The file being edited, on screen or behind its diff.
    pub fn edited_path(&self) -> Option<&str> {
        self.center.edit().map(|edit| edit.path.as_str())
    }

    pub fn edited_text(&self, cx: &App) -> Option<String> {
        let typing = self.center.edit()?.typing.as_ref()?;
        Some(typing.editor.read(cx).value().to_string())
    }

    /// Whether the user wrote something that is not on the disk.
    pub fn edit_unsaved(&self) -> bool {
        let typing = self.center.edit().and_then(|edit| edit.typing.as_ref());
        typing.is_some_and(|typing| typing.is_unsaved)
    }

    /// Bytes of the text marked in the margin, as added or changed.
    pub fn edit_marks(&self, cx: &App) -> Vec<Range<usize>> {
        let typing = self.center.edit().and_then(|edit| edit.typing.as_ref());
        typing.map_or_else(Vec::new, |typing| typing.marks.get_ranges(cx))
    }

    /// The file changed on the disk while the user was writing.
    pub fn edit_changed_elsewhere(&self) -> bool {
        self.center.edit().is_some_and(|e| e.elsewhere.is_some())
    }

    /// Whether the file can be written here, and the user wants to.
    pub fn may_edit(&self, path: &str, cx: &App) -> bool {
        edits_files(cx) && self.is_editable(path)
    }

    /// Whether the file is there, and not in conflict: another editor is made for those.
    pub(super) fn is_editable(&self, path: &str) -> bool {
        !self.is_submodule(path)
            && !self.conflicted_paths().iter().any(|p| p == path)
            && working_file(self.path(), path).is_some()
    }

    /// Whether the open file may be left; else the user is asked, and `then` goes on.
    pub(super) fn may_leave_edit(&mut self, then: Option<Then>, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.center.edit().filter(|_| self.edit_unsaved()) else {
            return true;
        };
        let path = edit.path.clone();
        self.prompt = Some(Prompt::Unsaved(UnsavedPrompt { path, then }));
        cx.notify();
        false
    }

    /// Leaves the file once the user has chosen; a save that fails keeps it.
    pub fn answer_unsaved(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Prompt::Unsaved(prompt)) = self.prompt.take() else {
            return;
        };
        cx.notify();
        if save && !self.save_edit(cx) {
            if let Some(edit) = self.center.edit_mut() {
                edit.shown = true;
            }
            self.refocus = true;
            return;
        }
        self.close_file(cx);
        if let Some(then) = prompt.then {
            then(self, window, cx);
        }
    }

    /// Edits a file, whether it has changes or not.
    pub fn edit_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit(path, cx) {
            return;
        }
        if self.edited_path() != Some(path) && !self.shows_working_diff(path) {
            let again = path.to_owned();
            let then: Then = Box::new(move |view, window, cx| view.edit_file(&again, window, cx));
            if !self.may_leave_file(Some(then), cx) {
                return;
            }
            self.close_file(cx);
            if self.is_changed(path) {
                self.show_change(path, window, cx);
            }
        }
        self.open_edit(path.to_owned(), cx);
    }

    /// Shows the editor of the open file, or its diff; the text typed stays.
    fn show_editor(&mut self, shown: bool, cx: &mut Context<Self>) {
        let diff = self.center.diff().map(|diff| diff.path().to_owned());
        let Some(path) = self.edited_path().map(str::to_owned).or(diff) else {
            return;
        };
        if shown {
            return self.open_edit(path, cx);
        }
        if let Some(source) = self.change_source(&path) {
            self.replace_diff(path, Some(source), cx);
        }
    }

    fn open_edit(&mut self, path: String, cx: &mut Context<Self>) {
        self.refocus = true;
        self.code_selection.clear();
        self.line_selection.clear();
        cx.notify();
        if let Some(edit) = self.center.edit_mut().filter(|edit| edit.path == path) {
            edit.shown = true;
            return;
        }
        let file = self.path().join(&path);
        let task = cx.background_spawn(async move { EditedFile::read(&file) });
        let load = cx.spawn(async move |this, cx| {
            let read = task.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(edit) = view.center.edit_mut() {
                    edit.take(read);
                    cx.notify();
                }
            });
        });
        self.center.show_edit(OpenEdit {
            path,
            shown: true,
            file: None,
            disk: None,
            elsewhere: None,
            typing: None,
            saves: 0,
            _load: Some(load),
            _check: None,
        });
    }

    /// Makes the editor once the file is read: it needs the window.
    fn make_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let may_focus = self.prompt.is_none() && !self.is_asking();
        let Some(edit) = self.center.edit_mut() else {
            return;
        };
        let (None, Some(Ok(file))) = (&edit.typing, &edit.file) else {
            return;
        };
        let text = file.text.clone();
        let is_colored = text.len() <= MAX_COLORED_BYTES;
        let language = language_for(&edit.path).filter(|_| is_colored);
        let indentation = indentation_of(&text);
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language.unwrap_or("text"))
                .replaceable(false)
                .soft_wrap(false)
                .tab_size(TabSize {
                    tab_size: indentation.width,
                    hard_tabs: indentation.with_tabs,
                });
            state.set_value(text, window, cx);
            state
        });
        let marks = editor.update(cx, |state, cx| {
            state.create_gutter_decorations_collection(vec![], cx)
        });
        let edits = cx.subscribe(&editor, |view, _, _: &InputEditsEvent, cx| {
            view.on_file_edited(cx)
        });
        if may_focus {
            editor.update(cx, |state, cx| state.focus(window, cx));
        }
        edit.typing = Some(Typing {
            saved: editor.read(cx).text().clone(),
            editor,
            is_unsaved: false,
            marks,
            _edits: edits,
            _marking: None,
        });
        self.mark_changes(cx);
    }

    fn on_file_edited(&mut self, cx: &mut Context<Self>) {
        let edit = self.center.edit_mut();
        let Some(typing) = edit.and_then(|edit| edit.typing.as_mut()) else {
            return;
        };
        typing.is_unsaved = *typing.editor.read(cx).text() != typing.saved;
        self.mark_changes(cx);
        cx.notify();
    }

    /// Marks in the margin the lines added or changed since the last commit.
    fn mark_changes(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.center.edit() else {
            return;
        };
        let Some((head, name)) = self.working_file_origin(&edit.path) else {
            return;
        };
        let Some(typing) = &edit.typing else {
            return;
        };
        let text = typing.editor.read(cx).text().clone();
        let reader = self.reader.clone();
        let (added, changed) = (cx.theme().success, cx.theme().warning);
        let timer = cx.background_executor().timer(MARKS_DELAY);
        let task = cx.background_spawn(async move {
            timer.await;
            let Ok(FileContent::Text(old)) = reader.file_content(&head, &name) else {
                return Vec::new();
            };
            let new = text.to_string();
            let new: Vec<&str> = new.lines().collect();
            let mark = |rows: &Range<usize>| {
                text.line_start_offset(rows.start)..text.line_end_offset(rows.end - 1)
            };
            let changes = changed_lines(&old, &new).into_iter();
            changes
                .filter(|change| !change.new.is_empty())
                .map(|change| {
                    let color = if change.old.is_empty() {
                        added
                    } else {
                        changed
                    };
                    GutterDecoration::new(mark(&change.new)).with_color(color)
                })
                .collect()
        });
        let marking = cx.spawn(async move |this, cx| {
            let marks = task.await;
            let _ = this.update(cx, |view, cx| {
                let edit = view.center.edit();
                if let Some(typing) = edit.and_then(|edit| edit.typing.as_ref()) {
                    typing.marks.set(marks, cx);
                }
            });
        });
        let edit = self.center.edit_mut();
        if let Some(typing) = edit.and_then(|edit| edit.typing.as_mut()) {
            typing._marking = Some(marking);
        }
    }

    /// Writes the text; `false` when the file could not be, or has to be looked at first.
    pub fn save_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let root = self.path().to_path_buf();
        let Some(edit) = self.center.edit_mut() else {
            return true;
        };
        let (Some(typing), Some(Ok(format))) = (edit.typing.as_mut(), edit.file.as_ref()) else {
            return true;
        };
        if !typing.is_unsaved && edit.elsewhere.is_none() {
            return true;
        }
        let file = root.join(&edit.path);
        let now = EditedFile::read(&file);
        if is_changed(&now, edit.disk.as_deref()) {
            edit.elsewhere = Some(now);
            cx.notify();
            return false;
        }
        let text = typing.editor.read(cx).text().clone();
        let bytes = format.encode(&text.to_string());
        if let Err(err) = replace_file(&file, &bytes) {
            let title = t!("edit.save_failed", path = edit.path).into_owned();
            self.show_failure(title, err.to_string(), cx);
            return false;
        }
        edit.disk = Some(bytes);
        edit.elsewhere = None;
        edit.saves += 1;
        typing.saved = text;
        typing.is_unsaved = false;
        self.files_changed(cx);
        cx.notify();
        true
    }

    /// Reads the file again: something else may have changed it.
    pub(super) fn recheck_edit(&mut self, cx: &mut Context<Self>) {
        let root = self.path().to_path_buf();
        let Some(edit) = self.center.edit().filter(|edit| edit.file.is_some()) else {
            return;
        };
        let (file, saves) = (root.join(&edit.path), edit.saves);
        let path = edit.path.clone();
        let task = cx.background_spawn(async move { EditedFile::read(&file) });
        let check = cx.spawn(async move |this, cx| {
            let now = task.await;
            let _ = this.update(cx, |view, cx| {
                let edit = view.center.edit();
                if edit.is_some_and(|edit| edit.path == path && edit.saves == saves) {
                    view.follow_edited(now, cx);
                }
            });
        });
        if let Some(edit) = self.center.edit_mut() {
            edit._check = Some(check);
        }
    }

    /// Takes the file as it is on the disk now, unless the user would lose what they wrote.
    fn follow_edited(
        &mut self,
        now: Result<(Vec<u8>, EditedFile), NotEditable>,
        cx: &mut Context<Self>,
    ) {
        let is_unsaved = self.edit_unsaved();
        let Some(edit) = self.center.edit_mut() else {
            return;
        };
        let changed = is_changed(&now, edit.disk.as_deref());
        if changed && !is_unsaved {
            edit.take(now);
        } else {
            edit.elsewhere = changed.then_some(now);
        }
        if self.center.diff().is_some_and(|diff| diff.is_unsaved()) {
            self.load_diff(cx);
        }
        cx.notify();
    }

    /// Drops what the user wrote, for the file as it is on the disk.
    pub fn take_from_disk(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.center.edit_mut() else {
            return;
        };
        let Some(now) = edit.elsewhere.take() else {
            return;
        };
        if now == Err(NotEditable::Missing) {
            return self.close_file(cx);
        }
        edit.take(now);
        self.show_editor(true, cx);
    }

    /// Keeps what the user wrote: the next save replaces the file as it is on the disk now.
    pub fn keep_mine(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.center.edit_mut() else {
            return;
        };
        let Some(now) = edit.elsewhere.take() else {
            return;
        };
        edit.disk = match now {
            Ok((bytes, _)) => Some(bytes),
            Err(NotEditable::Missing) => None,
            // Not a text any more: only the one of the disk can be taken.
            Err(why) => {
                edit.elsewhere = Some(Err(why));
                return;
            }
        };
        if let Some(typing) = &mut edit.typing {
            typing.is_unsaved = true;
        }
        self.show_editor(true, cx);
    }

    /// Shows what the user wrote against the file as it is on the disk now.
    pub fn compare_with_disk(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.edited_path().map(str::to_owned) {
            self.replace_diff(path, None, cx);
        }
    }

    /// The two texts compared by `compare_with_disk`: the disk, then the user.
    pub(super) fn unsaved_texts(&self, cx: &App) -> Option<(String, String)> {
        let edit = self.center.edit()?;
        let mine = edit.typing.as_ref()?.editor.read(cx).value().to_string();
        let disk = match &edit.elsewhere {
            Some(Ok((_, file))) => file.text.clone(),
            Some(Err(_)) => String::new(),
            None => edit.typing.as_ref()?.saved.to_string(),
        };
        Some((disk, mine))
    }

    /// Gives the keyboard to the editor, if it is on screen and made.
    pub(super) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let edit = self.center.edit().filter(|edit| edit.shown);
        let Some(typing) = edit.and_then(|edit| edit.typing.as_ref()) else {
            return false;
        };
        typing
            .editor
            .update(cx, |state, cx| state.focus(window, cx));
        true
    }

    fn find_in_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_editor(window, cx);
        let edit = self.center.edit();
        if let Some(typing) = edit.and_then(|edit| edit.typing.as_ref()) {
            typing
                .editor
                .update(cx, |state, cx| state.open_search(false, cx));
        }
    }
}

impl OpenEdit {
    /// Takes the file as it was just read, in place of any text.
    fn take(&mut self, read: Result<(Vec<u8>, EditedFile), NotEditable>) {
        self.typing = None;
        self.elsewhere = None;
        self.disk = None;
        self.file = Some(read.map(|(bytes, file)| {
            self.disk = Some(bytes);
            file
        }));
    }
}

/// Whether the file read is not the one known; `known` is `None` when it was not there.
fn is_changed(now: &Result<(Vec<u8>, EditedFile), NotEditable>, known: Option<&[u8]>) -> bool {
    match now {
        Ok((bytes, _)) => Some(bytes.as_slice()) != known,
        Err(NotEditable::Missing) => known.is_some(),
        Err(_) => true,
    }
}

/// The diff of what is not saved yet.
pub(super) fn unsaved_diff(path: &str, (disk, mine): &(String, String)) -> fluxio_core::FileDiff {
    text_diff(path, disk, mine)
}

/// « Diff » and « Edit », for a file that can be shown both ways.
pub(super) fn edit_switch(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let edited = view.center.edit();
    let is_shown = edited.is_some_and(|edit| edit.shown);
    let path = match edited {
        Some(edit) => edit.path.as_str(),
        None => view.center.diff().filter(|d| d.is_working())?.path(),
    };
    if edited.is_none() && !view.may_edit(path, cx) {
        return None;
    }
    if is_shown && !view.is_changed(path) {
        return None;
    }
    let options = [
        ("file-diff", false, t!("edit.diff").into()),
        ("file-edit", true, t!("edit.edit").into()),
    ];
    Some(switch(options, is_shown, RepoView::show_editor, cx).into_any_element())
}

/// The path of the open file, and whether what was typed is saved.
pub(super) fn file_name(view: &RepoView, path: &str, cx: &App) -> impl IntoElement + use<> {
    let edit = view.center.edit().filter(|edit| edit.path == path);
    let is_unsaved = edit.is_some() && view.edit_unsaved();
    let is_saved = edit.is_some_and(|edit| edit.saves > 0) && !is_unsaved;
    let (muted, primary) = (cx.theme().muted_foreground, cx.theme().primary);
    let state = |id: &'static str, text: std::borrow::Cow<'static, str>| {
        div()
            .id(id)
            .test_support()
            .aria_label(text.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap(zoomed(6.))
            .font_family(cx.theme().font_family.clone())
            .text_xs()
            .text_color(muted)
            .child(text.into_owned())
    };
    let name = SharedString::from(path.to_owned());
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(div().min_w_0().truncate().text_ellipsis_start().child(name))
        .when(is_unsaved, |row| {
            let dot = div().size(zoomed(8.)).rounded_full().bg(primary);
            row.child(dot.flex_none())
                .child(state("edit-unsaved", t!("edit.unsaved")))
        })
        .when(is_saved, |row| {
            let check = Sign::Check;
            row.child(div().flex_none().text_color(muted).child(check))
                .child(state("edit-saved", t!("edit.saved")))
        })
}

/// A line under the header, for what the user has to know; its buttons come after.
fn note(
    id: &'static str,
    text: String,
    color: Hsla,
    cx: &App,
) -> impl IntoElement + ParentElement + FluentBuilder + use<> {
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .flex_none()
        .mx(zoomed(10.))
        .mb(zoomed(6.))
        .py(zoomed(8.))
        .pl(zoomed(14.))
        .pr(zoomed(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(color.opacity(0.18))
        .font_family(cx.theme().font_family.clone())
        .child(div().flex_1().min_w(zoomed(220.)).child(text))
}

/// Says that the diff leaves out what was typed, until it is saved.
pub(super) fn unsaved_bar(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let edit = view.center.edit().filter(|_| view.edit_unsaved())?;
    let is_left_out = view.center.diff().is_some_and(|diff| !diff.is_unsaved());
    if !is_left_out || edit.elsewhere.is_some() {
        return None;
    }
    let bar = note(
        "edit-left-out",
        t!("edit.left_out").into_owned(),
        cx.theme().primary,
        cx,
    );
    let save = button("edit-save", t!("edit.save"), cx, |view, _, cx| {
        view.save_edit(cx);
    });
    Some(bar.child(save).into_any_element())
}

/// Says that the file has changed on the disk, and what can be done.
pub(super) fn changed_bar(view: &RepoView, cx: &mut Context<RepoView>) -> Option<AnyElement> {
    let edit = view.center.edit()?;
    let elsewhere = edit.elsewhere.as_ref()?;
    let is_text = elsewhere.is_ok();
    let is_gone = *elsewhere == Err(NotEditable::Missing);
    let text = match elsewhere {
        Ok(_) => t!("edit.elsewhere.changed"),
        Err(NotEditable::Missing) => t!("edit.elsewhere.gone"),
        Err(_) => t!("edit.elsewhere.not_text"),
    }
    .into_owned();
    let take = match is_gone {
        true => t!("edit.elsewhere.close"),
        false => t!("edit.elsewhere.take"),
    };
    let bar = note("edit-elsewhere", text, cx.theme().warning, cx);
    let bar = bar
        .when(is_text, |bar| {
            let compare = t!("edit.elsewhere.compare");
            bar.child(button("edit-compare", compare, cx, |view, _, cx| {
                view.compare_with_disk(cx)
            }))
        })
        .child(button("edit-take", take, cx, |view, _, cx| {
            view.take_from_disk(cx)
        }))
        .when(is_text || is_gone, |bar| {
            let keep = t!("edit.elsewhere.keep");
            bar.child(button("edit-keep", keep, cx, |view, _, cx| {
                view.keep_mine(cx)
            }))
        });
    Some(bar.into_any_element())
}

pub(super) fn render(
    view: &mut RepoView,
    window: &mut Window,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    view.make_editor(window, cx);
    let Some(edit) = view.center.edit() else {
        return div().into_any_element();
    };
    let is_text = edit.typing.is_some();
    let with_keys = |text: std::borrow::Cow<'static, str>, keys: &str, cx: &App| {
        format!("{text}  {}", written(keys, cx))
    };
    let header = div()
        .h(zoomed(HEADER_HEIGHT))
        .flex_none()
        .px(zoomed(12.))
        .flex()
        .items_center()
        .gap_2()
        .child(file_name(view, &edit.path, cx))
        .children(edit_switch(view, cx))
        .when(is_text, |header| {
            let save = with_keys(t!("edit.save"), "secondary-s", cx);
            let find = with_keys(t!("edit.find"), "secondary-f", cx);
            header
                .child(save_button(save, view.edit_unsaved(), cx))
                .child(button("edit-find", find, cx, |view, window, cx| {
                    view.find_in_file(window, cx)
                }))
        })
        .child(header_sign(
            "edit-close",
            Sign::Close,
            t!("branch.close"),
            cx,
            |view, _, cx| {
                view.leave_file(cx);
            },
        ));
    let body = match (&edit.file, &edit.typing) {
        (Some(Err(why)), _) => refusal(*why, &edit.path, view, cx),
        (_, Some(typing)) => Editor::new(&typing.editor)
            .appearance(false)
            .h_full()
            .into_any_element(),
        _ => div()
            .p_4()
            .text_color(cx.theme().muted_foreground)
            .child(t!("status.loading"))
            .into_any_element(),
    };
    div()
        .id("file-editor")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&view.diff_focus)
        .key_context(FILE_EDITOR)
        .on_action(cx.listener(|view, _: &SaveFile, _, cx| {
            view.save_edit(cx);
        }))
        .font_family(code_font(cx))
        .text_sm()
        .child(header)
        .children(changed_bar(view, cx))
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

/// Stands out while there is something to save, then goes quiet.
fn save_button(
    text: String,
    is_unsaved: bool,
    cx: &mut Context<RepoView>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (fill, ink) = match is_unsaved {
        true => (theme.primary, theme.primary_foreground),
        false => (theme.muted, theme.muted_foreground),
    };
    div()
        .id("edit-save")
        .test_support()
        .flex_none()
        .h(zoomed(BUTTON_HEIGHT))
        .px(zoomed(10.))
        .flex()
        .items_center()
        .rounded(zoomed(skin(cx).button_radius))
        .bg(fill)
        .text_color(ink)
        .text_size(zoomed(BUTTON_TEXT))
        .when(is_unsaved, |button| {
            button
                .cursor_pointer()
                .hover(move |button| button.bg(fill.opacity(0.85)))
        })
        .on_click(cx.listener(|view, _, _, cx| {
            view.save_edit(cx);
            // The click took the keyboard: the user goes on writing.
            view.refocus = true;
            cx.notify();
        }))
        .child(text)
}

/// Why the file is not edited here, and the application that may open it.
fn refusal(
    why: NotEditable,
    path: &str,
    view: &RepoView,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let text = match why {
        NotEditable::TooLarge(size) => t!("edit.refused.too_large", size = size_text(size)),
        NotEditable::Binary => t!("edit.refused.binary"),
        NotEditable::OtherEncoding => t!("edit.refused.encoding"),
        NotEditable::Link => t!("edit.refused.link"),
        NotEditable::Missing => t!("edit.refused.missing"),
        NotEditable::Unreadable => t!("edit.refused.unreadable"),
    }
    .into_owned();
    let file = working_file(view.path(), path);
    let editor = current_app(AppKind::Editor, cx).zip(file);
    div()
        .p_4()
        .flex()
        .flex_col()
        .items_start()
        .gap_3()
        .child(
            div()
                .id("edit-refused")
                .test_support()
                .aria_label(text.clone())
                .text_color(cx.theme().muted_foreground)
                .child(text),
        )
        .children(editor.map(|(editor, file)| {
            let name = t!("file_menu.open_in", name = editor.name);
            button("edit-open-in", name, cx, move |_, _, cx| {
                editor.open(&file, cx);
            })
        }))
        .into_any_element()
}

pub(super) fn unsaved_card<E: ParentElement>(
    prompt: &UnsavedPrompt,
    card: E,
    cx: &Context<RepoView>,
) -> E {
    let text = t!("edit.leave.text").into_owned();
    card.child(title(
        t!("edit.leave.title", path = prompt.path).into_owned(),
    ))
    .child(
        div()
            .id("prompt-text")
            .test_support()
            .aria_label(text.clone())
            .child(text),
    )
    .child(buttons([
        card_button(
            "prompt-cancel",
            t!("branch.cancel"),
            Look::Plain,
            cx,
            |view: &mut RepoView, _, cx| view.close_prompt(cx),
        ),
        card_button(
            "prompt-other",
            t!("edit.leave.drop"),
            Look::Plain,
            cx,
            |view, window, cx| view.answer_unsaved(false, window, cx),
        ),
        card_button(
            "prompt-confirm",
            t!("edit.leave.save"),
            Look::Main,
            cx,
            |view, window, cx| view.answer_unsaved(true, window, cx),
        ),
    ]))
}
