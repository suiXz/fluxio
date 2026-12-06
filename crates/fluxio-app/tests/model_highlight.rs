use fluxio_app::ui::highlight::{highlight_lines, language_for};

#[test]
fn languages_by_extension() {
    assert_eq!(language_for("src/app.php"), Some("php"));
    assert_eq!(language_for("templates/base.html.twig"), Some("html"));
    assert_eq!(language_for("config/services.yaml"), Some("yaml"));
    assert_eq!(language_for("assets/app.ts"), Some("typescript"));
    assert_eq!(language_for("Makefile"), None);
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
        hunks: vec![Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 6_000,
            lines,
        }],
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
