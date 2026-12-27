// Windows would open a console next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::time::Instant;

use fluxio_app::command_line::{Arguments, CommandLine};
use fluxio_app::git_choice::find_gits;
use fluxio_app::open_with::OpenWith;
use fluxio_app::settings::{Settings, SettingsDir, config_dir};
use fluxio_app::ui::ask_card::Asker;
use fluxio_app::ui::repo_view::LAUNCHED_AT;
use fluxio_app::ui::workspace::open_workspace_window;
use fluxio_app::ui::{actions, theme, update_card};
use fluxio_app::updates::Place;
use fluxio_app::{app_image, host, i18n, vault};
use gpui_kit::QuitMode;

fn main() -> ExitCode {
    // Started by git or SSH to ask something: the open app answers, and no window opens here.
    if let Some(code) = fluxio_git::ask::relay() {
        return code;
    }
    LAUNCHED_AT.get_or_init(Instant::now);
    let Arguments { app_image, repo } = Arguments::read(std::env::args_os().skip(1));

    gpui_kit::application()
        .with_assets(fluxio_app::ui::icons::AppAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            theme::load_fonts(cx);
            gpui_kit::init(cx);
            // Menus stay inside the window.
            gpui_kit::base::set_popups_beyond_window(false, cx);
            let settings = Settings::load(&config_dir());
            theme::apply_skin(settings.theme.skin(), cx);
            theme::apply_appearance(settings.appearance, cx);
            theme::apply_transparency(settings.transparency, cx);
            cx.set_global(SettingsDir(config_dir()));
            i18n::apply_saved_language(&config_dir());
            actions::bind_keys(cx);
            actions::register_app_actions(cx);
            cx.set_global(OpenWith::here());
            // The settings of git name the tools that a conflict offers at once.
            find_gits(cx);
            // Read once: an update can replace the program while it runs.
            if let Ok(program) = std::env::current_exe() {
                cx.set_global(Asker(program));
            }
            vault::use_system_vault(cx);
            if let Some(command) = CommandLine::find() {
                cx.set_global(command);
            }
            if let (Some(file), Some(home)) = (&app_image, host::home()) {
                app_image::start(file, &home, |name| std::env::var_os(name), cx);
            }
            let place = Place::here(app_image.clone(), config_dir().join("updates"));
            update_card::start(place, cx);
            actions::install_menus(cx);
            let opening = open_workspace_window(config_dir(), repo.clone(), cx);
            cx.spawn(async move |_| {
                opening.await.expect("open the main window");
            })
            .detach();
        });
    ExitCode::SUCCESS
}
