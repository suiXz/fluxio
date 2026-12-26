//! What can be asked about a file from the command palette.

use std::collections::HashSet;
use std::sync::Arc;

use fluxio_core::{ChangeArea, ChangeStatus, DiffSource, FileChange, ReadError, RepositoryReader};
use gpui_kit::{App, ClipboardItem, Context, Window};
use rust_i18n::t;

use super::commands::{Command, RepoCommand};
use super::repo_view::RepoView;
use crate::model::palette_search::Target;
use crate::open_with::{AppKind, containing_folder, current_app, working_file};
use crate::settings::edits_files;

/// Something done with one file, as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAction {
    /// Its history, or its diff while it was never committed.
    Show,
    History,
    Blame,
    /// What is not committed yet.
    Diff,
    Discard,
    CopyPath,
    /// Writes in it here.
    EditHere,
    /// Opens it in this application, the editor.
    Edit(String),
    /// Opens its folder in this application, the terminal.
    Terminal(String),
}

/// The applications files open in, by name; looked for once.
#[derive(Clone, Debug, Default)]
pub struct FileApps {
    pub editor: Option<String>,
    pub terminal: Option<String>,
    /// Fluxio edits them too.
    pub edits_here: bool,
}

impl FileApps {
    pub fn find(cx: &App) -> Self {
        let name = |kind| current_app(kind, cx).map(|app| app.name);
        Self {
            editor: name(AppKind::Editor),
            terminal: name(AppKind::Terminal),
            edits_here: edits_files(cx),
        }
    }
}

/// The files that can be asked for, ready to be searched.
#[derive(Default)]
pub struct FileList {
    pub targets: Vec<Target>,
}

/// What is needed to list the files, away from the window.
pub struct FileReading {
    reader: Arc<dyn RepositoryReader>,
    /// Never given to git.
    new: Vec<String>,
    /// No longer on the disk.
    gone: HashSet<String>,
}

impl FileReading {
    pub fn read(self) -> Result<FileList, ReadError> {
        let mut paths = self.reader.tracked_files()?;
        paths.retain(|path| !self.gone.contains(path));
        paths.extend(self.new);
        Ok(FileList {
            targets: paths.into_iter().map(Target::new).collect(),
        })
    }
}

impl FileAction {
    pub(super) fn name(&self, path: &str, language: &str) -> String {
        match self {
            FileAction::Show => return path.to_owned(),
            FileAction::History => t!("file_menu.history", locale = language),
            FileAction::Blame => t!("file_menu.blame", locale = language),
            FileAction::Diff => t!("palette.file.diff", locale = language),
            FileAction::Discard => t!("discard.file.menu", locale = language),
            FileAction::CopyPath => t!("file_menu.copy_path", locale = language),
            FileAction::EditHere => t!("edit.edit", locale = language),
            FileAction::Edit(app) => t!("file_menu.open_in", locale = language, name = app),
            FileAction::Terminal(app) => {
                t!("file_menu.open_folder_in", locale = language, name = app)
            }
        }
        .into_owned()
    }
}

impl RepoView {
    /// What listing the files takes; the read itself is for the background.
    pub fn file_reading(&self) -> FileReading {
        let unstaged = self.working.files(ChangeArea::Unstaged);
        let paths = |status| {
            let files = unstaged.iter().filter(move |f| f.status == status);
            files.map(|f| f.path.clone())
        };
        FileReading {
            reader: self.reader.clone(),
            new: paths(ChangeStatus::Added)
                .filter(|path| !self.is_submodule(path))
                .collect(),
            gone: paths(ChangeStatus::Deleted).collect(),
        }
    }

    /// The uncommitted change of a file, the unstaged one first.
    fn file_change(&self, path: &str) -> Option<(ChangeArea, &FileChange)> {
        let areas = [ChangeArea::Unstaged, ChangeArea::Staged].into_iter();
        let mut changes =
            areas.flat_map(|area| self.working.files(area).iter().map(move |f| (area, f)));
        changes.find(|(_, change)| change.path == path)
    }

    pub fn file_command(&self, path: &str, action: FileAction) -> Command {
        let changed = action == FileAction::Show && self.file_change(path).is_some();
        Command {
            note: changed.then(|| t!("palette.file.modified").into_owned()),
            ..self.command(RepoCommand::File(path.to_owned(), action))
        }
    }

