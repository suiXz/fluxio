//! The window that chooses which folders are on the disk, and what says that some are not.

use std::sync::Arc;

use fluxio_core::{ChangeArea, OnDisk, SparseTree};
use fluxio_git::actions::GitAction;
use fluxio_git::sparse::ignored_files;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, Task, TestSupportExt, WeakEntity, Window, div,
    prelude::*,
};
use rust_i18n::t;

use super::actions::ShowFolders;
use super::branch_actions::{Look, Prompt, button, title};
use super::file_tree::indent;
use super::marks::Mark;
use super::repo_view::RepoView;
use super::shell;
use super::theme::skin;
use super::working::files_label;
use super::{icons, zoomed};
use crate::git_choice::ready_git;
use crate::model::folder_choice::{FolderChoice, FolderRow, Mark as Part};

const LIST_HEIGHT: f32 = 300.0;
/// The ignored files that are named, before the others are counted.
const NAMED: usize = 3;

pub struct FoldersPrompt {
    /// Nothing while the folders are read.
    choice: Option<FolderChoice>,
    _load: Task<()>,
}

impl FoldersPrompt {
    /// Whether files that git ignores would be deleted.
    pub fn erases(&self) -> bool {
        let choice = self.choice.as_ref();
        choice.is_some_and(|choice| !choice.ignored_lost().is_empty())
    }
}

impl RepoView {
    pub(super) fn on_show_folders(
        &mut self,
        _: &ShowFolders,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_folders(cx);
    }

    /// Opens the window of the folders.
    pub fn ask_folders(&mut self, cx: &mut Context<Self>) {
        let (reader, root) = (self.reader.clone(), self.path().to_path_buf());
        let git = ready_git(cx);
        let load = cx.spawn(async move |this, cx| {
            let git = git.await;
            let read = cx.background_spawn(async move {
                let ignored = git.map(|(git, env)| ignored_files(&git.path, &env, &root));
                let files = reader.all_paths().unwrap_or_default();
                let sparse = reader.sparse_tree().unwrap_or_default();
                let on_disk = sparse.map(|sparse| sparse.on_disk);
                FolderChoice::new(files, ignored.unwrap_or_default(), on_disk.as_ref())
            });
            let choice = read.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(Prompt::Folders(prompt)) = &mut view.prompt {
                    prompt.choice = Some(choice);
                    cx.notify();
                }
            });
        });
        self.prompt = Some(Prompt::Folders(FoldersPrompt {
            choice: None,
            _load: load,
        }));
        cx.notify();
    }

    fn folder_choice(&mut self) -> Option<&mut FolderChoice> {
        match &mut self.prompt {
            Some(Prompt::Folders(prompt)) => prompt.choice.as_mut(),
            _ => None,
        }
    }

    fn uncommitted_paths(&self) -> Vec<&str> {
        let areas = [ChangeArea::Staged, ChangeArea::Unstaged].into_iter();
        let files = areas.flat_map(|area| self.working.files(area));
        let mut paths: Vec<_> = files.map(|file| file.path.as_str()).collect();
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    fn tick_or_untick(&mut self, folder: &str, cx: &mut Context<Self>) {
        let Some(Prompt::Folders(prompt)) = &self.prompt else {
            return;
        };
        let changed = self.uncommitted_paths();
        let choice = prompt.choice.as_ref();
        if choice.is_some_and(|choice| choice.held_by(folder, &changed) == 0)
            && let Some(choice) = self.folder_choice()
        {
            choice.toggle(folder);
            cx.notify();
        }
    }

    fn fold_or_unfold(&mut self, folder: &str, cx: &mut Context<Self>) {
        if let Some(choice) = self.folder_choice() {
            choice.fold_or_unfold(folder);
            cx.notify();
        }
    }

    /// What the open window would do; nothing while a changed file would leave the disk.
    pub(super) fn prompted_folders(&self, prompt: &FoldersPrompt) -> Option<GitAction> {
        let choice = prompt.choice.as_ref()?;
        if choice.is_empty() || choice.loses(&self.uncommitted_paths()) > 0 {
            return None;
        }
        let folders = choice.result();
        Some(GitAction::ChooseFolders { folders })
    }

    /// Closes the window of the folders when they stay as they were.
    pub(super) fn confirm_same_folders(&mut self, cx: &mut Context<Self>) -> bool {
        let same = self
            .folder_choice()
            .is_some_and(|choice| !choice.has_changed());
        if same {
            self.close_prompt(cx);
        }
        same
    }

    pub(super) fn sparse_tree(&self) -> Option<&Arc<SparseTree>> {
        self.snapshot()?.sparse.as_ref()
    }

    /// Whether a file has its folder left out of the disk.
    pub(super) fn is_left_out(&self, path: &str) -> bool {
        let sparse = self.sparse_tree();
        sparse.is_some_and(|sparse| sparse.left_out.contains(path))
    }

    /// The folder to put back on the disk to get a file; nothing when it is there.
    pub(super) fn folder_to_receive(&self, path: &str) -> Option<String> {
        let by_folders = matches!(self.sparse_tree()?.on_disk, OnDisk::Folders(_));
        let (folder, _) = path.rsplit_once('/')?;
        (by_folders && self.is_left_out(path)).then(|| folder.to_owned())
    }

    /// Puts one more folder on the disk.
    pub(super) fn receive_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        let Some(sparse) = self.sparse_tree().cloned() else {
            return;
        };
        let (reader, folder) = (self.reader.clone(), folder.to_owned());
        let read = cx.background_spawn(async move {
            let files = reader.all_paths().unwrap_or_default();
            let mut choice = FolderChoice::new(files, Vec::new(), Some(&sparse.on_disk));
            choice.tick(&folder);
            choice.result()
        });
        cx.spawn(async move |this, cx| {
            let folders = read.await;
            let action = GitAction::ChooseFolders { folders };
            let _ = this.update(cx, |view, cx| view.run_action(action, cx));
        })
        .detach();
    }
}

