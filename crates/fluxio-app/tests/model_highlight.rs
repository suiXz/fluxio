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
