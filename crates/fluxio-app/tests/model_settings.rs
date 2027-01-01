use std::path::{Path, PathBuf};

use fluxio_app::model::column_widths::{ColumnWidths, SizedColumn};
use fluxio_app::settings::{
    Appearance, Column, Columns, DiffLayout, FileLayout, Language, Settings, SkinName,
};
use tempfile::TempDir;

const FILE: &str = "settings.json";
const COPY: &str = "settings.backup.json";

/// The settings as a hand or another Fluxio could have left them.
fn folder_with(text: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), text).unwrap();
    dir
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn missing_file_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Settings::load(dir.path()), Settings::default());
    assert_eq!(Settings::default().zoom, 1.0);
}

#[test]
fn invalid_file_gives_defaults() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "{").unwrap();
    assert_eq!(Settings::load(dir.path()), Settings::default());
}

#[test]
fn saved_settings_load_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.remember(&PathBuf::from("/repos/a"));
    settings.remember(&PathBuf::from("/repos/b"));
    settings.zoom_in();
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()), settings);
    assert!(!dir.path().join("settings.json.tmp").exists());
}

#[test]
fn recent_list_moves_to_front_without_duplicates() {
    let mut settings = Settings::default();
    for name in ["a", "b", "a"] {
        settings.remember(&PathBuf::from(name));
    }
    assert_eq!(settings.recent, [PathBuf::from("a"), PathBuf::from("b")]);
    for i in 0..20 {
        settings.remember(&PathBuf::from(format!("r{i}")));
    }
    assert_eq!(settings.recent.len(), 15);
    assert_eq!(settings.recent[0], PathBuf::from("r19"));
    settings.forget(&PathBuf::from("r19"));
    assert_eq!(settings.recent[0], PathBuf::from("r18"));
}

#[test]
fn zoom_is_clamped_and_rounded() {
    let mut settings = Settings::default();
    for _ in 0..11 {
        settings.zoom_in();
    }
    assert_eq!(settings.zoom, 2.0);
    for _ in 0..10 {
        settings.zoom_out();
    }
    assert_eq!(settings.zoom, 1.0);
    for _ in 0..6 {
        settings.zoom_out();
    }
    assert_eq!(settings.zoom, 0.5);
    settings.zoom_reset();
    assert_eq!(settings.zoom, 1.0);
}

#[test]
fn optional_columns_are_hidden_by_default_and_toggle() {
    let mut columns = Settings::default().columns;
    assert_eq!(columns, Columns::default());
    assert!(!columns.shows(Column::Author));
    columns.toggle(Column::Author);
    columns.toggle(Column::Sha);
    assert!(columns.shows(Column::Author) && columns.shows(Column::Sha));
    assert!(!columns.shows(Column::Date));
    columns.toggle(Column::Author);
    assert!(!columns.shows(Column::Author));
}

#[test]
fn file_from_an_older_version_keeps_its_values() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        r#"{"recent": ["/repos/a"], "zoom": 1.2}"#,
    )
    .unwrap();
    let settings = Settings::load(dir.path());
    assert_eq!(settings.recent, [PathBuf::from("/repos/a")]);
    assert_eq!(settings.zoom, 1.2);
    assert_eq!(settings.columns, Columns::default());
}

#[test]
fn language_defaults_to_english() {
    assert_eq!(Settings::default().language, Language::En);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        r#"{"recent": ["/repos/a"], "zoom": 1.2}"#,
    )
    .unwrap();
    assert_eq!(Settings::load(dir.path()).language, Language::En);
}

#[test]
fn unknown_language_keeps_other_settings() {
    for language in [r#""de""#, "3"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            format!(r#"{{"recent": ["/repos/a"], "zoom": 1.2, "language": {language}}}"#),
        )
        .unwrap();
        let settings = Settings::load(dir.path());
        assert_eq!(settings.recent, [PathBuf::from("/repos/a")]);
        assert_eq!(settings.zoom, 1.2);
        assert_eq!(settings.language, Language::En);
    }
}