/// Reminds that folders are left out, and opens their window; nothing when all are there.
pub(super) fn pill(view: &RepoView, cx: &Context<RepoView>) -> Option<AnyElement> {
    let sparse = view.sparse_tree()?;
    let (count, total) = (sparse.top_on_disk(), sparse.top.len());
    let text = match (&sparse.on_disk, count) {
        (OnDisk::Patterns, _) => t!("folders.pill.patterns"),
        (_, 0) => t!("folders.pill.zero", total = total),
        (_, 1) => t!("folders.pill.one", total = total),
        _ => t!("folders.pill.other", count = count, total = total),
    };
    let text = text.into_owned();
    let hover = cx.theme().list_hover;
    let pill = div()
        .id("folders-pill")
        .test_support()
        .aria_label(text.clone())
        .self_center()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .rounded_full()
        .border_1()
        .border_color(cx.theme().border)
        .cursor_pointer()
        .hover(move |pill| pill.bg(hover))
        .on_click(cx.listener(|view, _, _, cx| view.ask_folders(cx)))
        .text_xs()
        .child(
            Icon::new(icons::FOLDER)
                .xsmall()
                .text_color(shell::header(cx).quiet),
        )
        .child(text);
    Some(pill.into_any_element())
}

fn note(id: &'static str, text: String, color: Hsla) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .text_xs()
        .text_color(color)
        .child(text)
        .into_any_element()
}

/// The end of the name of a text, for one thing or for several.
fn form(count: usize) -> &'static str {
    if count == 1 { "one" } else { "other" }
}

pub(super) fn folders_card(
    view: &RepoView,
    prompt: &FoldersPrompt,
    card: impl ParentElement + IntoElement + FluentBuilder,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, warning, danger) = (theme.muted_foreground, theme.warning, theme.danger);
    let name = view.path().file_name().unwrap_or_default();
    let name = name.to_string_lossy();
    let card = card
        .child(title(t!("folders.title", name = name)))
        .child(note("folders-text", t!("folders.text").into_owned(), muted));
    let Some(choice) = &prompt.choice else {
        return card.child("…").child(foot(None, Look::Off, false, cx));
    };
    if choice.is_empty() {
        let none = note("folders-none", t!("folders.none").into_owned(), muted);
        return card.child(none).child(foot(None, Look::Off, false, cx));
    }
    let changed = view.uncommitted_paths();
    let rows: Vec<_> = choice
        .rows()
        .map(|row| (row, choice.held_by(&row.path, &changed)))
        .collect();
    let held = rows.iter().find(|(_, count)| *count > 0);
    let held = held.map(|(row, count)| {
        let key = format!("folders.held.{}", form(*count));
        t!(key, count = count, folder = row.path).into_owned()
    });
    let lost = choice.ignored_lost();
    let look = match view.prompted_folders(prompt) {
        None => Look::Off,
        Some(_) if lost.is_empty() => Look::Main,
        Some(_) => Look::Danger,
    };
    let rows: Vec<_> = rows
        .into_iter()
        .map(|(row, held)| folder_row(choice, row, held, cx))
        .collect();
    card.when(choice.by_patterns, |card| {
        let text = t!("folders.patterns").into_owned();
        card.child(note("folders-patterns", text, warning))
    })
    .child(
        div()
            .id("folders-list")
            .max_h(zoomed(LIST_HEIGHT))
            .overflow_y_scroll()
            .children(rows),
    )
    .child(note("folders-root", t!("folders.root").into_owned(), muted))
    .children(held.map(|text| note("folders-held", text, warning)))
    .when(!lost.is_empty(), |card| {
        card.child(note("folders-ignored", ignored_text(&lost), danger))
    })
    .child(foot(
        Some(files_label(choice.count())),
        look,
        !lost.is_empty(),
        cx,
    ))
}

