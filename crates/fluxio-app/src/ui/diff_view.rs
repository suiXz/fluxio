use std::rc::Rc;

use fluxio_core::{DiffLine, FileDiff, LineEnding, LineKind};
use gpui_kit::component::{ActiveTheme, v_virtual_list};
use gpui_kit::{
    AnyElement, Context, SharedString, StyledText, TestSupportExt, Window, div, prelude::*, px,
    size,
};
use rust_i18n::t;

use super::highlight::{LineHighlights, highlight_lines, language_for};
use super::repo_view::RepoView;
use super::theme::rgb_hex;

/// Diffs longer than this are cut, to keep the window responsive.
pub const MAX_DIFF_LINES: usize = 20_000;
/// Longer diffs are shown without syntax colors, to appear at once.
pub const MAX_HIGHLIGHTED_LINES: usize = 5_000;
const LINE_HEIGHT: f32 = 20.0;
const NUMBER_WIDTH: f32 = 44.0;
const ADDED: u32 = 0x2EA043;
const REMOVED: u32 = 0xF85149;

/// One row of the diff list: a hunk header or a line of a hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffItem {
    Header(usize),
    Line(usize, usize),
}

/// A file diff prepared for display: flat rows, highlights and hunk positions.
pub struct DiffDocument {
    pub diff: FileDiff,
    pub items: Vec<DiffItem>,
    pub highlights: Vec<Vec<LineHighlights>>,
    pub hunk_rows: Vec<usize>,
    pub truncated: bool,
    /// Syntax colors were chosen for a dark background.
    pub dark: bool,
}

impl DiffDocument {
    /// Built off the UI thread: highlighting a long file takes time.
    pub fn new(diff: FileDiff, dark: bool) -> Self {
        let language = language_for(&diff.path);
        let mut items = Vec::new();
        let mut hunk_rows = Vec::new();
        let mut truncated = false;
        'hunks: for (h, hunk) in diff.hunks.iter().enumerate() {
            hunk_rows.push(items.len());
            items.push(DiffItem::Header(h));
            for l in 0..hunk.lines.len() {
                if items.len() >= MAX_DIFF_LINES {
                    truncated = true;
                    break 'hunks;
                }
                items.push(DiffItem::Line(h, l));
            }
        }
        let total: usize = diff.hunks.iter().map(|h| h.lines.len()).sum();
        let language = language.filter(|_| total <= MAX_HIGHLIGHTED_LINES);
        let highlights = diff
            .hunks
            .iter()
            .map(|hunk| match language {
                Some(language) => highlight_hunk(language, &hunk.lines, dark),
                None => vec![Vec::new(); hunk.lines.len()],
            })
            .collect();
        Self {
            diff,
            items,
            highlights,
            hunk_rows,
            truncated,
            dark,
        }
    }
}

/// Highlights the old side (context and removed lines) and the new side separately.
fn highlight_hunk(language: &str, lines: &[DiffLine], dark: bool) -> Vec<LineHighlights> {
    let mut result = vec![Vec::new(); lines.len()];
    for side in [LineKind::Removed, LineKind::Added] {
        let indices: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].kind == LineKind::Context || lines[i].kind == side)
            .take(MAX_DIFF_LINES)
            .collect();
        let texts: Vec<&str> = indices.iter().map(|&i| lines[i].content.as_str()).collect();
        for (i, styles) in indices
            .into_iter()
            .zip(highlight_lines(language, &texts, dark))
        {
            if lines[i].kind == side || result[i].is_empty() {
                result[i] = styles;
            }
        }
    }
    result
}

