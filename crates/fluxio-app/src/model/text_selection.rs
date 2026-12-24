//! Text selected with the mouse over the rows of a diff or a blame.

use std::ops::Range;

/// A column of text; a selection stays in the one it started in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Unified,
    Old,
    New,
    Blame,
}

/// A place in the text: a row, then a byte of its line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPoint {
    pub row: usize,
    pub offset: usize,
}

impl TextPoint {
    pub fn new(row: usize, offset: usize) -> Self {
        Self { row, offset }
    }
}

/// What one more click selects, and what a drag then extends by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Line,
}

impl Unit {
    pub fn of_clicks(count: usize) -> Self {
        match count {
            0 | 1 => Unit::Character,
            2 => Unit::Word,
            _ => Unit::Line,
        }
    }

    /// Bytes of the line taken by a click at `offset`.
    fn around(self, line: &str, offset: usize) -> Range<usize> {
        match self {
            Unit::Character => offset..offset,
            Unit::Word => word_at(line, offset),
            Unit::Line => 0..line.len(),
        }
    }
}

/// From where the button was pressed to where the pointer is, either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSelection {
    pane: Pane,
    unit: Unit,
    anchor: (TextPoint, TextPoint),
    head: (TextPoint, TextPoint),
}

impl TextSelection {
    /// Starts at `point`, whose row reads `line`.
    pub fn start(pane: Pane, point: TextPoint, unit: Unit, line: &str) -> Self {
        let place = around(unit, point, line);
        Self {
            pane,
            unit,
            anchor: place,
            head: place,
        }
    }

    /// Everything, down to the end of the last row, which reads `last_line`.
    pub fn all(pane: Pane, last_row: usize, last_line: &str) -> Self {
        let (start, end) = (
            TextPoint::default(),
            TextPoint::new(last_row, last_line.len()),
        );
        Self {
            pane,
            unit: Unit::Character,
            anchor: (start, start),
            head: (end, end),
        }
    }

    /// Moves the end that follows the pointer to `point`, whose row reads `line`.
    pub fn extend(&mut self, point: TextPoint, line: &str) {
        self.head = around(self.unit, point, line);
    }

    pub fn pane(&self) -> Pane {
        self.pane
    }

    pub fn is_empty(&self) -> bool {
        let (start, end) = self.bounds();
        start == end
    }

    fn bounds(&self) -> (TextPoint, TextPoint) {
        (
            self.anchor.0.min(self.head.0),
            self.anchor.1.max(self.head.1),
        )
    }

    /// Selected bytes of a row whose line has `len` bytes; empty for a blank line inside the selection.
    pub fn on_row(&self, row: usize, len: usize) -> Option<Range<usize>> {
        let (start, end) = self.bounds();
        if self.is_empty() || row < start.row || row > end.row {
            return None;
        }
        let from = if row == start.row { start.offset } else { 0 };
        let to = if row == end.row { end.offset } else { len };
        let to = to.min(len);
        Some(from.min(to)..to)
    }

    /// The selected text; `line` reads a row, or nothing when it has no text of its own.
    pub fn text<'a>(&self, line: impl Fn(usize) -> Option<&'a str>) -> String {
        let (start, end) = self.bounds();
        let parts = (start.row..=end.row).filter_map(|row| {
            let line = line(row)?;
            line.get(self.on_row(row, line.len())?)
        });
        parts.collect::<Vec<_>>().join("\n")
    }
}

fn around(unit: Unit, point: TextPoint, line: &str) -> (TextPoint, TextPoint) {
    let range = unit.around(line, point.offset);
    (
        TextPoint::new(point.row, range.start),
        TextPoint::new(point.row, range.end),
    )
}

/// The word at a byte of the line, or the run of spaces, or the sign alone.
fn word_at(line: &str, offset: usize) -> Range<usize> {
    #[derive(PartialEq)]
    enum Kind {
        Word,
        Space,
        Sign,
    }
    let kind = |c: char| match c {
        c if c.is_alphanumeric() || c == '_' => Kind::Word,
        c if c.is_whitespace() => Kind::Space,
        _ => Kind::Sign,
    };
    // Past the end of the line, its last word.
    let Some((at, found)) = line.char_indices().take_while(|(i, _)| *i <= offset).last() else {
        return 0..0;
    };
    let wanted = kind(found);
    if wanted == Kind::Sign {
        return at..at + found.len_utf8();
    }
    let before = line[..at].char_indices().rev();
    let start = before
        .take_while(|(_, c)| kind(*c) == wanted)
        .last()
        .map_or(at, |(i, _)| i);
    let after = line[at..].char_indices();
    let end = after
        .take_while(|(_, c)| kind(*c) == wanted)
        .last()
        .map_or(at, |(i, c)| at + i + c.len_utf8());
    start..end
}
