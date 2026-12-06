use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Once;

use gpui_kit::HighlightStyle;
use gpui_kit::component::Rope;
use gpui_kit::component::highlighter::{HighlightTheme, LanguageRegistry, SyntaxHighlighter};

/// Tree-sitter language for a file, from its name or extension; `None` means plain text.
pub fn language_for(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next()?.to_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return Some("make"),
        "cmakelists.txt" => return Some("cmake"),
        "gemfile" | "rakefile" => return Some("ruby"),
        "composer.lock" => return Some("json"),
        "cargo.lock" => return Some("toml"),
        _ => {}
    }
    let (_, extension) = name.rsplit_once('.')?;
    Some(match extension {
        "astro" => "astro",
        "sh" | "bash" | "zsh" | "bashrc" | "zshrc" | "env" => "bash",
        "c" | "h" => "c",
        "cmake" => "cmake",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "css" | "scss" | "less" => "css",
        "diff" | "patch" => "diff",
        "ejs" => "ejs",
        "ex" | "exs" => "elixir",
        "erb" => "erb",
        "go" => "go",
        "graphql" | "gql" => "graphql",
        // Close enough to HTML for their tags, attributes and embedded scripts.
        "html" | "htm" | "twig" | "vue" | "xml" | "svg" => "html",
        "java" => "java",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "json" | "jsonc" => "json",
        "kt" | "kts" => "kotlin",
        "lua" => "lua",
        "mk" => "make",
        "md" | "markdown" | "mdx" => "markdown",
        "php" | "phtml" => "php",
        "proto" => "proto",
        "py" | "pyi" => "python",
        "rb" | "rake" | "gemspec" => "ruby",
        "rs" => "rust",
        "scala" | "sbt" => "scala",
        "sql" => "sql",
        "svelte" => "svelte",
        "swift" => "swift",
        "toml" => "toml",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "yml" | "yaml" => "yaml",
        "zig" => "zig",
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

/// Gives colors to the languages that GPUI Kit ships with no query, or with half of one (TSX).
fn complete_languages() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let registry = LanguageRegistry::singleton();
        let set = |name: &str, highlights: String| {
            if let Some(mut config) = registry.language(name) {
                config.highlights = highlights.into();
                registry.register(name, &config);
            }
        };
        set("csharp", tree_sitter_c_sharp::HIGHLIGHTS_QUERY.into());
        set("cmake", tree_sitter_cmake::HIGHLIGHTS_QUERY.into());
        set("swift", tree_sitter_swift::HIGHLIGHTS_QUERY.into());
        set("graphql", include_str!("queries/graphql.scm").into());
        set("proto", include_str!("queries/proto.scm").into());
        if let Some(typescript) = registry.language("typescript") {
            let jsx = include_str!("queries/jsx.scm");
            set("tsx", format!("{}\n{jsx}", typescript.highlights));
        }
    });
}

thread_local! {
    /// Building a highlighter compiles its query (20 ms for PHP), so each thread keeps its own.
    static HIGHLIGHTERS: RefCell<HashMap<String, SyntaxHighlighter>> = RefCell::default();
}

/// Highlight ranges of each line, computed on the lines joined as one text.
pub fn highlight_lines(language: &str, lines: &[&str], dark: bool) -> Vec<LineHighlights> {
    complete_languages();
    let mut text = lines.join("\n");
    // Markdown only sees a heading once its line is ended.
    text.push('\n');
    // The PHP grammar reads everything before an opening tag as HTML.
    let prefix = if language == "php" && starts_in_php(&text) {
        "<?php\n"
    } else {
        ""
    };
    text.insert_str(0, prefix);
    let theme = if dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let styles = HIGHLIGHTERS.with_borrow_mut(|highlighters| {
        let highlighter = highlighters
            .entry(language.to_owned())
            .or_insert_with(|| SyntaxHighlighter::new(language));
        highlighter.update(None, &Rope::from(text.as_str()), None);
        highlighter.styles(&(0..text.len()), &*theme)
    });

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
