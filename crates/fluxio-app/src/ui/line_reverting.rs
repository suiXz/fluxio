//! Reverts part of a commit: a hunk or some lines go back in the files, not staged.

use fluxio_core::{CommitId, DiffLine, RevertedLines};
use fluxio_git::actions::GitAction;
use fluxio_git::discard::DiscardedPart;
use gpui_kit::{AppContext, Context, Window};
use rust_i18n::t;

use super::repo_view::RepoView;
use crate::i18n::explain_read_error;

impl RepoView {
    /// Whether lines that a commit changed in a file can be taken back from the files on disk.
    pub(super) fn reverts_lines(&self, path: &str, id: &CommitId) -> bool {
        // Without lines, the commit deleted the file: only the whole commit can be reverted.
        let hunks = self.diff_document().map(|doc| doc.diff.hunks.as_slice());
        let has_lines = hunks
            .and_then(|hunks| hunks.first())
            .is_some_and(|hunk| hunk.new_lines > 0);
        has_lines && self.head_contains(id) && !self.is_submodule(path)
    }

    pub(super) fn revert_lines(
        &mut self,
        id: CommitId,
        lines: Vec<DiffLine>,
        part: DiscardedPart,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.diff_path().map(str::to_owned) else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        self.line_selection.clear();
        let (reader, file) = (self.reader.clone(), path.clone());
        let read = cx.background_spawn(async move { reader.revert_lines(&id, &file, &lines) });
        self._patch = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |view, cx| {
                let (title, text, shown) = match read {
                    Ok(RevertedLines::Ready { path, content }) => {
                        let action = GitAction::RevertLines {
                            path,
                            content,
                            part,
                        };
                        return view.run_action(action, cx);
                    }
                    Ok(RevertedLines::Changed { path }) => {
                        let text = t!("lines.revert_changed_text", path = path);
                        (t!("lines.revert_changed"), text, Some(path))
                    }
                    Ok(RevertedLines::Already { path }) => {
                        let text = t!("lines.revert_already_text", path = path);
                        (t!("lines.revert_already"), text, Some(path))
                    }
                    Ok(RevertedLines::Gone) => {
                        let text = t!("lines.revert_gone_text", path = path);
                        (t!("lines.revert_gone"), text, None)
                    }
                    Err(err) => {
                        let failed = t!("pick.revert_failed").into_owned();
                        return view.show_failure(failed, explain_read_error(&err), cx);
                    }
                };
                view.announce_refused(title.into_owned(), text.into_owned(), shown, cx);
            });
        }));
        cx.notify();
    }

    /// Shows a file as it is now: its changes, or else what the last commit has.
    pub(super) fn show_file_now(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_changed(path) {
            return self.show_change(path, window, cx);
        }
        let head = self.snapshot().and_then(|s| s.head.target().cloned());
        if let Some(head) = head {
            self.open_content_at(head, path.to_owned(), window, cx);
        }
    }
}

/// Title and text once part of a commit is reverted.
pub(super) fn reverted_message(path: &str, part: DiscardedPart) -> (String, String) {
    let text = match part {
        DiscardedPart::Hunk => t!("lines.reverted.hunk", path = path),
        DiscardedPart::Lines(1) => t!("lines.reverted.one", path = path),
        DiscardedPart::Lines(count) => t!("lines.reverted.other", count = count, path = path),
    };
    (t!("lines.reverted.title").into_owned(), text.into_owned())
}
