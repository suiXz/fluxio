//! Writing commits, files or what is not committed yet in a patch.

use fluxio_core::{ChangeArea, ChangeStatus, Commit, CommitId, DiffSource, FileChange, GitRef};
use fluxio_git::actions::GitAction;
use fluxio_git::patch::{PatchOf, PatchTo};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, PathPromptOptions, SharedString, Task,
    TestSupportExt, WeakEntity, Window, div, prelude::*,
};
use rust_i18n::t;

use super::branch_actions::{Look, Prompt, button, buttons, title};
use super::detail_panel::{status_color, status_mark};
use super::file_versions::refused;
use super::form;
use super::repo_view::RepoView;
use super::switch::switch;
use super::working::files_label;
use super::zoomed;

/// Asks where a patch goes, and what it holds when there is a choice.
pub struct ExportPrompt {
    title: String,
    /// Name offered for the file.
    name: String,
    choices: Vec<Choice>,
    chosen: usize,
    /// Commits only: one file for each.
    apart: bool,
    _reading: Option<Task<()>>,
}

struct Choice {
    label: SharedString,
    what: PatchOf,
    /// What it holds; nothing until it is read.
    rows: Option<Vec<Row>>,
}

#[derive(Clone)]
enum Row {
    Commit { title: String, sha: String },
    File(FileChange),
}

impl ExportPrompt {
    fn new(title: String, name: String, choices: Vec<Choice>) -> Self {
        Self {
            title,
            name: format!("{}.patch", file_name(&name)),
            choices,
            chosen: 0,
            apart: false,
            _reading: None,
        }
    }

    fn choice(&self) -> &Choice {
        &self.choices[self.chosen]
    }

    fn commits(&self) -> usize {
        match &self.choice().what {
            PatchOf::Commits(commits) => commits.len(),
            _ => 0,
        }
    }

    fn is_ready(&self) -> bool {
        let rows = self.choice().rows.as_ref();
        rows.is_some_and(|rows| !rows.is_empty())
    }
}

/// A name every system takes, from the title of a commit or the path of a file.
fn file_name(text: &str) -> String {
    let words = text
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
        .map(|word| word.trim_matches('.'))
        .filter(|word| !word.is_empty());
    let name: String = words
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(60)
        .collect();
    match name.is_empty() {
        true => "changes".to_owned(),
        false => name,
    }
}

fn files(changes: &[FileChange]) -> Option<Vec<Row>> {
    Some(changes.iter().cloned().map(Row::File).collect())
}

/// Both names of the renamed ones: git would see a new file otherwise.
fn paths(changes: &[FileChange]) -> Vec<String> {
    let names = changes
        .iter()
        .flat_map(|change| [Some(&change.path), change.old_path.as_ref()]);
    names.flatten().cloned().collect()
}

