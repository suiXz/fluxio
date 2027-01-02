//! The services that host repositories, on screen.

mod pull_panel;
mod pulls;
mod rows;
pub mod sign_in;

pub(super) use pull_panel::render as render_pull;
pub(super) use pulls::Pulls;
pub(super) use rows::{label_mark, note_row, pull_row, section_menu};

use fluxio_core::ForgeError;
use rust_i18n::t;

/// Why a service did not answer as hoped.
pub(super) fn explain(error: &ForgeError) -> String {
    match error {
        ForgeError::Unreachable(why) => format!("{}\n{why}", t!("forge.error.unreachable")),
        ForgeError::SignIn => t!("forge.error.sign_in").into_owned(),
        ForgeError::Forbidden => t!("forge.error.forbidden").into_owned(),
        ForgeError::Missing => t!("forge.error.missing").into_owned(),
        ForgeError::Busy(_) => t!("forge.error.busy").into_owned(),
        ForgeError::Unexpected(why) => format!("{}\n{why}", t!("forge.error.unexpected")),
    }
}
