use fluxio_app::ui::icons;
use gpui_kit::AssetSource;

#[test]
fn icons_in_use_are_bundled() {
    for icon in icons::ALL {
        let path = icon.path();
        let bundled = icons::AppAssets.load(&path).unwrap();
        assert!(bundled.is_some(), "{path} is not bundled");
    }
}

#[test]
fn boxes_and_round_marks_are_drawn_never_typed() {
    let views = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    for entry in std::fs::read_dir(views).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap() == "marks.rs" || path.extension().is_none() {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        let typed = code.contains(['☑', '☐', '⊟', '◉', '○']);
        assert!(!typed, "{} types a mark: use Mark", path.display());
    }
}
