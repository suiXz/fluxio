//! Long lines of a diff that go on below: how tall each row is, and which row is where.

use fluxio_core::{DiffLine, LineEnding};
use gpui_kit::{
    App, Context, IndentAdjustment, IntoElement, LineFragment, LineWrapperHandle, Pixels,
    SharedString, Size, Styled, canvas, font, point, px, size,
};
use rust_i18n::t;

use super::code_selection::Folds;
use super::diff_view::{
    CRLF, DiffDocument, DiffItem, LINE_HEIGHT, MARK_WIDTH, NUMBER_WIDTH, SCROLLBAR, SplitItem,
};
use super::repo_view::RepoView;
use super::theme::code_font;
use crate::settings::DiffLayout;

/// Sizes at 100 % of the texts of a diff: the code, and the notes at the end of a line.
const CODE_TEXT: f32 = 14.0;
const NOTE_TEXT: f32 = 12.0;

/// What the heights of the rows depend on.
#[derive(Clone, PartialEq)]
struct Measured {
    layout: DiffLayout,
    width: Pixels,
    zoom: f32,
    font: SharedString,
}

/// The rows of a diff whose lines are wrapped.
pub(super) struct Wrapped {
    measured: Measured,
    /// Top of each row, then the bottom of the last one.
    tops: Vec<f32>,
    /// Width of the text of a line that ends like the others.
    text_width: Pixels,
    crlf_width: Pixels,
    no_newline_width: Pixels,
    /// Width of any plain character, when they all have the same.
    advance: Option<Pixels>,
}

impl Wrapped {
    pub(super) fn sizes(&self) -> Vec<Size<Pixels>> {
        let rows = self.tops.windows(2);
        rows.map(|row| size(px(1.), px(row[1] - row[0]))).collect()
    }

    /// Width left to the text of a line, beside the note about its end.
    pub(super) fn text_width(&self, ending: LineEnding) -> Pixels {
        let note = match ending {
            LineEnding::Lf => px(0.),
            LineEnding::CrLf => self.crlf_width,
            LineEnding::None => self.no_newline_width,
        };
        (self.text_width - note).max(px(1.))
    }

    /// How a line is cut to be drawn.
    pub(super) fn folds(&self, line: &DiffLine, cx: &App) -> Folds {
        let width = self.text_width(line.ending);
        let mut ruler = Ruler::new(&self.measured, self.advance, cx);
        let starts = ruler.folds(&line.content, width);
        Folds { width, starts }
    }
}

/// Width of a text written in the font of the code.
fn text_width(text: &str, font_name: &SharedString, size: Pixels, cx: &App) -> Pixels {
    let system = cx.text_system();
    let id = system.resolve_font(&font(font_name.clone()));
    let widths = text.chars().map(|c| system.layout_width(id, size, c));
    widths.fold(px(0.), |sum, width| sum + width)
}

/// Cuts texts written in the font of the code.
struct Ruler {
    wrapper: LineWrapperHandle,
    advance: Option<Pixels>,
}

impl Ruler {
    fn new(measured: &Measured, advance: Option<Pixels>, cx: &App) -> Self {
        let size = px(CODE_TEXT * measured.zoom);
        let wrapper = (cx.text_system()).line_wrapper(font(measured.font.clone()), size);
        Self { wrapper, advance }
    }

    /// Where the parts of a text start after the first one, to fit in a width. Most texts are not
    /// cut, which is told from their length alone.
    fn folds(&mut self, text: &str, width: Pixels) -> Vec<usize> {
        let plain = || text.bytes().all(|byte| (0x20..0x7f).contains(&byte));
        let fits = |advance: Pixels| advance * text.len() as f32 <= width;
        if self.advance.is_some_and(fits) && plain() {
            return Vec::new();
        }
        let text = [LineFragment::text(text)];
        let cuts = (self.wrapper).wrap_line(&text, width, IndentAdjustment::NoIndent);
        cuts.map(|cut| cut.ix).collect()
    }
}

impl DiffDocument {
    /// Height of a row on screen.
    pub(super) fn row_height(&self, row: usize, zoom: f32) -> f32 {
        let wrapped = self.wrapped.borrow();
        let tops = wrapped.as_ref().map(|wrapped| &wrapped.tops);
        let height = tops.and_then(|tops| Some(tops.get(row + 1)? - tops.get(row)?));
        height.unwrap_or(LINE_HEIGHT * zoom)
    }

