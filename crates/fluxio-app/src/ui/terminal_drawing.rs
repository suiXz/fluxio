//! Draws the cells of a terminal, in the colors of the theme.

use fluxio_terminal::{Colors, Cursor, CursorShape, Rgb, Screen, Span, Style};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, DispatchPhase, ElementInputHandler, Entity, Font,
    FontStyle, FontWeight, Hsla, IntoElement, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba,
    ShapedLine, SharedString, Size, StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window,
    black, canvas, fill, font, outline, point, prelude::*, px, size,
};

use super::BASE_REM;
use super::terminal_view::{Layout, TerminalView};
use super::theme::code_font;

/// At 100 % zoom.
const TEXT: f32 = 12.0;
const ROW: f32 = 18.0;
/// The line of a cursor that is not a block.
const CURSOR_LINE: f32 = 2.0;
/// The line under a text, or through it.
const LINE: f32 = 1.0;

/// Black, red, green, yellow, blue, magenta, cyan and white, then the same, bright. They all can be
/// read on the background of a light theme: "white" is a gray there.
const LIGHT: [u32; 16] = [
    0x24292f, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781, 0x57606a,
    0xa40e26, 0x1a7f37, 0x9a6700, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
];
const DARK: [u32; 16] = [
    0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4, 0x6e7681,
    0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xffffff,
];

/// The background of a terminal, a little darker than the graph.
pub(super) fn paper(cx: &App) -> Hsla {
    let theme = cx.theme();
    let shade = if theme.is_dark() { 0.22 } else { 0.03 };
    theme.background.blend(black().opacity(shade))
}

/// What the programs of a terminal are drawn with.
pub(super) fn colors(cx: &App) -> Colors {
    let theme = cx.theme();
    let named = if theme.is_dark() { DARK } else { LIGHT };
    Colors {
        text: bytes(theme.foreground),
        background: bytes(paper(cx)),
        named: named.map(|color| {
            let [_, red, green, blue] = color.to_be_bytes();
            [red, green, blue]
        }),
    }
}

fn bytes(color: Hsla) -> Rgb {
    let color = Rgba::from(color);
    [color.r, color.g, color.b].map(|part| (part * 255.0).round() as u8)
}

fn hsla([red, green, blue]: Rgb) -> Hsla {
    let part = |part: u8| f32::from(part) / 255.0;
    Rgba {
        r: part(red),
        g: part(green),
        b: part(blue),
        a: 1.0,
    }
    .into()
}

/// What is ready to draw.
struct Frame {
    layout: Layout,
    screen: Screen,
    spans: Vec<(Point<Pixels>, ShapedLine)>,
    /// The letter in the color of the paper, for a cursor that covers it.
    covered: Option<ShapedLine>,
    composed: Option<ShapedLine>,
}

/// The cells, over the whole place.
pub(super) fn render(view: Entity<TerminalView>) -> impl IntoElement {
    let painted = view.clone();
    canvas(
        move |bounds, window, cx| prepare(&view, bounds, window, cx),
        move |bounds, frame, window, cx| {
            follow_mouse(&painted, window);
            let focus = painted.read(cx).focus.clone();
            let has_keyboard = focus.is_focused(window) && window.is_window_active();
            let input = ElementInputHandler::new(bounds, painted);
            window.handle_input(&focus, input, cx);
            if let Some(frame) = frame {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint(&frame, has_keyboard, window, cx)
                });
            }
        },
    )
    .size_full()
}

fn cell_of(font: &Font, text_size: Pixels, window: &Window) -> Size<Pixels> {
    let text = window.text_system();
    let id = text.resolve_font(font);
    let width = text.advance(id, text_size, 'm').map(|size| size.width);
    let width = width.unwrap_or(text_size * 0.6);
    let row = (window.rem_size() * (ROW / BASE_REM)).round();
    size(width, row)
}

