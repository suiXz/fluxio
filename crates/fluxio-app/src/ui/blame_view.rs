//! Blame of one file: its lines, with the commit that last changed each of them.

use std::rc::Rc;

use fluxio_core::{CommitId, FileBlame};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, VirtualListScrollHandle, v_virtual_list};
use gpui_kit::{
    AnyElement, Context, SharedString, TestSupportExt, Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use super::code_selection::{code_menu, code_text, code_view, starts_selection};
use super::diff_view::{
    HEADER_HEIGHT, LINE_HEIGHT, MAX_HIGHLIGHTED_LINES, button, line_number, scroll_to_row,
};
use super::highlight::{LineHighlights, highlight_lines, language_for};
use super::repo_view::RepoView;
use super::theme::code_font;
use super::{scrolling, zoomed};
use crate::i18n::explain_read_error;
use crate::model::format::{now_seconds, relative_date};
use crate::model::text_selection::Pane;

const MARGIN_WIDTH: f32 = 290.0;
const SHA_WIDTH: f32 = 64.0;
const DATE_WIDTH: f32 = 100.0;
/// Lines shown above the one the blame opens on.
const LINES_ABOVE: usize = 5;

/// The blame shown in place of the commit list, over the diff it was opened from.
pub struct OpenBlame {
    commit: CommitId,
    path: String,
    /// Line to show first, from 0.
    line: usize,
    /// `None` while loading, or why the file cannot be read.
    document: Option<Result<BlameDocument, String>>,
}

/// A blame with its syntax colors.
struct BlameDocument {
    blame: FileBlame,
    highlights: Vec<LineHighlights>,
    dark: bool,
}

impl BlameDocument {
    /// Built off the UI thread: highlighting a long file takes time.
    fn new(blame: FileBlame, dark: bool) -> Self {
        let highlights = match language_for(&blame.path) {
            Some(language) if blame.lines.len() <= MAX_HIGHLIGHTED_LINES => {
                let lines: Vec<&str> = blame.lines.iter().map(|l| l.content.as_str()).collect();
                highlight_lines(language, &lines, dark)
            }
            _ => vec![Vec::new(); blame.lines.len()],
        };
        Self {
            blame,
            highlights,
            dark,
        }
    }
}

impl RepoView {
    /// Path of the file whose blame is open.
    pub fn blame_path(&self) -> Option<&str> {
        self.blame.as_ref().map(|blame| blame.path.as_str())
    }

    /// Whether the open blame's syntax colors were made for a dark background.
    pub fn blame_is_dark(&self) -> Option<bool> {
        self.blame_document().map(|doc| doc.dark)
    }

    fn blame_document(&self) -> Option<&BlameDocument> {
        self.blame.as_ref()?.document.as_ref()?.as_ref().ok()
    }

    pub(super) fn blame_line(&self, row: usize) -> Option<&str> {
        let line = self.blame_document()?.blame.lines.get(row)?;
        Some(&line.content)
    }

    pub(super) fn blame_line_count(&self) -> usize {
        self.blame_document().map_or(0, |doc| doc.blame.lines.len())
    }

    /// Shows who last changed each line of a file, as of the commit it is listed for.
    pub fn open_blame(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((commit, committed)) = self.file_origin(path) else {
            return;
        };
        let line = self.current_hunk_line(path).unwrap_or(0);
        self.open_blame_from(commit, committed, line, window, cx);
    }

    /// The same in `commit`, for the file named `path` there, around `line`.
    pub(super) fn open_blame_from(
        &mut self,
        commit: CommitId,
        path: String,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.blame = Some(OpenBlame {
            commit: commit.clone(),
            path: path.clone(),
            line,
            document: None,
        });
        self.code_selection.clear();
        self.blame_scroll = VirtualListScrollHandle::new();
        self.diff_focus.focus(window, cx);
        let reader = self.reader.clone();
        let dark = cx.theme().is_dark();
        let task = cx.background_spawn(async move {
            reader
                .blame(&commit, &path)
                .map(|blame| BlameDocument::new(blame, dark))
                .map_err(|err| explain_read_error(&err))
        });
        self._blame_load = Some(cx.spawn(async move |this, cx| {
            let document = task.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(open) = &mut view.blame {
                    open.document = Some(document);
                    scroll_to_row(
                        &view.blame_scroll,
                        open.line.saturating_sub(LINES_ABOVE),
                        view.zoom,
                    );
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn close_blame(&mut self, cx: &mut Context<Self>) {
        if self.blame.take().is_some() {
            self.code_selection.clear();
            self.refocus_list = self.diff_path().is_none();
            cx.notify();
        }
    }

    /// Colors the open blame again after a theme change, keeping its scroll.
    pub(super) fn recolor_blame(&mut self, dark: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.blame_document().filter(|doc| doc.dark != dark) else {
            return;
        };
        let blame = doc.blame.clone();
        let task = cx.background_spawn(async move { BlameDocument::new(blame, dark) });
        self._blame_load = Some(cx.spawn(async move |this, cx| {
            let document = task.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(open) = &mut view.blame {
                    open.document = Some(Ok(document));
                }
                cx.notify();
            });
        }));
    }

    /// Selects the commit of a blamed line; closing the blame then shows it in the graph.
    fn select_blamed(&mut self, line: usize, cx: &mut Context<Self>) {
        let row = self.blame_document().and_then(|doc| {
            let origin = &doc.blame.origins[doc.blame.lines.get(line)?.origin?];
            self.snapshot()?.row_of(&origin.commit.id)
        });
        if let Some(row) = row {
            self.forget_diff();
            self.select_row(row, cx);
        }
    }
}

pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(open) = &view.blame else {
        return div().into_any_element();
    };
    view.code_selection.start_frame();
    let muted = cx.theme().muted_foreground;
    let header = div()
        .h(zoomed(HEADER_HEIGHT))
        .px(zoomed(12.))
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_start()
                .child(open.path.clone()),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(muted)
                .child(t!("blame.as_of", sha = open.commit.short())),
        )
        .child(button("blame-close", "✕", cx, |view, _, cx| {
            view.close_blame(cx)
        }));
    let message = |text: String| {
        div()
            .id("blame-message")
            .test_support()
            .aria_label(text.clone())
            .p_4()
            .text_color(muted)
            .child(text)
            .into_any_element()
    };
    let body = match &open.document {
        None => message(t!("status.loading").into_owned()),
        Some(Err(err)) => message(t!("blame.error", error = err).into_owned()),
        Some(Ok(doc)) if doc.blame.is_binary => message(t!("blame.binary").into_owned()),
        Some(Ok(doc)) => {
            let sizes = Rc::new(vec![
                size(px(1.), px(LINE_HEIGHT * view.zoom()));
                doc.blame.lines.len()
            ]);
            let list = v_virtual_list(cx.entity(), "blame-lines", sizes, |view, range, _, cx| {
                range.map(|i| blame_row(view, i, cx)).collect()
            });
            let entity = cx.weak_entity();
            div()
                .id("blame-code")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(scrolling("blame-scroll", list, &view.blame_scroll, px(0.)))
                .context_menu(move |menu, _, cx| code_menu(menu, &entity, cx))
                .into_any_element()
        }
    };
    code_view(div().id("blame-view"), cx)
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&view.diff_focus)
        .font_family(code_font(cx))
        .text_sm()
        .child(header)
        .child(body)
        .into_any_element()
}

/// Margin with the commit, on the first line of each block, then the line itself.
fn blame_row(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(doc) = view.blame_document() else {
        return div().into_any_element();
    };
    let Some(line) = doc.blame.lines.get(index) else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let (active, hover, border, muted) = (
        theme.list_active,
        theme.list_hover,
        theme.border,
        theme.muted_foreground,
    );
    let origin = line.origin.map(|origin| &doc.blame.origins[origin]);
    let starts_block = index == 0 || doc.blame.lines[index - 1].origin != line.origin;
    let selected = origin.is_some_and(|o| view.selected_commit_id().as_ref() == Some(&o.commit.id));
    let summary: SharedString = origin
        .map(|origin| origin.commit.summary.clone())
        .unwrap_or_default()
        .into();
    let cell = |width: f32| div().w(zoomed(width)).flex_none().truncate();
    let margin = div()
        .id(("blame-origin", index))
        .test_support()
        .aria_label(summary.clone())
        .w(zoomed(MARGIN_WIDTH))
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .px_2()
        .text_xs()
        .text_color(muted)
        .border_r_1()
        .border_color(border)
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(cx.listener(move |view, _, _, cx| view.select_blamed(index, cx)))
        .when(!summary.is_empty(), |margin| {
            margin.tooltip(move |window, cx| Tooltip::new(summary.clone()).build(window, cx))
        })
        .when_some(origin.filter(|_| starts_block), |margin, origin| {
            let commit = &origin.commit;
            margin
                .child(cell(SHA_WIDTH).child(commit.id.short().to_owned()))
                .child(cell(DATE_WIDTH).child(relative_date(commit.author.time, now_seconds())))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(commit.author.name.clone()),
                )
        });
    let text: SharedString = line.content.clone().into();
    div()
        .id(("blame-line", index))
        .test_support()
        .aria_label(text.clone())
        .h(zoomed(LINE_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .when(starts_block && index > 0, |row| {
            row.border_t_1().border_color(border)
        })
        .when(selected, |row| row.bg(active))
        .child(margin)
        .child(
            starts_selection(div(), Pane::Blame, cx)
                .h_full()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .child(line_number(Some(index as u32 + 1), muted))
                .child(code_text(
                    view,
                    (Pane::Blame, index),
                    text,
                    doc.highlights[index].clone(),
                    cx,
                )),
        )
        .into_any_element()
}
