use fluxio_app::ui::highlight::{highlight_lines, language_for};

#[test]
fn languages_by_extension() {
    assert_eq!(language_for("src/app.php"), Some("php"));
    assert_eq!(language_for("templates/base.html.twig"), Some("html"));
    assert_eq!(language_for("config/services.yaml"), Some("yaml"));
    assert_eq!(language_for("assets/app.ts"), Some("typescript"));
    assert_eq!(language_for("LICENSE"), None);
    assert_eq!(language_for("notes.unknown"), None);
}

#[test]
fn languages_by_file_name() {
    assert_eq!(language_for("Makefile"), Some("make"));
    assert_eq!(language_for("lib/CMakeLists.txt"), Some("cmake"));
    assert_eq!(language_for("notes.txt"), None);
    assert_eq!(language_for("Gemfile"), Some("ruby"));
    assert_eq!(language_for("composer.lock"), Some("json"));
    assert_eq!(language_for("Cargo.lock"), Some("toml"));
    assert_eq!(language_for("conf.d/LICENSE"), None);
    assert_eq!(language_for("App.VUE"), Some("html"));
}

/// A language missing from the Cargo features would silently give plain text.
#[test]
fn every_language_is_colored() {
    let samples = [
        ("a.astro", "<p class=\"a\">b</p>"),
        ("a.c", "int main(void) { return 0; }"),
        ("a.cmake", "set(NAME \"value\")"),
        ("a.cpp", "class A { public: int x = 1; };"),
        ("a.cs", "public class A { int x = 1; }"),
        ("a.css", "a { color: red; }"),
        ("a.diff", "+added"),
        ("a.ejs", "<% if (a) { %>"),
        ("a.erb", "<%= name %>"),
        ("a.ex", "def hello, do: \"hi\""),
        ("a.go", "func main() { return }"),
        ("a.graphql", "type User { id: ID! }"),
        ("a.html", "<p class=\"a\">b</p>"),
        ("a.java", "public class A { int x = 1; }"),
        ("a.js", "const a = 'b';"),
        ("a.json", "{\"a\": 1}"),
        ("a.jsx", "const a = <p>b</p>;"),
        ("a.kt", "fun main() { val a = \"b\" }"),
        ("a.lua", "local a = \"b\""),
        ("a.md", "# Title"),
        ("a.mk", "all: build"),
        ("a.phtml", "<?php $a = 'b';"),
        ("a.proto", "message A { string b = 1; }"),
        ("a.py", "def a(): return 'b'"),
        ("a.rb", "def a; 'b'; end"),
        ("a.rs", "fn main() {}"),
        ("a.scala", "object A { val b = \"c\" }"),
        ("a.sh", "if true; then echo \"a\"; fi"),
        ("a.sql", "SELECT a FROM b;"),
        ("a.svelte", "<p class=\"a\">b</p>"),
        ("a.swift", "let a = \"b\""),
        ("a.toml", "a = \"b\""),
        ("a.ts", "const a: string = 'b';"),
        ("a.tsx", "const a = <p>b</p>;"),
        ("a.vue", "<p class=\"a\">b</p>"),
        ("a.xml", "<a b=\"c\">d</a>"),
        ("a.yaml", "a: \"b\""),
        ("a.zig", "const a = 1;"),
    ];
    let plain: Vec<_> = samples
        .iter()
        .filter(|(path, line)| {
            language_for(path).is_none_or(|language| {
                let styles = highlight_lines(language, &[line], true);
                !styles[0].iter().any(|(_, style)| style.color.is_some())
            })
        })
        .map(|(path, _)| path)
        .collect();
    assert!(plain.is_empty(), "shown as plain text: {plain:?}");
}

#[test]
fn php_lines_get_highlights_per_line() {
    let styles = highlight_lines("php", &["<?php", "$format = 'd/m/Y';"], true);
    assert_eq!(styles.len(), 2);
    assert!(
        styles[1]
            .iter()
            .all(|(range, _)| range.end <= "$format = 'd/m/Y';".len())
    );
    assert!(!styles[1].is_empty());
}

