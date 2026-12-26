//! How a text is indented, to go on the same way.

/// Lines looked at: enough to tell.
const LINES: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indentation {
    pub width: usize,
    pub with_tabs: bool,
}

/// The one of most of the indented lines; four spaces when none tells.
pub fn indentation_of(text: &str) -> Indentation {
    let (mut tabs, mut spaces) = (0, 0);
    // Lines indented by a step of 2 and of 4 more than the line before.
    let mut steps = [0; 2];
    let mut before = 0;
    for line in text.lines().take(LINES).filter(|l| !l.trim().is_empty()) {
        let width = line.len() - line.trim_start_matches(' ').len();
        match line.starts_with('\t') {
            true => tabs += 1,
            false if width > 0 => spaces += 1,
            false => {}
        }
        match width.saturating_sub(before) {
            2 => steps[0] += 1,
            4 => steps[1] += 1,
            _ => {}
        }
        before = width;
    }
    let with_tabs = tabs > spaces;
    let is_narrow = !with_tabs && steps[0] > steps[1];
    Indentation {
        width: if is_narrow { 2 } else { 4 },
        with_tabs,
    }
}
