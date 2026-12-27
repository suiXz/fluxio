mod common;

use std::path::PathBuf;
use std::sync::Mutex;

use common::apps::Computer;
use common::{SYSTEMS, as_if_on, menu_items, open_demo};
use fluxio_app::host::System;
use fluxio_app::i18n::{apply_language, apply_saved_language, change_language, current_language};
use fluxio_app::model::format::{full_date, relative_date};
use fluxio_app::open_with::{AppKind, app_choices};
use fluxio_app::settings::{Language, Settings, SettingsDir};
use fluxio_app::ui::actions::{install_menus, register_app_actions};
use fluxio_app::ui::detail_panel::changes_summary;
use fluxio_app::ui::search_bar::count_label;
use fluxio_app::ui::shortcuts::written;
use fluxio_core::{ChangeStatus, FileChange, Timestamp};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

/// The current language is global: French tests run one at a time and give English back.
static LOCK: Mutex<()> = Mutex::new(());

#[test]
fn saved_language_is_applied() {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), r#"{"language": "fr"}"#).unwrap();
    assert_eq!(apply_saved_language(dir.path()), Language::Fr);
    assert_eq!(current_language(), Language::Fr);
    apply_language(Language::En);
    assert_eq!(current_language(), Language::En);
}

#[test]
fn french_texts_match_the_current_interface() {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    const T: i64 = 1_767_600_000; // 2026-01-05 08:00 UTC
    let at = |seconds| Timestamp {
        seconds,
        offset_minutes: 60,
    };
    let utc = |seconds| Timestamp {
        seconds,
        offset_minutes: 0,
    };
    let change = |status| FileChange {
        path: "a.txt".into(),
        old_path: None,
        status,
        additions: 1,
        deletions: 0,
        is_binary: false,
        lfs: None,
        is_missing: false,
    };
    apply_language(Language::Fr);
    assert_eq!(relative_date(at(T), T + 30), "à l'instant");
    assert_eq!(relative_date(at(T), T + 5 * 60), "il y a 5 min");
    assert_eq!(relative_date(at(T), T + 2 * 3600), "il y a 2 h");
    assert_eq!(relative_date(at(T), T + 30 * 3600), "hier");
    assert_eq!(relative_date(at(T), T + 3 * 86_400), "il y a 3 j");
    assert_eq!(relative_date(at(T), T + 40 * 86_400), "05/01/2026");
    assert_eq!(full_date(at(T)), "05/01/2026 à 09:00");
    assert_eq!(full_date(utc(1_709_208_000)), "29/02/2024 à 12:00");
    assert_eq!(count_label(None, 0), "0 résultat");
    let changes = [
        change(ChangeStatus::Added),
        change(ChangeStatus::Modified),
        change(ChangeStatus::Modified),
    ];
    assert_eq!(changes_summary(&changes), "1 ajouté, 2 modifiés");
    apply_language(Language::En);
}

#[gpui_kit::test]
fn keys_have_their_french_names(cx: &mut TestAppContext) {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    apply_language(Language::Fr);
    let names = SYSTEMS.map(|os| {
        as_if_on(cx, os);
        cx.update(|cx| written("secondary-shift-o", cx))
    });
    assert_eq!(names, ["⇧⌘O", "Ctrl+Maj+O", "Ctrl+Maj+O"]);
    apply_language(Language::En);
}

/// They are searched once, and again only when something changes.
#[gpui_kit::test]
fn the_applications_change_their_names_with_the_language(cx: &mut TestAppContext) {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(SettingsDir(dir.path().join("settings"))));
    let apps = dir.path().join("apps");
    Computer::new(cx, System::Windows, &apps, &["Windows Terminal"]);
    let names = [Language::Fr, Language::En].map(|language| {
        apply_language(language);
        let mut found = cx.update(|cx| app_choices(AppKind::Terminal, cx));
        assert_eq!(found.len(), 1);
        found.remove(0).name
    });
    assert_eq!(names, ["Terminal Windows", "Windows Terminal"]);
}