#[test]
fn language_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings {
        language: Language::Fr,
        ..Settings::default()
    };
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).language, Language::Fr);
    let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(text.contains(r#""language": "fr""#), "{text}");
}

#[test]
fn appearance_follows_the_system_by_default() {
    assert_eq!(Settings::default().appearance, Appearance::System);
    for value in [r#""purple""#, "1"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            format!(r#"{{"zoom": 1.2, "appearance": {value}}}"#),
        )
        .unwrap();
        let settings = Settings::load(dir.path());
        assert_eq!(settings.appearance, Appearance::System);
        assert_eq!(settings.zoom, 1.2);
    }
}

#[test]
fn appearance_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings {
        appearance: Appearance::Light,
        ..Settings::default()
    };
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).appearance, Appearance::Light);
    let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(text.contains(r#""appearance": "light""#), "{text}");
}

#[test]
fn diff_layout_is_unified_by_default_and_unknown_values_keep_other_settings() {
    assert_eq!(Settings::default().diff_layout, DiffLayout::Unified);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        r#"{"zoom": 1.2, "diff_layout": "diagonal"}"#,
    )
    .unwrap();
    let settings = Settings::load(dir.path());
    assert_eq!(settings.diff_layout, DiffLayout::Unified);
    assert_eq!(settings.zoom, 1.2);
}

#[test]
fn diff_layout_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings {
        diff_layout: DiffLayout::Split,
        ..Settings::default()
    };
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).diff_layout, DiffLayout::Split);
    let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(text.contains(r#""diff_layout": "split""#), "{text}");
}

#[test]
fn files_are_a_list_by_default_and_the_choice_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Settings::load(dir.path()).file_layout, FileLayout::List);
    let settings = Settings {
        file_layout: FileLayout::Tree,
        ..Settings::default()
    };
    settings.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).file_layout, FileLayout::Tree);
}

#[test]
fn hidden_refs_are_kept_by_repository_until_it_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (PathBuf::from("/repos/a"), PathBuf::from("/repos/b"));
    let mut settings = Settings::default();
    settings.hide_refs(&a, ["topic".to_owned()].into());
    settings.hide_refs(&b, ["wip".to_owned()].into());
    settings.remember(&a);
    settings.save(dir.path()).unwrap();

    let mut settings = Settings::load(dir.path());
    assert_eq!(settings.hidden_refs[&a], ["topic".to_owned()].into());
    settings.hide_refs(&b, Default::default());
    assert!(!settings.hidden_refs.contains_key(&b));
    settings.forget(&a);
    assert!(settings.hidden_refs.is_empty());
}

#[test]
fn the_pull_mode_is_kept_by_repository_until_it_is_removed() {
    use fluxio_git::actions::PullMode;
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (PathBuf::from("/repos/a"), PathBuf::from("/repos/b"));
    let mut settings = Settings::default();
    assert_eq!(settings.pull_mode(&a), PullMode::Merge);
    settings.set_pull_mode(&a, PullMode::Rebase);
    settings.set_pull_mode(&b, PullMode::FastForward);
    settings.save(dir.path()).unwrap();
    let mut loaded = Settings::load(dir.path());
    assert_eq!(loaded.pull_mode(&a), PullMode::Rebase);
    assert_eq!(loaded.pull_mode(&b), PullMode::FastForward);
    loaded.forget(&a);
    assert_eq!(loaded.pull_mode(&a), PullMode::Merge);
    // A value from another version pulls as at first.
    let file = dir.path().join("settings.json");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\"ff\"", "\"octopus\"")).unwrap();
    let loaded = Settings::load(dir.path());
    assert_eq!(loaded.pull_mode(&b), PullMode::Merge);
    assert_eq!(loaded.pull_mode(&a), PullMode::Rebase);
}

#[test]
fn merges_taken_apart_without_asking_are_remembered_by_repository() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (PathBuf::from("/repos/a"), PathBuf::from("/repos/b"));
    let mut settings = Settings::default();
    settings.set_pulls_flat(&a, true);
    settings.set_pulls_flat(&b, true);
    settings.set_pulls_flat(&b, false);
    settings.save(dir.path()).unwrap();
    let mut loaded = Settings::load(dir.path());
    assert!(loaded.pulls_flat(&a) && !loaded.pulls_flat(&b));
    loaded.forget(&a);
    assert!(!loaded.pulls_flat(&a));
}