pub fn render(view: &RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let (border, muted, warning) = {
        let theme = cx.theme();
        (theme.border, theme.muted_foreground, theme.warning)
    };
    let Some(path) = view.diff_path() else {
        return div().into_any_element();
    };
    let header = div()
        .h(px(32.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(border)
        .child(div().flex_1().truncate().child(path.to_owned()))
        .child(button("diff-prev-hunk", "↑", cx, |view, cx| {
            view.step_hunk(-1, cx)
        }))
        .child(button("diff-next-hunk", "↓", cx, |view, cx| {
            view.step_hunk(1, cx)
        }))
        .child(button("diff-close", "✕", cx, |view, cx| {
            view.close_diff(cx)
        }));

    let body = match view.diff_document() {
        None => div()
            .p_4()
            .text_color(muted)
            .child(t!("status.loading"))
            .into_any_element(),
        Some(doc) if doc.diff.is_binary => div()
            .id("diff-binary")
            .test_support()
            .p_4()
            .text_color(muted)
            .child(t!("diff.binary"))
            .into_any_element(),
        Some(doc) => {
            let sizes = Rc::new(vec![size(px(1.), px(LINE_HEIGHT)); doc.items.len()]);
            let list = v_virtual_list(cx.entity(), "diff-lines", sizes, |view, range, _, cx| {
                range.map(|i| render_item(view, i, cx)).collect()
            })
            .track_scroll(&view.diff_scroll)
            .flex_1();
            div()
                .flex_1()
                .flex()
                .flex_col()
                .when(doc.truncated, |d| {
                    d.child(
                        div()
                            .id("diff-truncated")
                            .test_support()
                            .px_2()
                            .text_xs()
                            .text_color(warning)
                            .child(t!("diff.truncated", count = MAX_DIFF_LINES)),
                    )
                })
                .child(list)
                .into_any_element()
        }
    };

    div()
        .id("diff-view")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&view.diff_focus)
        .font_family("Monaco")
        .text_sm()
        .child(header)
        .child(body)
        .into_any_element()
}

fn button(
    id: &'static str,
    text: &'static str,
    cx: &mut Context<RepoView>,
    action: impl Fn(&mut RepoView, &mut Context<RepoView>) + 'static,
) -> impl IntoElement {
    let hover = cx.theme().list_hover;
    div()
        .id(id)
        .px_2()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |d| d.bg(hover))
        .on_click(cx.listener(move |view, _, _, cx| action(view, cx)))
        .child(text)
}

fn render_item(view: &RepoView, index: usize, cx: &mut Context<RepoView>) -> AnyElement {
    let Some(doc) = view.diff_document() else {
        return div().into_any_element();
    };
    let theme = cx.theme();
    let row = div().h(px(LINE_HEIGHT)).w_full().flex().items_center();
    match doc.items[index] {
        DiffItem::Header(h) => {
            let hunk = &doc.diff.hunks[h];
            let text = format!(
                "@@ -{},{} +{},{} @@",
                hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
            );
            row.id(("diff-hunk", h))
                .test_support()
                .aria_label(text.clone())
                .px_2()
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .child(text)
                .into_any_element()
        }
        DiffItem::Line(h, l) => {
            let line = &doc.diff.hunks[h].lines[l];
            let (mark, background) = match line.kind {
                LineKind::Added => ("+", Some(rgb_hex(ADDED).opacity(0.25))),
                LineKind::Removed => ("−", Some(rgb_hex(REMOVED).opacity(0.25))),
                LineKind::Context => (" ", None),
            };
            let number = |n: Option<u32>| {
                div()
                    .w(px(NUMBER_WIDTH))
                    .flex_none()
                    .text_right()
                    .pr_2()
                    .text_color(theme.muted_foreground)
                    .child(n.map(|n| n.to_string()).unwrap_or_default())
            };
            let text: SharedString = line.content.clone().into();
            let styled = StyledText::new(text).with_highlights(doc.highlights[h][l].clone());
            row.when_some(background, |row, bg| row.bg(bg))
                .child(number(line.old_line))
                .child(number(line.new_line))
                .child(div().w(px(14.)).flex_none().child(mark))
                .child(div().flex_1().min_w_0().whitespace_nowrap().child(styled))
                .when(line.ending == LineEnding::None, |row| {
                    row.child(
                        div()
                            .id(("eol-missing", index))
                            .test_support()
                            .px_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t!("diff.no_newline")),
                    )
                })
                .when(line.ending == LineEnding::CrLf, |row| {
                    row.child(
                        div()
                            .id(("eol-crlf", index))
                            .test_support()
                            .px_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("CRLF"),
                    )
                })
                .into_any_element()
        }
    }
}
