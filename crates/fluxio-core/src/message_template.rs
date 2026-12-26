//! The text that the message of a commit starts from.

use std::path::PathBuf;

/// What the settings of git say of it, and what the repository brings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageTemplate {
    /// The one in use.
    pub used: Option<UsedTemplate>,
    /// The text of a `.gitmessage` at the root of the repository, that no setting names.
    pub offered: Option<String>,
    /// What the lines that only guide the user start with.
    pub comment: String,
}

impl Default for MessageTemplate {
    fn default() -> Self {
        Self {
            used: None,
            offered: None,
            comment: "#".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedTemplate {
    pub file: PathBuf,
    pub scope: TemplateScope,
    /// Nothing when the file cannot be read.
    pub text: Option<String>,
}

/// The repositories a template is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TemplateScope {
    #[default]
    Here,
    Everywhere,
}