#[test]
fn very_long_diffs_are_not_highlighted() {
    use fluxio_app::ui::diff_view::DiffDocument;
    use fluxio_core::{DiffLine, FileDiff, Hunk, LineEnding, LineKind};
    let lines: Vec<DiffLine> = (0..6_000)
        .map(|i| DiffLine {
            kind: LineKind::Added,
            old_line: None,
            new_line: Some(i + 1),
            content: format!("$x{i} = {i};"),
            ending: LineEnding::Lf,
        })
        .collect();
    let diff = FileDiff {
        path: "big.php".into(),
        old_path: None,
        is_binary: false,
        lfs: None,
        hunks: vec![Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 6_000,
            lines,
        }],
        gaps: Vec::new(),
    };
    let document = DiffDocument::new(diff, true);
    assert!(document.highlights[0].iter().all(Vec::is_empty));
}

#[test]
fn a_style_spanning_lines_is_split_per_line() {
    let styles = highlight_lines("php", &["<?php", "/* start", "end */", "$x = 1;"], true);
    assert!(!styles[1].is_empty() && !styles[2].is_empty());
    assert!(
        styles[2]
            .iter()
            .all(|(range, _)| range.end <= "end */".len())
    );
}

#[test]
fn a_php_hunk_without_its_opening_tag_is_highlighted() {
    let hunk = ["// line 2", "$format = 'd/m/Y';", "return $format;"];
    let whole = [
        "<?php",
        "// line 2",
        "$format = 'd/m/Y';",
        "return $format;",
    ];
    let styles = highlight_lines("php", &hunk, true);
    assert!(styles[0].iter().any(|(_, style)| style.color.is_some()));
    assert_eq!(styles, highlight_lines("php", &whole, true)[1..]);
}

#[test]
fn a_php_hunk_closing_its_tag_is_highlighted() {
    let hunk = ["$x = 1;", "?>", "<p class=\"a\">b</p>", "<?php", "$y = 2;"];
    let whole = [&["<?php"], &hunk[..]].concat();
    let styles = highlight_lines("php", &hunk, true);
    assert!(!styles[0].is_empty() && !styles[4].is_empty());
    assert_eq!(styles, highlight_lines("php", &whole, true)[1..]);
}

#[test]
fn html_in_a_php_file_is_not_read_as_php() {
    let html = ["<p class=\"a\">if 12</p>", "<b>return</b>"];
    let mixed = [&html[..], &["<?php", "$x = 1;"]].concat();
    let expected = highlight_lines("html", &html, true);
    assert!(!expected[0].is_empty());
    assert_eq!(highlight_lines("php", &html, true), expected);
    let styles = highlight_lines("php", &mixed, true);
    assert_eq!(styles[..2], expected);
    assert!(!styles[3].is_empty());
}

#[test]
fn an_xml_declaration_in_a_php_string_is_not_an_opening_tag() {
    let hunk = ["$xml = '<?xml version=\"1.0\"?>';", "$x = 1;"];
    let whole = [&["<?php"], &hunk[..]].concat();
    assert_eq!(
        highlight_lines("php", &hunk, true),
        highlight_lines("php", &whole, true)[1..]
    );
}

#[test]
fn a_text_is_highlighted_the_same_after_another_one() {
    let texts: [(&str, &[&str]); 5] = [
        ("php", &["$a = 'b';", "/* open", "still open"]),
        ("php", &["return 12;"]),
        (
            "php",
            &["<style>a { color: red; }</style>", "<?php", "$x = 1;"],
        ),
        ("php", &["<p class=\"a\">if 12</p>"]),
        ("markdown", &["# Title", "", "```", "code"]),
    ];
    // A new thread starts without any highlighter to reuse.
    let alone = texts.map(|(language, lines)| {
        std::thread::spawn(move || highlight_lines(language, lines, true))
            .join()
            .unwrap()
    });
    for _ in 0..2 {
        for (i, (language, lines)) in texts.iter().enumerate() {
            assert_eq!(
                highlight_lines(language, lines, true),
                alone[i],
                "{lines:?}"
            );
        }
    }
}