fn ignored_text(lost: &[&str]) -> String {
    let mut names = lost[..lost.len().min(NAMED)].join(", ");
    if lost.len() > NAMED {
        let more = t!("folders.more", count = lost.len() - NAMED);
        names = format!("{names} {more}");
    }
    t!("folders.ignored", files = names).into_owned()
}

fn foot(
    count: Option<String>,
    look: Look,
    deletes: bool,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let confirm = match deletes {
        true => t!("folders.apply_and_delete"),
        false => t!("folders.apply"),
    };
    let muted = cx.theme().muted_foreground;
    div()
        .pt_1()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(count.map(|text| note("folders-count", text, muted))),
        )
        .child(button(
            "prompt-cancel",
            t!("branch.cancel"),
            Look::Plain,
            cx,
            |view, _, cx| view.close_prompt(cx),
        ))
        .child(button(
            "prompt-confirm",
            confirm,
            look,
            cx,
            |view, window, cx| view.confirm_prompt(window, cx),
        ))
}

fn folder_row(
    choice: &FolderChoice,
    row: &FolderRow,
    held: usize,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover, warning) = (theme.muted_foreground, theme.list_hover, theme.warning);
    let mark = match choice.mark(&row.path) {
        Part::On => Mark::Ticked,
        Part::Partly => Mark::Partly,
        Part::Off => Mark::Unticked,
    };
    let name = row.path.rsplit('/').next().unwrap_or(&row.path).to_owned();
    let (count, color) = match held {
        0 => (files_label(row.files), muted),
        held => {
            let key = format!("folders.changed.{}", form(held));
            (t!(key, count = held).into_owned(), warning)
        }
    };
    let id = |kind: &str| ElementId::Name(format!("{kind}:{}", row.path).into());
    let (toggled, unfolded) = (row.path.clone(), row.path.clone());
    let arrow = match choice.is_unfolded(&row.path) {
        true => icons::UNFOLDED,
        false => icons::FOLDED,
    };
    let arrow = row.has_folders.then(|| {
        div()
            .id(id("folder-open"))
            .test_support()
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| {
                cx.stop_propagation();
                view.fold_or_unfold(&unfolded, cx)
            }))
            .child(Icon::new(arrow).xsmall().text_color(muted))
    });
    div()
        .id(id("folder"))
        .test_support()
        .aria_label(format!("{mark} {name}, {count}"))
        .h(zoomed(skin(cx).file_row))
        .pl(zoomed(4. + indent(row.depth)))
        .pr_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(zoomed(skin(cx).row_radius))
        .when(held == 0, |line| {
            line.cursor_pointer()
                .hover(move |line| line.bg(hover))
                .on_click(cx.listener(move |view, _, _, cx| view.tick_or_untick(&toggled, cx)))
        })
        .child(div().w(zoomed(14.)).flex_none().children(arrow))
        .child(
            div()
                .flex_none()
                .when(held > 0, |mark| mark.opacity(0.5))
                .child(mark),
        )
        .child(Icon::new(icons::FOLDER).xsmall().text_color(muted))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(div().flex_none().text_xs().text_color(color).child(count))
        .into_any_element()
}

/// The entry of the menu of a file that puts its folder on the disk; nothing when it is there.
pub(super) fn receive_entry(
    menu: PopupMenu,
    entity: &WeakEntity<RepoView>,
    path: &str,
    cx: &App,
) -> PopupMenu {
    let view = entity.upgrade();
    let folder = view.and_then(|view| view.read(cx).folder_to_receive(path));
    let Some(folder) = folder else {
        return menu;
    };
    let entity = entity.clone();
    let entry = PopupMenuItem::new(t!("folders.receive"));
    menu.item(entry.on_click(move |_, _, cx: &mut App| {
        let _ = entity.update(cx, |view, cx| view.receive_folder(&folder, cx));
    }))
    .separator()
}
