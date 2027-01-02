//! Discards changes that are not staged, once confirmed, and shows what was.

use std::path::Path;

use fluxio_core::{ChangeArea, ChangeStatus, DiffLine, FileChange, LineKind};
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::discard::{Discarded, DiscardedPart, MAX_KEPT};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AnyElement, ClipboardItem, Context, TestSupportExt, Window, div, prelude::*};
use rust_i18n::t;

use super::branch_actions::{Confirm, Look, Prompt, button, buttons, title};
use super::repo_view::RepoView;
use super::theme::{code_font, skin};
use super::undo::LastAction;
use super::working::files_label;
use super::zoomed;
use crate::git_choice::ready_git;
use crate::i18n::explain_read_error;
use crate::model::format::size_text;

/// More lines would make the window slow, and nobody would read them there.
const MAX_LINES: usize = 2000;

/// What was discarded, to read and to copy.
pub struct DiscardedPrompt {
    pub(super) paths: String,
    /// Each file with its lines; `None` until git has answered.
    pub(super) files: Option<Vec<(String, String)>>,
}

impl RepoView {
    /// Asks before discarding the unstaged changes of a file, or of all of them.
    pub fn ask_discard(&mut self, path: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let files = self.working.files(ChangeArea::Unstaged).iter();
        let files: Vec<&FileChange> = files
            .filter(|file| path.is_none_or(|path| file.path == path))
            .filter(|file| file.status != ChangeStatus::Conflicted)
            .collect();
        let (title, text) = match (path, files.as_slice()) {
            (_, []) => return,
            (Some(path), [file]) if file.status == ChangeStatus::Added => (
                t!("discard.file.title", path = path),
                t!("discard.file.new"),
            ),
            (Some(path), _) => (
                t!("discard.file.title", path = path),
                t!("discard.file.changed"),
            ),
            (None, files) => (
                t!("discard.all.title"),
                t!("discard.all.text", files = files_label(files.len())),
            ),
        };
        let (title, text) = (title.into_owned(), text.into_owned());
        let files: Vec<FileChange> = files.into_iter().cloned().collect();
        self.confirm_discard(&files, title, text, window, cx);
    }

    /// Asks before discarding the unstaged changes of `files`.
    pub(super) fn confirm_discard(
        &mut self,
        files: &[FileChange],
        title: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (new, changed): (Vec<_>, Vec<_>) = files
            .iter()
            .partition(|file| file.status == ChangeStatus::Added);
        // A submodule goes back to the commit the repository expects: git has no file to restore.
        let (submodules, changed): (Vec<_>, Vec<_>) = changed
            .into_iter()
            .partition(|file| self.is_submodule(&file.path));
        let paths = |files: &[&FileChange]| -> Vec<String> {
            files.iter().map(|file| file.path.clone()).collect()
        };
        let update = (!submodules.is_empty()).then(|| GitAction::UpdateSubmodules {
            paths: paths(&submodules),
        });
        let files = [paths(&changed), paths(&new)];
        let large: Vec<(String, u64)> = files
            .iter()
            .flatten()
            .filter_map(|path| Some((path.clone(), size_above(&self.path().join(path))?)))
            .collect();
        let unkept: Vec<String> = large.iter().map(|(path, _)| path.clone()).collect();
        let [changed, new] = files;
        let count = changed.len() + new.len();
        let text = match count > 0 && unkept.is_empty() {
            true => format!("{text} {}", t!("discard.undo_later")),
            false => text,
        };
        // Last: only the last action is undone.
        let discard = (count > 0).then_some(GitAction::Discard {
            changed,
            new,
            unkept,
        });
        let confirm = Confirm {
            warning: (!large.is_empty()).then(|| too_large(&large)),
            other: None,
            lines: Vec::new(),
            title,
            text,
            button: t!("discard.confirm").into_owned(),
            actions: update.into_iter().chain(discard).collect(),
        };
        self.ask(confirm, window, cx);
    }