    /// The commands of a file, in the order of its menu.
    pub fn file_commands(&self, path: &str, apps: &FileApps) -> Vec<Command> {
        let mut actions = vec![FileAction::History, FileAction::Blame];
        if let Some((area, change)) = self.file_change(path) {
            actions.push(FileAction::Diff);
            if area == ChangeArea::Unstaged && change.status != ChangeStatus::Conflicted {
                actions.push(FileAction::Discard);
            }
        }
        actions.push(FileAction::CopyPath);
        if apps.edits_here && self.is_editable(path) {
            actions.push(FileAction::EditHere);
        }
        actions.extend(self.edit_action(path, apps));
        actions.extend(apps.terminal.clone().map(FileAction::Terminal));
        let actions = actions.into_iter();
        actions.map(|a| self.file_command(path, a)).collect()
    }

    /// Opening the file in the editor, when there is one and the file is still there.
    pub fn edit_action(&self, path: &str, apps: &FileApps) -> Option<FileAction> {
        let editor = apps.editor.clone()?;
        working_file(self.path(), path).map(|_| FileAction::Edit(editor))
    }

    /// Whether a commit has this file.
    pub fn is_committed(&self, path: &str) -> bool {
        self.working_file_origin(path).is_some()
    }

    pub(super) fn file_reason(&self, path: &str, action: &FileAction) -> Option<String> {
        match action {
            FileAction::History | FileAction::Blame if !self.is_committed(path) => {
                Some(t!("palette.why.never_committed").into_owned())
            }
            FileAction::Diff if self.file_change(path).is_none() => {
                Some(t!("palette.why.no_change").into_owned())
            }
            FileAction::Show | FileAction::History | FileAction::Blame | FileAction::Diff => {
                self.plan_reason()
            }
            FileAction::Discard => {
                let change = self.file_change(path);
                let none = change.is_none_or(|(area, _)| area == ChangeArea::Staged);
                none.then(|| t!("palette.why.nothing_to_discard").into_owned())
            }
            _ => None,
        }
    }

    pub(super) fn run_file_action(
        &mut self,
        path: &str,
        action: &FileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            FileAction::Show if !self.is_committed(path) => self.show_change(path, window, cx),
            // From HEAD, whatever commit is selected.
            FileAction::Show | FileAction::History => {
                if let Some((head, name)) = self.working_file_origin(path)
                    && self.free_graph(cx)
                {
                    self.open_history_from(head, name, cx);
                }
            }
            FileAction::Blame => {
                if let Some((head, name)) = self.working_file_origin(path)
                    && self.free_graph(cx)
                {
                    self.open_blame_from(head, name, 0, window, cx);
                }
            }
            FileAction::Diff => self.show_change(path, window, cx),
            FileAction::Discard => self.ask_discard(Some(path), window, cx),
            FileAction::CopyPath => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.to_owned()));
            }
            FileAction::EditHere => self.edit_file(path, window, cx),
            FileAction::Edit(_) => {
                let editor = current_app(AppKind::Editor, cx);
                if let Some((editor, file)) = editor.zip(working_file(self.path(), path)) {
                    editor.open(&file, cx);
                }
            }
            FileAction::Terminal(_) => {
                if let Some(terminal) = current_app(AppKind::Terminal, cx) {
                    terminal.open(&containing_folder(self.path(), path), cx);
                }
            }
        }
    }

    /// Whether something in the file is not committed yet.
    pub(super) fn is_changed(&self, path: &str) -> bool {
        self.file_change(path).is_some()
    }

    /// What the diff of a file with changes shows: the side already open, if it is.
    pub(super) fn change_source(&self, path: &str) -> Option<DiffSource> {
        let open = self.center.diff().filter(|diff| diff.path() == path);
        let source = open
            .filter(|diff| diff.is_working())
            .and_then(|d| d.source());
        source.or_else(|| Some(DiffSource::Working(self.file_change(path)?.0)))
    }

    /// Shows what is not committed yet in a file, next to the other ones.
    pub(super) fn show_change(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((area, change)) = self.file_change(path) else {
            return;
        };
        let conflict = change.status == ChangeStatus::Conflicted;
        if !self.free_graph(cx) {
            return;
        }
        self.select_working(cx);
        match conflict {
            true => self.open_conflict(path.to_owned(), window, cx),
            false => self.show_diff(path.to_owned(), DiffSource::Working(area), window, cx),
        }
    }
}
