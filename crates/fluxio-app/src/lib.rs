//! Fluxio application: presentation model and GPUI views.

rust_i18n::i18n!("locales", fallback = "en");

pub mod accounts;
pub mod app_image;
pub mod command_line;
pub mod git_choice;
pub mod host;
pub mod i18n;
pub mod keeping;
pub mod model;
pub mod open_with;
pub mod pictures;
pub mod profiles;
pub mod settings;
mod settings_file;
pub mod tool_choice;
pub mod ui;
pub mod updates;
pub mod vault;