impl RepoView {
    fn show_export(&mut self, prompt: ExportPrompt, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::Export(prompt));
        self.prompt_focus.focus(window, cx);
        cx.notify();
    }

    /// Asks where to write the selected commits.
    pub(super) fn export_commits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // They are applied from the oldest.
        let commits: Vec<Commit> = self.chosen_commits().into_iter().rev().cloned().collect();
        let Some(first) = commits.first() else {
            return;
        };
        let rows = commits.iter().map(|commit| Row::Commit {
            title: commit.summary.clone(),
            sha: commit.id.short().to_owned(),
        });
        let count = commits.len();
        let (title, name) = match count {
            1 => (t!("patch.export.commit"), first.summary.clone()),
            _ => (
                t!("patch.export.commits", count = count),
                format!("{count} commits"),
            ),
        };
        let choice = Choice {
            label: SharedString::default(),
            rows: Some(rows.collect()),
            what: PatchOf::Commits(commits.iter().map(|commit| commit.id.clone()).collect()),
        };
        let prompt = ExportPrompt::new(title.into_owned(), name, vec![choice]);
        self.show_export(prompt, window, cx);
    }

    /// Asks which of the uncommitted changes to write, and where.
    pub fn export_uncommitted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = |area, label: String| Choice {
            label: label.into(),
            rows: files(self.working.files(area)),
            what: PatchOf::Files {
                source: DiffSource::Working(area),
                paths: Vec::new(),
            },
        };
        let staged = area(ChangeArea::Staged, t!("working.staged").into_owned());
        let unstaged = area(ChangeArea::Unstaged, t!("working.unstaged").into_owned());
        let is_empty = |choice: &Choice| choice.rows.as_ref().is_none_or(Vec::is_empty);
        // A file on both sides has the lines of both: they are read together.
        let both = match (is_empty(&staged), is_empty(&unstaged)) {
            (true, _) => unstaged.rows.clone(),
            (_, true) => staged.rows.clone(),
            _ => None,
        };
        let from = self.snapshot().and_then(|s| s.head.target()).cloned();
        let reading = match (&both, from) {
            (None, Some(from)) => Some(self.read_uncommitted(from, cx)),
            _ => None,
        };
        let both = both.or_else(|| match reading {
            Some(_) => None,
            // Before the first commit, every file is new.
            None => Some(
                [&staged, &unstaged]
                    .into_iter()
                    .flat_map(|choice| choice.rows.clone().unwrap_or_default())
                    .collect(),
            ),
        });
        let all = Choice {
            label: t!("patch.export.all").into(),
            what: PatchOf::Uncommitted { paths: Vec::new() },
            rows: both,
        };
        let title = t!("patch.export.uncommitted").into_owned();
        let name = t!("patch.export.uncommitted_name").into_owned();
        let mut prompt = ExportPrompt::new(title, name, vec![all, staged, unstaged]);
        prompt._reading = reading;
        self.show_export(prompt, window, cx);
    }

    fn read_uncommitted(&self, from: CommitId, cx: &mut Context<Self>) -> Task<()> {
        let reader = self.reader.clone();
        let task = cx.background_spawn(async move { reader.compare_with_now(&from, false) });
        cx.spawn(async move |this, cx| {
            let changes = task.await.unwrap_or_default();
            let _ = this.update(cx, |view, cx| {
                if let Some(Prompt::Export(prompt)) = &mut view.prompt {
                    prompt.choices[0].rows = files(&changes);
                    cx.notify();
                }
            });
        })
    }

    /// Asks where to write uncommitted files: the chosen ones when `path` is one of them.
    pub(super) fn export_files_of(
        &mut self,
        area: ChangeArea,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changes: Vec<FileChange> = self.files_from(area, path).into_iter().cloned().collect();
        let prompt = of_files(DiffSource::Working(area), &changes);
        self.show_export(prompt, window, cx);
    }

    /// Asks where to write a file listed for a commit, a stash or a comparison, or the whole of it.
    pub(super) fn export_listed(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(source), Some(all)) = (self.listed_source(), self.listed_changes()) else {
            return;
        };
        let one = all.iter().filter(|change| change.path == path);
        let one: Vec<_> = one.cloned().collect();
        let mut prompt = of_files(source.clone(), &one);
        if all.len() > 1 {
            prompt.choices[0].label = t!("patch.export.file").into();
            prompt.choices.push(Choice {
                label: files_label(all.len()).into(),
                rows: files(all),
                what: PatchOf::Files {
                    source,
                    paths: Vec::new(),
                },
            });
        }
        self.show_export(prompt, window, cx);
    }

    /// Asks where to write the file whose diff is open.
    pub(super) fn export_open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, source)) = self.open_diff_source() else {
            return;
        };
        let (path, source) = (path.to_owned(), source.clone());
        let Some(diff) = self.diff_document().map(|document| &document.diff) else {
            return;
        };
        let known = match &source {
            DiffSource::Working(area) => self.working.files(*area),
            _ => self.listed_changes().unwrap_or_default(),
        };
        let known = known.iter().find(|change| change.path == path).cloned();
        let change = known.unwrap_or_else(|| FileChange {
            path: path.clone(),
            old_path: diff.old_path.clone(),
            status: ChangeStatus::Modified,
            additions: 0,
            deletions: 0,
            is_binary: diff.is_binary,
            is_missing: false,
            lfs: diff.lfs,
        });
        self.show_export(of_files(source, &[change]), window, cx);
    }

    /// Asks where to write the changes of a stash.
    pub(super) fn export_stash(
        &mut self,
        stash: &CommitId,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = Choice {
            label: SharedString::default(),
            rows: None,
            what: PatchOf::Files {
                source: DiffSource::Commit(stash.clone()),
                paths: Vec::new(),
            },
        };
        let (reader, id) = (self.reader.clone(), stash.clone());
        let task = cx.background_spawn(async move { reader.commit_details(&id) });
        let title = t!("patch.export.stash").into_owned();
        let mut prompt = ExportPrompt::new(title, name.to_owned(), vec![choice]);
        prompt._reading = Some(cx.spawn(async move |this, cx| {
            let changes = task.await.map(|details| details.changes);
            let _ = this.update(cx, |view, cx| {
                if let Some(Prompt::Export(prompt)) = &mut view.prompt {
                    prompt.choices[0].rows = files(&changes.unwrap_or_default());
                    cx.notify();
                }
            });
        }));
        self.show_export(prompt, window, cx);
    }

    fn change_export(&mut self, change: impl FnOnce(&mut ExportPrompt), cx: &mut Context<Self>) {
        if let Some(Prompt::Export(prompt)) = &mut self.prompt {
            change(prompt);
            cx.notify();
        }
    }

    /// What the open window exports; nothing while it is not ready.
    fn exported(&self) -> Option<&ExportPrompt> {
        match &self.prompt {
            Some(Prompt::Export(prompt)) if prompt.is_ready() && !self.is_acting() => Some(prompt),
            _ => None,
        }
    }

    /// Asks for a place, then writes the patch there; false when another window is open.
    pub(super) fn save_patch(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.prompt, Some(Prompt::Export(_))) {
            return false;
        }
        let Some(prompt) = self.exported() else {
            return true;
        };
        let (what, apart) = (prompt.choice().what.clone(), prompt.apart);
        let folder = std::env::home_dir().unwrap_or_else(|| self.path().to_path_buf());
        let file = (!apart).then(|| cx.prompt_for_new_path(&folder, Some(&prompt.name)));
        let folder = apart.then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(t!("patch.export.choose").into()),
            })
        });
        cx.spawn(async move |this, cx| {
            let to = match (file, folder) {
                (Some(file), _) => match file.await {
                    Ok(Ok(Some(file))) => PatchTo::File(file),
                    _ => return,
                },
                (None, Some(folder)) => match folder.await {
                    Ok(Ok(Some(folders))) => match folders.into_iter().next() {
                        Some(folder) => PatchTo::Folder(folder),
                        None => return,
                    },
                    _ => return,
                },
                (None, None) => return,
            };
            let _ = this.update(cx, |view, cx| view.export_to(what, to, cx));
        })
        .detach();
        true
    }

    fn copy_patch(&mut self, cx: &mut Context<Self>) {
        if let Some(prompt) = self.exported() {
            let what = prompt.choice().what.clone();
            self.export_to(what, PatchTo::Clipboard, cx);
        }
    }

    fn export_to(&mut self, what: PatchOf, to: PatchTo, cx: &mut Context<Self>) {
        if matches!(self.prompt, Some(Prompt::Export(_))) {
            self.close_prompt(cx);
        }
        self.run_action(GitAction::ExportPatch { what, to }, cx);
    }
}