fn prepare(
    view: &Entity<TerminalView>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Frame> {
    let text_size = window.rem_size() * (TEXT / BASE_REM);
    let font = font(code_font(cx));
    let layout = Layout {
        bounds,
        cell: cell_of(&font, text_size, window),
    };
    let screen = view.update(cx, |view, cx| view.fit(layout, cx))?;
    let composed = view.read(cx).composed().to_owned();
    let drawn = |text: &str, style: &Style, width: usize, window: &Window| {
        let run = run_of(text, style, &font);
        // Only what is one cell wide each is kept in step.
        let step = (text.chars().count() == width).then_some(layout.cell.width);
        let text = SharedString::from(text.to_owned());
        window
            .text_system()
            .shape_line(text, text_size, &[run], step)
    };
    let mut spans = Vec::new();
    for (row, texts) in screen.rows.iter().enumerate() {
        for span in texts
            .iter()
            .filter(|span| !span.text.trim().is_empty() || has_line(span))
        {
            let line = drawn(&span.text, &span.style, span.width, window);
            spans.push((corner(&layout, span.column, row), line));
        }
    }
    let on_ink = Style {
        color: colors(cx).background,
        background: None,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        selected: false,
    };
    let covered = screen.cursor.and_then(|cursor| {
        let letter = letter_at(&screen, cursor)?;
        Some(drawn(&letter, &on_ink, cursor.width, window))
    });
    let composed = (!composed.is_empty()).then(|| drawn(&composed, &on_ink, 0, window));
    Some(Frame {
        layout,
        screen,
        spans,
        covered,
        composed,
    })
}

fn has_line(span: &Span) -> bool {
    span.style.underline || span.style.strike
}

/// The text of the cell under the cursor.
fn letter_at(screen: &Screen, cursor: Cursor) -> Option<String> {
    let mut spans = screen.rows.get(cursor.row)?.iter();
    let span =
        spans.find(|span| (span.column..span.column + span.width).contains(&cursor.column))?;
    match span.text.chars().count() == span.width {
        true => Some(
            span.text
                .chars()
                .nth(cursor.column - span.column)?
                .to_string(),
        ),
        false => Some(span.text.clone()),
    }
}

fn run_of(text: &str, style: &Style, font: &Font) -> TextRun {
    let color = hsla(style.color);
    let mut font = font.clone();
    if style.bold {
        font.weight = FontWeight::BOLD;
    }
    if style.italic {
        font.style = FontStyle::Italic;
    }
    TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: style.underline.then_some(UnderlineStyle {
            thickness: px(LINE),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: style.strike.then_some(StrikethroughStyle {
            thickness: px(LINE),
            color: Some(color),
        }),
    }
}

fn corner(layout: &Layout, column: usize, row: usize) -> Point<Pixels> {
    let place = point(
        layout.cell.width * column as f32,
        layout.cell.height * row as f32,
    );
    layout.bounds.origin + place
}

/// The place of some cells of a row.
fn cells(layout: &Layout, column: usize, row: usize, width: usize) -> Bounds<Pixels> {
    let taken = size(layout.cell.width * width as f32, layout.cell.height);
    Bounds::new(corner(layout, column, row), taken)
}

fn paint(frame: &Frame, has_keyboard: bool, window: &mut Window, cx: &mut App) {
    let layout = &frame.layout;
    let selection = cx.theme().selection;
    for (row, spans) in frame.screen.rows.iter().enumerate() {
        for span in spans {
            let place = cells(layout, span.column, row, span.width);
            if let Some(background) = span.style.background {
                window.paint_quad(fill(place, hsla(background)));
            }
            if span.style.selected {
                window.paint_quad(fill(place, selection));
            }
        }
    }
    let write = |at: Point<Pixels>, line: &ShapedLine, window: &mut Window, cx: &mut App| {
        // A letter without a font is left out.
        let _ = line.paint(at, layout.cell.height, TextAlign::Left, None, window, cx);
    };
    for (at, line) in &frame.spans {
        write(*at, line, window, cx);
    }
    let Some(cursor) = frame.screen.cursor else {
        return;
    };
    let ink = cx.theme().foreground;
    let mut place = cells(layout, cursor.column, cursor.row, cursor.width);
    if let Some(composed) = &frame.composed {
        place.size.width = composed.width;
        window.paint_quad(fill(place, ink));
        return write(place.origin, composed, window, cx);
    }
    if !has_keyboard {
        return window.paint_quad(outline(place, ink, BorderStyle::Solid));
    }
    match cursor.shape {
        CursorShape::Block => {}
        CursorShape::Beam => place.size.width = px(CURSOR_LINE),
        CursorShape::Underline => {
            place.origin.y = place.bottom() - px(CURSOR_LINE);
            place.size.height = px(CURSOR_LINE);
        }
    }
    window.paint_quad(fill(place, ink));
    if let (CursorShape::Block, Some(letter)) = (cursor.shape, &frame.covered) {
        write(place.origin, letter, window, cx);
    }
}

/// Follows the mouse out of the terminal too, while its button is held.
fn follow_mouse(view: &Entity<TerminalView>, window: &mut Window) {
    let moved = view.downgrade();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            let _ = moved.update(cx, |view, cx| view.on_mouse_move(event, cx));
        }
    });
    let released = view.downgrade();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            let _ = released.update(cx, |view, cx| view.on_mouse_up(event, cx));
        }
    });
}