#[test]
fn an_unknown_theme_gives_lagon_and_keeps_the_rest() {
    assert_eq!(Settings::default().theme, SkinName::Lagon);
    for value in [r#""granit""#, "1"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.json"),
            format!(r#"{{"zoom": 1.2, "theme": {value}}}"#),
        )
        .unwrap();
        let settings = Settings::load(dir.path());
        assert_eq!(settings.theme, SkinName::Lagon);
        assert_eq!(settings.zoom, 1.2);
    }
}

#[test]
fn each_theme_is_saved_by_its_name() {
    for theme in SkinName::ALL {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            theme,
            ..Settings::default()
        };
        settings.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).theme, theme);
        let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        let expected = format!(r#""theme": "{}""#, theme.code());
        assert!(text.contains(&expected), "{text}");
        let plain = theme.skin().name.to_lowercase().replace('é', "e");
        assert_eq!(plain, theme.code());
    }
}

/// The values the file accepts for a choice, as the error about any other one lists them.
fn accepted<T: serde::de::DeserializeOwned>() -> Vec<String> {
    let error = serde_json::from_str::<T>(r#""?""#).err().unwrap();
    let error = error.to_string();
    error
        .split('`')
        .skip(3)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_language_and_every_look_is_listed_under_its_code() {
    assert_eq!(accepted::<Language>(), Language::ALL.map(Language::code));
    assert_eq!(
        accepted::<Appearance>(),
        Appearance::ALL.map(Appearance::code)
    );
    assert_eq!(accepted::<SkinName>(), SkinName::ALL.map(SkinName::code));
}

#[test]
fn column_widths_are_first_widths_until_chosen_and_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    assert_eq!(settings.column_widths, ColumnWidths::default());
    settings.column_widths.set(SizedColumn::Graph, Some(90.0));
    settings.column_widths.set(SizedColumn::Sha, Some(70.0));
    settings.column_widths.set(SizedColumn::Sha, None);
    settings.save(dir.path()).unwrap();
    let widths = Settings::load(dir.path()).column_widths;
    assert_eq!(widths.get(SizedColumn::Graph), Some(90.0));
    assert_eq!(widths.get(SizedColumn::Sha), None);
}

#[test]
fn a_wrong_value_only_loses_itself() {
    let wrong = [
        r#""zoom": "big""#,
        r#""columns": 3"#,
        r#""transparency": 900"#,
        r#""welcomed": null"#,
        r#""git": ["/usr/bin/git"]"#,
        r#""session": {"tabs": "/repos/a", "active": -1}"#,
    ];
    for wrong in wrong {
        let text = format!(r#"{{"recent": ["/repos/a"], {wrong}, "terminal": "Ghostty"}}"#);
        let expected = Settings {
            recent: vec!["/repos/a".into()],
            terminal: Some("Ghostty".into()),
            ..Settings::default()
        };
        assert_eq!(Settings::load(folder_with(&text).path()), expected);
    }
}

#[test]
fn a_wrong_entry_only_loses_itself() {
    let dir = folder_with(
        r#"{
            "recent": ["/repos/a", 3, "/repos/b"],
            "columns": {"author": "yes", "sha": true},
            "drafts": {
                "/repos/a": {"title": "wip", "body": 3},
                "/repos/b": 3,
                "/repos/c": {"title": "fix"}
            }
        }"#,
    );
    let settings = Settings::load(dir.path());
    assert_eq!(settings.recent, ["/repos/a", "/repos/b"].map(PathBuf::from));
    assert!(settings.columns.sha && !settings.columns.author);
    let drafts = settings.drafts.values();
    let titles: Vec<&str> = drafts.map(|draft| draft.title.as_str()).collect();
    assert_eq!(titles, ["wip", "fix"]);
}

#[test]
fn what_a_newer_version_added_is_kept() {
    let dir = folder_with(r#"{"zoom": 1.2, "hooks": {"/repos/a": ["lint"]}}"#);
    let mut settings = Settings::load(dir.path());
    settings.zoom_in();
    settings.save(dir.path()).unwrap();
    let file: serde_json::Value = serde_json::from_str(&text(dir.path(), FILE)).unwrap();
    assert_eq!(file["hooks"]["/repos/a"][0], "lint");
    assert_eq!(Settings::load(dir.path()).zoom, 1.3);
}

#[test]
fn a_file_that_is_not_understood_is_copied_before_it_is_replaced() {
    let files = [
        r#"{"recent": ["/repos/a""#,
        r#"{"zoom": "big"}"#,
        r#"{"theme": "granit"}"#,
        r#"{"version": 2, "zoom": 1.2}"#,
    ];
    for file in files {
        let dir = folder_with(file);
        let settings = Settings::load(dir.path());
        assert!(!dir.path().join(COPY).exists(), "nothing is written yet");
        // Saved twice: the file is understood again, so its copy stays the one of what was lost.
        settings.save(dir.path()).unwrap();
        settings.save(dir.path()).unwrap();
        assert_eq!(text(dir.path(), COPY), file);
        assert_eq!(Settings::load(dir.path()), settings);
    }
}

#[test]
fn a_file_that_is_understood_is_not_copied() {
    for file in [
        r#"{"zoom": 1.2}"#,
        r#"{"version": 1, "zoom": 1.2, "hooks": true}"#,
    ] {
        let dir = folder_with(file);
        Settings::load(dir.path()).save(dir.path()).unwrap();
        assert!(!dir.path().join(COPY).exists(), "{file}");
    }
}

#[test]
fn the_file_tells_its_version_once() {
    let dir = tempfile::tempdir().unwrap();
    Settings::default().save(dir.path()).unwrap();
    Settings::load(dir.path()).save(dir.path()).unwrap();
    let text = text(dir.path(), FILE);
    assert_eq!(text.matches(r#""version": 1"#).count(), 1, "{text}");
}

#[test]
fn a_file_that_cannot_be_opened_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(FILE)).unwrap();
    assert!(Settings::default().save(dir.path()).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn favorites_keep_the_order_the_user_chose() {
    let [a, b, c] = ["a", "b", "c"].map(PathBuf::from);
    let mut settings = Settings::default();
    for path in [&a, &b, &c, &a] {
        settings.add_favorite(path);
    }
    assert_eq!(settings.favorites, [&a, &b, &c].map(Clone::clone));
    settings.move_favorite(&c, 0);
    assert_eq!(settings.favorites, [&c, &a, &b].map(Clone::clone));
    settings.move_favorite(&c, 9);
    settings.move_favorite(&PathBuf::from("unknown"), 0);
    assert_eq!(settings.favorites, [&a, &b, &c].map(Clone::clone));
}

#[test]
fn a_favorite_never_leaves_alone() {
    let kept = PathBuf::from("kept");
    let mut settings = Settings::default();
    settings.remember(&kept);
    settings.add_favorite(&kept);
    for i in 0..20 {
        settings.remember(&PathBuf::from(format!("r{i}")));
    }
    settings.forget(&kept);
    assert!(settings.is_favorite(&kept));
    settings.remove_favorite(&kept);
    assert!(!settings.is_favorite(&kept));
    assert_eq!(settings.recent[0], kept, "it is found again there");
    settings.remember(&PathBuf::from("other"));
    settings.remove_favorite(&kept);
    assert_eq!(settings.recent[1], kept, "nothing to do, nothing moved");
}

#[test]
fn nothing_is_fetched_by_itself_until_it_is_chosen() {
    use fluxio_app::settings::AutoFetch;
    // As 1.1 wrote it.
    let old = Settings::load(folder_with(r#"{"welcomed": true}"#).path());
    assert_eq!(old.auto_fetch, AutoFetch::Off);
    assert!(!old.auto_fetch_told);
    let text = r#"{"auto_fetch": "7 min", "welcomed": true}"#;
    let unknown = Settings::load(folder_with(text).path());
    assert_eq!(unknown.auto_fetch, AutoFetch::Off);
    assert!(unknown.welcomed);

    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings {
        auto_fetch: AutoFetch::Ten,
        ..Default::default()
    };
    settings.auto_fetch_off.insert("/a".into());
    settings.save(dir.path()).unwrap();
    let mut again = Settings::load(dir.path());
    assert_eq!(again, settings);
    again.forget(std::path::Path::new("/a"));
    assert!(again.auto_fetch_off.is_empty());
}