    /// Asks before discarding a hunk of the open diff.
    pub fn ask_discard_hunk(&mut self, hunk: usize, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.diff_document();
        if let Some(hunk) = doc.and_then(|doc| doc.diff.hunks.get(hunk)) {
            let lines = hunk.lines.clone();
            self.ask_discard_lines(lines, DiscardedPart::Hunk, window, cx);
        }
    }

    /// Asks before discarding the selected lines of the open diff.
    pub fn ask_discard_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.selected_lines();
        let part = DiscardedPart::Lines(lines.len());
        self.ask_discard_lines(lines, part, window, cx);
    }

    fn ask_discard_lines(
        &mut self,
        lines: Vec<DiffLine>,
        part: DiscardedPart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.diff_path().map(str::to_owned) else {
            return;
        };
        if self.splittable_area() != Some(ChangeArea::Unstaged) || lines.is_empty() {
            return;
        }
        let title = match part {
            DiscardedPart::Hunk => t!("discard.hunk_title").into_owned(),
            DiscardedPart::Lines(count) => {
                let form = form(count);
                t!(format!("discard.lines_title.{form}"), count = count).into_owned()
            }
        };
        let text = t!("discard.part_text", path = path, effect = effect(&lines)).into_owned();
        let (reader, file) = (self.reader.clone(), path.clone());
        let read = cx.background_spawn(async move { reader.without_lines(&file, &lines) });
        self._patch = Some(cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let action = match read {
                    Ok(Some(content)) => GitAction::DiscardLines {
                        path,
                        content,
                        part,
                    },
                    Ok(None) => GitAction::Discard {
                        changed: vec![path],
                        new: Vec::new(),
                        unkept: Vec::new(),
                    },
                    Err(err) => {
                        let failed = t!("discard.failed").into_owned();
                        return view.show_failure(failed, explain_read_error(&err), cx);
                    }
                };
                let confirm = Confirm {
                    warning: None,
                    other: None,
                    lines: Vec::new(),
                    title,
                    text,
                    button: t!("discard.confirm").into_owned(),
                    actions: vec![action],
                };
                view.ask(confirm, window, cx);
            });
        }));
    }

    /// Shows what the last discard took away.
    pub(super) fn show_discarded(&mut self, cx: &mut Context<Self>) {
        let Some(LastAction::Discard(files) | LastAction::RevertedLines(files)) = &self.last_action
        else {
            return;
        };
        let files: Vec<Discarded> = files.clone();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        self.prompt = Some(Prompt::Discarded(DiscardedPrompt {
            paths: paths.join(", "),
            files: None,
        }));
        let (git, root) = (ready_git(cx), self.path().to_path_buf());
        cx.spawn(async move |this, cx| {
            let shown = match git.await {
                Some((program, env)) => {
                    let program = program.path;
                    let git = Git { program, env, root };
                    let read = async move { git.show_discarded(&files) };
                    cx.background_spawn(read).await
                }
                None => Vec::new(),
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(Prompt::Discarded(prompt)) = &mut view.prompt {
                    prompt.files = Some(shown);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

/// What discarding these lines does to the file.
fn effect(lines: &[DiffLine]) -> String {
    let count = |kind| lines.iter().filter(|line| line.kind == kind).count();
    let (added, removed) = (count(LineKind::Added), count(LineKind::Removed));
    let goes = (added > 0).then(|| {
        let form = form(added);
        t!(format!("discard.goes.{form}"), count = added).into_owned()
    });
    let returns = (removed > 0).then(|| {
        let form = form(removed);
        t!(format!("discard.returns.{form}"), count = removed).into_owned()
    });
    let parts: Vec<String> = goes.into_iter().chain(returns).collect();
    parts.join(", ")
}

/// Title and text once files are discarded.
pub(super) fn discarded_message(
    changed: &[String],
    new: &[String],
    unkept: &[String],
) -> (String, String) {
    let files: Vec<&String> = changed.iter().chain(new).collect();
    let form = form(files.len());
    let title = t!(format!("discard.done.{form}"), count = files.len()).into_owned();
    let text = match files.as_slice() {
        [path] => path.to_string(),
        _ if unkept.is_empty() => t!("discard.undo").into_owned(),
        files if unkept.len() == files.len() => String::new(),
        _ => t!("discard.undo_except", files = unkept.join(", ")).into_owned(),
    };
    (title, text)
}

/// Title once a part of a file is discarded.
pub(super) fn discarded_part(part: DiscardedPart) -> String {
    match part {
        DiscardedPart::Hunk => t!("discard.done_hunk").into_owned(),
        DiscardedPart::Lines(count) => {
            let form = form(count);
            t!(format!("discard.done_lines.{form}"), count = count).into_owned()
        }
    }
}

fn form(count: usize) -> &'static str {
    if count == 1 { "one" } else { "other" }
}

/// The size of a file too large to be copied before it goes.
fn size_above(file: &Path) -> Option<u64> {
    let found = file.symlink_metadata().ok()?;
    (found.is_file() && found.len() > MAX_KEPT).then_some(found.len())
}

fn too_large(files: &[(String, u64)]) -> String {
    let named = files
        .iter()
        .map(|(path, size)| format!("{path} ({})", size_text(*size)));
    let named: Vec<String> = named.collect();
    let form = form(files.len());
    t!(
        format!("discard.too_large.{form}"),
        files = named.join(", ")
    )
    .into_owned()
}

/// The lines of all the files, each under its path where there are several.
fn shown_text(files: &[(String, String)]) -> String {
    match files {
        [] => "…".into(),
        [(_, lines)] => lines.clone(),
        several => {
            let named = several
                .iter()
                .map(|(path, lines)| format!("{path}\n{lines}"));
            named.collect::<Vec<_>>().join("\n\n")
        }
    }
}

/// The text the files had, without what only a patch says: what the user wants back.
fn copied_text(files: &[(String, String)]) -> String {
    let lines = files.iter().flat_map(|(_, lines)| lines.lines());
    let kept: Vec<&str> = lines
        .filter_map(|line| line.strip_prefix(['+', ' ']))
        .collect();
    kept.join("\n")
}

/// The window that shows what was discarded.
pub(super) fn discarded_card(
    prompt: &DiscardedPrompt,
    card: impl ParentElement + IntoElement,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let theme = cx.theme();
    let (added, removed) = (theme.success, theme.danger);
    let files = prompt.files.as_deref().unwrap_or_default();
    let text = shown_text(files);
    let copied = copied_text(files);
    let lines = text.lines().take(MAX_LINES).map(|line| {
        let color = match line.as_bytes().first() {
            Some(b'+') => added.opacity(0.18),
            Some(b'-') => removed.opacity(0.18),
            _ => gpui_kit::transparent_black(),
        };
        // An empty line keeps its height.
        let line = if line.is_empty() { " " } else { line };
        div().px_2().bg(color).child(line.to_owned())
    });
    let lines = div()
        .id("discarded-lines")
        .test_support()
        .aria_label(text.clone())
        .max_h(zoomed(320.))
        .overflow_scroll()
        .py_1()
        .rounded(zoomed(skin(cx).row_radius))
        .bg(theme.background)
        .font_family(code_font(cx))
        .text_xs()
        .whitespace_nowrap()
        .children(lines);
    let look = match copied.is_empty() {
        true => Look::Off,
        false => Look::Main,
    };
    let paths = prompt.paths.clone();
    card.child(title(t!("discard.shown.title")))
        .child(
            div()
                .id("prompt-text")
                .test_support()
                .aria_label(paths.clone())
                .text_color(theme.muted_foreground)
                .child(paths),
        )
        .child(lines)
        .child(buttons([
            button(
                "prompt-cancel",
                t!("discard.shown.close"),
                Look::Plain,
                cx,
                |view, _, cx| view.close_prompt(cx),
            ),
            button(
                "discarded-copy",
                t!("edit_menu.copy"),
                look,
                cx,
                move |view, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    view.close_prompt(cx);
                },
            ),
        ]))
        .into_any_element()
}
