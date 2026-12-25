//! Fluxio as an AppImage, on Linux: a file that the user puts where they want. Nothing installs it, so
//! it goes in the menu of the desktop and in the terminal by itself, when the user asks for it.

use std::ffi::OsString;
use std::path::Path;

use gpui_kit::App;

use crate::command_line::CommandLine;
use crate::host::desktop_menu::DesktopMenu;

/// Fluxio runs from this file, for a user with this home folder and these variables. It takes over
/// what an older file had put there: an update is a new file.
pub fn start(file: &Path, home: &Path, variable: impl Fn(&str) -> Option<OsString>, cx: &mut App) {
    let menu = DesktopMenu::of_user(file, home, &variable);
    let command = CommandLine::of_app_image(file, home);
    let followed = [
        Some(menu.follow()),
        command.as_ref().map(CommandLine::follow),
    ];
    for error in followed.into_iter().flatten().filter_map(Result::err) {
        eprintln!("the menu or the command still opens the older Fluxio: {error}");
    }
    cx.set_global(menu);
    if let Some(command) = command {
        cx.set_global(command);
    }
}