    fn wrap(&self, measured: Measured, cx: &App) -> Wrapped {
        let zoom = measured.zoom;
        let size_of = |text: &str, size: f32| text_width(text, &measured.font, px(size * zoom), cx);
        let [narrow, wide] = ["i", "W"].map(|text| size_of(text, CODE_TEXT));
        let advance = (narrow == wide && wide > px(0.)).then_some(wide);
        let numbers = match measured.layout {
            DiffLayout::Unified => 2.0,
            DiffLayout::Split => 1.0,
        };
        let column = match measured.layout {
            DiffLayout::Unified => measured.width,
            // Less the line between both sides.
            DiffLayout::Split => (measured.width - px(1.)) / 2.,
        };
        let text_width = column - px((numbers * NUMBER_WIDTH + MARK_WIDTH) * zoom + SCROLLBAR);
        let note = |text: &str, padding: f32| size_of(text, NOTE_TEXT).ceil() + px(padding * zoom);
        let (crlf_width, no_newline_width) = (note(CRLF, 8.), note(&t!("diff.no_newline"), 16.));
        let mut ruler = Ruler::new(&measured, advance, cx);
        let mut wrapped = Wrapped {
            measured,
            tops: Vec::new(),
            text_width: text_width.floor(),
            crlf_width,
            no_newline_width,
            advance,
        };
        let mut lines = |block: usize, line: usize| {
            self.line((block, line)).map_or(1, |line| {
                let width = wrapped.text_width(line.ending);
                ruler.folds(&line.content, width).len() + 1
            })
        };
        let rows: Vec<usize> = match wrapped.measured.layout {
            DiffLayout::Unified => (self.items.iter())
                .map(|item| match *item {
                    DiffItem::Line(block, line) => lines(block, line),
                    DiffItem::Header(_) | DiffItem::End => 1,
                })
                .collect(),
            DiffLayout::Split => (self.split_items.iter())
                .map(|item| match *item {
                    SplitItem::Pair(block, old, new) => {
                        let sides = [old, new].into_iter().flatten();
                        sides.map(|line| lines(block, line)).max().unwrap_or(1)
                    }
                    SplitItem::Header(_) | SplitItem::End => 1,
                })
                .collect(),
        };
        let mut top = 0.0;
        wrapped.tops = vec![top];
        wrapped.tops.extend(rows.into_iter().map(|lines| {
            top += lines as f32 * LINE_HEIGHT * zoom;
            top
        }));
        wrapped
    }
}

impl RepoView {
    /// Computes the heights of the rows of the open diff when what they depend on has changed.
    pub(super) fn measure_diff(&self, cx: &App) {
        let Some(doc) = self.diff_document() else {
            return;
        };
        let width = self.diff_scroll.base_handle().bounds().size.width;
        let mut wrapped = doc.wrapped.borrow_mut();
        // The width is known once the list was drawn.
        if !self.diff_wrap || width <= px(0.) {
            *wrapped = None;
            return;
        }
        let wanted = Measured {
            layout: self.diff_layout(),
            width,
            zoom: self.zoom(),
            font: code_font(cx),
        };
        if wrapped.as_ref().is_none_or(|w| w.measured != wanted) {
            *wrapped = Some(doc.wrap(wanted, cx));
        }
    }

    /// Row at a height of the list, when the rows do not all have the same.
    pub(super) fn wrapped_row(&self, y: Pixels) -> Option<usize> {
        let wrapped = self.diff_document()?.wrapped.borrow();
        let tops = &wrapped.as_ref()?.tops;
        let after = tops.partition_point(|&top| px(top) <= y);
        Some(after.saturating_sub(1))
    }

    pub(super) fn diff_row_top(&self, row: usize, cx: &App) -> f32 {
        self.measure_diff(cx);
        let wrapped = self.diff_document().map(|doc| doc.wrapped.borrow());
        let wrapped = wrapped.as_ref().and_then(|wrapped| wrapped.as_ref());
        let top = wrapped.and_then(|wrapped| wrapped.tops.get(row).copied());
        top.unwrap_or(row as f32 * LINE_HEIGHT * self.zoom())
    }

    /// Puts a row at the top of the diff; `ScrollStrategy::Top` only scrolls it into view.
    pub(super) fn scroll_diff_to(&self, row: usize, cx: &App) {
        self.scroll_diff_past(row, px(0.), cx);
    }

    /// Puts a row a little above the top of the diff, or below it.
    pub(super) fn scroll_diff_past(&self, row: usize, past: Pixels, cx: &App) {
        let base = self.diff_scroll.base_handle();
        let top = px(self.diff_row_top(row, cx)) + past;
        base.set_offset(point(base.offset().x, -top.max(px(0.))));
    }

    /// The first row in sight, and how much of it is above the top of the diff.
    pub(super) fn first_diff_row(&self, cx: &App) -> (usize, Pixels) {
        self.measure_diff(cx);
        let y = -self.diff_scroll.base_handle().offset().y;
        let equal = || (y / px(LINE_HEIGHT * self.zoom())).max(0.) as usize;
        let row = self.wrapped_row(y).unwrap_or_else(equal);
        (row, y - px(self.diff_row_top(row, cx)))
    }
}

/// Draws the diff again when its width is not the one its lines were wrapped for.
pub(super) fn follow_width(view: &RepoView, cx: &Context<RepoView>) -> Option<impl IntoElement> {
    let handle = view.diff_scroll.clone();
    let drawn = handle.base_handle().bounds().size.width;
    let entity = cx.weak_entity();
    view.diff_wrap.then(|| {
        canvas(
            move |_, _, cx| {
                if handle.base_handle().bounds().size.width != drawn {
                    cx.defer(move |cx| {
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| (),
        )
        .size_0()
    })
}