#[gpui_kit::test]
fn switching_language_updates_open_windows(cx: &mut TestAppContext) {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let (dir, _demo, handle, view) = open_demo(cx);
    let settings_dir = dir.path().join("settings");
    let mut saved = Settings::load(&settings_dir);
    saved.remember(&PathBuf::from("/repos/a"));
    saved.save(&settings_dir).unwrap();
    cx.update(install_menus);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-f", cx);
        window.render_frame(cx);
    })
    .unwrap();

    cx.update(|cx| change_language(Language::Fr, cx));
    cx.run_until_parked();
    // No forced frame: the window must have redrawn by itself.
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find("header-refs").label(), Some("Branche / tag"));
    })
    .unwrap();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.refs_filter_placeholder(cx), "Filtrer les refs…");
        assert_eq!(
            view.search_placeholder(cx).as_deref(),
            Some("Titre, description, auteur ou SHA")
        );
        assert!(menu_items(cx, "Fluxio").contains(&"Quitter Fluxio".to_string()));
    });
    let saved = Settings::load(&settings_dir);
    assert_eq!(saved.language, Language::Fr);
    assert_eq!(saved.recent, [PathBuf::from("/repos/a")]);

    cx.update(|cx| change_language(Language::En, cx));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("header-refs").label(), Some("Branch / tag"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn choosing_french_in_the_settings_window(cx: &mut TestAppContext) {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let (dir, _demo, handle, _view) = open_demo(cx);
    cx.update(register_app_actions);
    cx.update_window(handle, |_, window, cx| window.press("secondary-,", cx))
        .unwrap();
    cx.run_until_parked();
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != handle)
        .expect("settings window");

    let french = ("settings-language", Language::Fr as usize);
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        window.click(french, cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(current_language(), Language::Fr);
    assert_eq!(
        Settings::load(&dir.path().join("settings")).language,
        Language::Fr
    );
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find("header-refs").label(), Some("Branche / tag"));
    })
    .unwrap();
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(french).label(), Some("Français ✓"));
    })
    .unwrap();
    cx.update(|cx| change_language(Language::En, cx));
}

#[gpui_kit::test]
fn the_unstaged_header_fits_in_french(cx: &mut TestAppContext) {
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let (_dir, demo, handle, view) = open_demo(cx);
    std::fs::write(demo.join("new.txt"), "x\n").unwrap();
    // The files rest for a while after each reading.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(60));
    cx.run_until_parked();
    cx.update(|cx| {
        change_language(Language::Fr, cx);
        view.update(cx, |view, cx| view.reload(cx));
    });
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |view, cx| view.select_working(cx)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let [header, discard, stage] =
            ["unstaged-header", "discard-all", "stage-all"].map(|id| window.find(id).bounds());
        assert_eq!(window.find("stage-all").label(), Some("Tout indexer"));
        assert!(stage.right() <= header.right() && discard.right() <= stage.left());
        // Beside the name, or below it when there is no room.
        assert!(discard.left() >= header.left() && stage.bottom() <= header.bottom());
    })
    .unwrap();
    cx.update(|cx| change_language(Language::En, cx));
}

/// macOS draws and names its own.
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn the_buttons_of_the_window_have_a_name(cx: &mut TestAppContext) {
    use common::{open_test_window, without_title_bar};
    use fluxio_app::ui::workspace::Workspace;
    let _guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().to_path_buf();
    let (handle, _) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    without_title_bar(cx, handle);
    for (language, names) in [
        (Language::Fr, ["Réduire", "Agrandir", "Fermer"]),
        (Language::En, ["Minimize", "Maximize", "Close"]),
    ] {
        apply_language(language);
        cx.update_window(handle, |_, window, cx| {
            window.refresh();
            window.render_frame(cx);
            let shown = ["minimize", "maximize", "close"].map(|id| window.find(id));
            let shown = shown.each_ref().map(|button| button.label());
            assert_eq!(shown, names.map(Some));
        })
        .unwrap();
    }
}
