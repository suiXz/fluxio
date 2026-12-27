use std::collections::HashSet;

use fluxio_app::settings::SkinName;
use fluxio_app::ui::icons;
use fluxio_app::ui::signs::Sign;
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

#[test]
fn each_theme_draws_every_sign_its_own_way() {
    for sign in Sign::ALL {
        let drawings = SkinName::ALL.map(|name| {
            let path = sign.path(name.skin().signs);
            let drawing = icons::AppAssets.load(&path).unwrap();
            drawing.unwrap_or_else(|| panic!("{path} is not bundled"))
        });
        let distinct: HashSet<_> = drawings.iter().collect();
        assert_eq!(distinct.len(), drawings.len(), "{sign:?}");
    }
    let listed = icons::AppAssets.list("signs/").unwrap();
    assert_eq!(listed.len(), Sign::ALL.len() * SkinName::ALL.len());
}

#[test]
fn signs_are_drawn_never_typed() {
    let views = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    for entry in std::fs::read_dir(views).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none() {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        let mut typed = code.contains(['✕', '×', '⇄', '▾', '▸']);
        typed |= ["+", "−", "–", "✓", "↑", "↓", "!"]
            .iter()
            .any(|sign| code.contains(&format!(".child(\"{sign}\")")));
        assert!(!typed, "{} types a sign: use Sign", path.display());
    }
}
