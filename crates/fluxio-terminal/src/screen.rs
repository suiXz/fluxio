use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors as Changed;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{self, Color, NamedColor};

/// Red, green, blue.
pub type Rgb = [u8; 3];

/// The colors of a theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    pub text: Rgb,
    pub background: Rgb,
    /// Black, red, green, yellow, blue, magenta, cyan and white, then the same, bright.
    pub named: [Rgb; 16],
}

impl Colors {
    /// A color by its number, as programs ask for it.
    pub(crate) fn numbered(&self, number: usize) -> Rgb {
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        match number {
            0..=15 => self.named[number],
            16..=231 => {
                let at = number - 16;
                [at / 36, at / 6 % 6, at % 6].map(|level| LEVELS[level])
            }
            232..=255 => [(8 + 10 * (number - 232)) as u8; 3],
            _ if number == NamedColor::Background as usize => self.background,
            259..=266 => faded(self.named[number - 259], self.background),
            _ if number == NamedColor::DimForeground as usize => faded(self.text, self.background),
            _ => self.text,
        }
    }

    fn shown(&self, color: Color, changed: &Changed) -> Rgb {
        let number = match color {
            Color::Spec(color) => return [color.r, color.g, color.b],
            Color::Named(name) => name as usize,
            Color::Indexed(number) => number.into(),
        };
        let changed = changed[number].map(|color| [color.r, color.g, color.b]);
        changed.unwrap_or_else(|| self.numbered(number))
    }
}

/// Halfway to the background, for faint text.
fn faded(color: Rgb, background: Rgb) -> Rgb {
    std::array::from_fn(|at| ((u16::from(color[at]) * 3 + u16::from(background[at]) * 2) / 5) as u8)
}

/// How a piece of text looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub color: Rgb,
    /// None is the background of the terminal.
    pub background: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub selected: bool,
}

/// Text of one row that looks the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub column: usize,
    /// In cells: an emoji takes two.
    pub width: usize,
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub column: usize,
    pub row: usize,
    pub width: usize,
    pub shape: CursorShape,
}

impl Cursor {
    pub(crate) fn of<T: EventListener>(term: &Term<T>) -> Option<Self> {
        let cursor = term.renderable_content().cursor;
        let shape = match cursor.shape {
            ansi::CursorShape::Hidden => return None,
            ansi::CursorShape::Underline => CursorShape::Underline,
            ansi::CursorShape::Beam => CursorShape::Beam,
            ansi::CursorShape::Block | ansi::CursorShape::HollowBlock => CursorShape::Block,
        };
        let row = cursor.point.line.0 + term.grid().display_offset() as i32;
        let row = usize::try_from(row).ok();
        let wide = term.grid()[cursor.point].flags.contains(Flags::WIDE_CHAR);
        Some(Self {
            column: cursor.point.column.0,
            row: row.filter(|row| *row < term.screen_lines())?,
            width: if wide { 2 } else { 1 },
            shape,
        })
    }
}

/// What a terminal shows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub columns: usize,
    pub rows: Vec<Vec<Span>>,
    /// None when hidden, or out of view.
    pub cursor: Option<Cursor>,
    /// Lines above the screen.
    pub history: usize,
    /// How far up it is scrolled, in lines.
    pub scrolled: usize,
}

impl Screen {
    pub(crate) fn of<T: EventListener>(term: &Term<T>, colors: &Colors) -> Self {
        let content = term.renderable_content();
        let scrolled = content.display_offset;
        let (selection, changed) = (content.selection, content.colors);
        let mut rows = vec![Vec::<Span>::new(); term.screen_lines()];
        for cell in content.display_iter {
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if cell.flags.intersects(spacer) {
                continue;
            }
            let selected = selection.is_some_and(|range| range.contains(cell.point));
            let style = style(cell.cell, selected, colors, changed);
            let row = usize::try_from(cell.point.line.0 + scrolled as i32);
            let Some(row) = row.ok().and_then(|row| rows.get_mut(row)) else {
                continue;
            };
            add(row, cell.point.column.0, cell.cell, style);
        }
        for row in &mut rows {
            row.retain(|span| !is_empty(span));
        }
        Self {
            columns: term.columns(),
            cursor: Cursor::of(term),
            rows,
            history: term.history_size(),
            scrolled,
        }
    }

    /// The text of each row, for the tests and for screen readers.
    pub fn text(&self) -> Vec<String> {
        let row = |spans: &Vec<Span>| {
            let mut text = String::new();
            let mut column = 0;
            for span in spans {
                text.extend(std::iter::repeat_n(' ', span.column - column));
                text.push_str(&span.text);
                column = span.column + span.width;
            }
            text.trim_end().to_owned()
        };
        self.rows.iter().map(row).collect()
    }
}

fn style(cell: &Cell, selected: bool, colors: &Colors, changed: &Changed) -> Style {
    let flags = cell.flags;
    let mut color = colors.shown(cell.fg, changed);
    let mut background = match cell.bg {
        Color::Named(NamedColor::Background) => None,
        other => Some(colors.shown(other, changed)),
    };
    if flags.contains(Flags::DIM) {
        color = faded(color, background.unwrap_or(colors.background));
    }
    if flags.contains(Flags::INVERSE) {
        let behind = background.unwrap_or(colors.background);
        background = Some(color);
        color = behind;
    }
    if flags.contains(Flags::HIDDEN) {
        color = background.unwrap_or(colors.background);
    }
    Style {
        color,
        background,
        bold: flags.contains(Flags::BOLD),
        italic: flags.contains(Flags::ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strike: flags.contains(Flags::STRIKEOUT),
        selected,
    }
}

/// Adds a cell to its row; what is not one plain character wide stands alone, to stay in its column.
fn add(row: &mut Vec<Span>, column: usize, cell: &Cell, style: Style) {
    let marks = cell.zerowidth().unwrap_or_default();
    let width = if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let letter = if cell.c.is_control() { ' ' } else { cell.c };
    let plain = width == 1 && marks.is_empty();
    if let Some(last) = row.last_mut()
        && plain
        && last.style == style
        && last.column + last.width == column
        && last.text.chars().count() == last.width
    {
        last.text.push(letter);
        last.width += 1;
        return;
    }
    let text = std::iter::once(letter)
        .chain(marks.iter().copied())
        .collect();
    row.push(Span {
        column,
        width,
        text,
        style,
    });
}

/// Nothing to draw.
fn is_empty(span: &Span) -> bool {
    let style = span.style;
    let bare = style.background.is_none() && !style.selected && !style.underline && !style.strike;
    bare && span.text.bytes().all(|byte| byte == b' ')
}

/// Whether the wheel moves inside the program, like in `less`, rather than in the history.
pub(crate) fn wheel_is_arrows(mode: TermMode) -> bool {
    mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
}
