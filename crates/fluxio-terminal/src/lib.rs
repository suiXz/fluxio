//! A terminal without its drawing: a shell, its keys and its screen.

mod keys;
mod screen;
mod shell;
mod terminal;

pub use keys::{Button, Key, Modifiers, Mouse};
pub use screen::{Colors, Cursor, CursorShape, Rgb, Screen, Span, Style};
pub use shell::Shell;
pub use terminal::{News, Pick, Spot, Terminal};
