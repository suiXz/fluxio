use std::ops::Range;

use gpui_kit::HighlightStyle;
use gpui_kit::component::Rope;
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};

/// Tree-sitter language for a file, from its extension; `None` means plain text.
pub fn language_for(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_lowercase())?;
    Some(match extension.as_str() {
        "php" => "php",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "tsx" => "tsx",
        "yml" | "yaml" => "yaml",
        "css" | "scss" => "css",
        "sql" => "sql",
        "md" => "markdown",
        "sh" | "bash" | "zsh" => "bash",
        "rs" => "rust",
        "html" | "htm" | "twig" => "html",
        "toml" => "toml",
        "json" => "json",
        _ => return None,
    })
}

/// Highlighted byte ranges of one line.
pub type LineHighlights = Vec<(Range<usize>, HighlightStyle)>;

/// Whether PHP lines cut from a file start inside PHP code, guessed from the first tag they contain.
fn starts_in_php(text: &str) -> bool {
    let opening = ["<?php", "<?="].iter().filter_map(|t| text.find(t)).min();
    match (opening, text.find("?>")) {
        (Some(opening), Some(closing)) => closing < opening,
        (Some(_), None) => false,
        (None, Some(_)) => true,
        (None, None) => !text
            .trim_start()
            .strip_prefix('<')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_alphabetic() || "/!".contains(c))),
    }
}

/// Highlight ranges of each line, computed on the lines joined as one text.
pub fn highlight_lines(language: &str, lines: &[&str], dark: bool) -> Vec<LineHighlights> {
    let mut text = lines.join("\n");
    // The PHP grammar reads everything before an opening tag as HTML.
    let prefix = if language == "php" && starts_in_php(&text) {
        "<?php\n"
    } else {
        ""
    };
    text.insert_str(0, prefix);
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from(text.as_str()), None);
    let theme = if dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let styles = highlighter.styles(&(0..text.len()), &*theme);

    // Styles are sorted and do not overlap: one cursor walks them once.
    let mut result = Vec::with_capacity(lines.len());
    let mut first = 0;
    let mut start = prefix.len();
    for line in lines {
        let end = start + line.len();
        while first < styles.len() && styles[first].0.end <= start {
            first += 1;
        }
        let line_styles = styles[first..]
            .iter()
            .take_while(|(range, _)| range.start < end)
            .map(|(range, style)| {
                (
                    range.start.max(start) - start..range.end.min(end) - start,
                    *style,
                )
            })
            .filter(|(range, _)| !range.is_empty())
            .collect();
        result.push(line_styles);
        start = end + 1;
    }
    result
}