fn of_files(source: DiffSource, changes: &[FileChange]) -> ExportPrompt {
    let (title, name) = match changes {
        [one] => (
            t!("patch.export.of_file"),
            one.path.rsplit('/').next().unwrap_or_default().to_owned(),
        ),
        _ => {
            let files = files_label(changes.len());
            (t!("patch.export.of_files", files = files), files)
        }
    };
    let choice = Choice {
        label: SharedString::default(),
        rows: files(changes),
        what: PatchOf::Files {
            source,
            paths: paths(changes),
        },
    };
    ExportPrompt::new(title.into_owned(), name, vec![choice])
}

/// The entry for the selected commits; `merge` tells that one of them is a merge.
pub(super) fn commit_export(view: &WeakEntity<RepoView>, merge: bool) -> PopupMenuItem {
    match merge {
        true => refused(
            t!("patch.export.menu").into_owned(),
            t!("patch.export.merge").into_owned(),
        ),
        false => entry(view, |view, window, cx| view.export_commits(window, cx)),
    }
}

/// The entry of the menu of a stash.
pub(super) fn stash_export(stash: &GitRef, view: &WeakEntity<RepoView>) -> PopupMenuItem {
    let (id, name) = (stash.target.clone(), stash.name.clone());
    entry(view, move |view, window, cx| {
        view.export_stash(&id, &name, window, cx)
    })
}

/// The entry of a menu that opens the window with `ask`.
pub(super) fn entry(
    view: &WeakEntity<RepoView>,
    ask: impl Fn(&mut RepoView, &mut Window, &mut Context<RepoView>) + 'static,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(t!("patch.export.menu")).on_click(move |_, window, cx: &mut App| {
        let _ = view.update(cx, |view, cx| ask(view, window, cx));
    })
}

