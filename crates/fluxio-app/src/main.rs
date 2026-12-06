use std::path::PathBuf;
use std::time::Instant;

use fluxio_app::i18n;
use fluxio_app::settings::{SettingsDir, config_dir};
use fluxio_app::ui::repo_view::LAUNCHED_AT;
use fluxio_app::ui::workspace::Workspace;
use fluxio_app::ui::{actions, theme};
use gpui_kit::{AppContext, QuitMode, TitlebarOptions, WindowOptions};

fn main() {
    LAUNCHED_AT.get_or_init(Instant::now);
    let repo_path = std::env::args_os().nth(1).map(PathBuf::from);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply_dark(cx);
            cx.set_global(SettingsDir(config_dir()));
            i18n::apply_saved_language(&config_dir());
            actions::bind_keys(cx);
            actions::register_app_actions(cx);
            actions::install_menus(cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Fluxio".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut workspace = Workspace::new(config_dir(), window, cx);
                    if let Some(path) = &repo_path {
                        workspace.open_recent(path, window, cx);
                    }
                    workspace
                })
            })
            .expect("open the main window");
        });
}