/// The window: what the patch holds, then where it goes.
pub(super) fn export_card(
    view: &RepoView,
    prompt: &ExportPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let commits = prompt.commits();
    let note = match commits {
        0 => t!("patch.export.note"),
        1 => t!("patch.export.note_commit"),
        _ => t!("patch.export.note_commits"),
    };
    let rows: Option<Vec<_>> = prompt.choice().rows.as_ref().map(|rows| {
        let rows = rows.iter().enumerate();
        rows.map(|(i, row)| render_row(i, row, cx)).collect()
    });
    let is_empty = rows.as_ref().is_some_and(Vec::is_empty);
    let look = |look| match view.exported() {
        Some(_) => look,
        None => Look::Off,
    };
    const IDS: [&str; 3] = ["export-first", "export-second", "export-third"];
    let choices = prompt.choices.iter().enumerate();
    let choices: Vec<_> = choices
        .map(|(i, choice)| (IDS[i], i, choice.label.clone()))
        .collect();
    let choices = (choices.len() > 1).then(|| {
        let choose = |view: &mut RepoView, chosen, cx: &mut Context<RepoView>| {
            view.change_export(|prompt| prompt.chosen = chosen, cx)
        };
        div()
            .flex()
            .child(switch(choices, prompt.chosen, choose, cx))
    });
    let single = t!("patch.export.single").into_owned();
    let single = (commits > 1).then(|| {
        div()
            .id("export-single")
            .test_support()
            .aria_label(form::marked(&single, !prompt.apart))
            .child(
                Checkbox::new(("export-single-box", 0usize))
                    .label(single)
                    .checked(!prompt.apart)
                    .on_click(cx.listener(|view, single: &bool, _, cx| {
                        view.change_export(|prompt| prompt.apart = !single, cx)
                    })),
            )
    });
    let copy = (!prompt.apart).then(|| {
        button(
            "export-copy",
            t!("patch.export.copy"),
            look(Look::Plain),
            cx,
            |view, _, cx| view.copy_patch(cx),
        )
    });
    card.child(title(prompt.title.clone()))
        .children(choices)
        .child(
            div()
                .id("export-rows")
                .max_h(zoomed(260.))
                .overflow_y_scroll()
                .when(rows.is_none(), |list| list.text_color(muted).child("…"))
                .when(is_empty, |list| {
                    list.text_color(muted).child(t!("patch.export.nothing"))
                })
                .children(rows.unwrap_or_default()),
        )
        .children(single)
        .child(div().text_color(muted).child(note))
        .child(buttons(
            [button(
                "prompt-cancel",
                t!("branch.cancel"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            )]
            .into_iter()
            .chain(copy)
            .chain([button(
                "prompt-confirm",
                t!("patch.export.save"),
                look(Look::Main),
                cx,
                |view, _, cx| {
                    view.save_patch(cx);
                },
            )]),
        ))
}

fn render_row(i: usize, row: &Row, cx: &App) -> AnyElement {
    match row {
        Row::Commit { title, sha } => line(i, format!("{title}, {sha}"), cx)
            .child(shortened(title))
            .child(end(sha.clone(), cx))
            .into_any_element(),
        Row::File(change) => file_line(i, change, cx),
    }
}

/// A file of a patch, and how it changes.
pub(super) fn file_line(i: usize, change: &FileChange, cx: &App) -> AnyElement {
    let counts = format!("+{} −{}", change.additions, change.deletions);
    let mark = status_mark(change.status);
    line(i, format!("{mark} {}", change.path), cx)
        .child(
            div()
                .flex_none()
                .w(zoomed(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(status_color(change.status, cx))
                .child(mark),
        )
        .child(shortened(&change.path))
        .when(!change.is_binary && change.lfs.is_none(), |line| {
            line.child(end(counts, cx))
        })
        .into_any_element()
}

/// A row of a list in a window about patches.
pub(super) fn line(
    i: usize,
    label: String,
    cx: &App,
) -> impl ParentElement + IntoElement + FluentBuilder + use<> {
    div()
        .id(("export-row", i))
        .test_support()
        .aria_label(label)
        .flex()
        .items_center()
        .gap_2()
        .py_1()
        .when(i > 0, |line| {
            line.border_t_1().border_color(cx.theme().border)
        })
}

pub(super) fn shortened(text: &str) -> Div {
    let text = text.to_owned();
    div().flex_1().min_w_0().truncate().child(text)
}

pub(super) fn end(text: String, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    div().flex_none().text_xs().text_color(muted).child(text)
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_patch_has_a_name_that_every_system_takes() {
        assert_eq!(
            file_name("Fix: the <export> of a/b?"),
            "Fix-the-export-of-a-b"
        );
        assert_eq!(file_name("a/main.rs"), "a-main.rs");
        assert_eq!(file_name("Über?"), "Über");
        assert_eq!(file_name("../.."), "changes");
        assert_eq!(file_name(&"long ".repeat(40)).len(), 60);
    }
}
