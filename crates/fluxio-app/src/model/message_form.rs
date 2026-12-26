//! How a template fills the form of a commit, and what of it stays out of the message.

use fluxio_core::MessageTemplate;

use crate::settings::Draft;

/// The template in use, as the form shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormTemplate {
    /// Empty when there is none.
    pub draft: Draft,
    /// The lines that only guide the user.
    guides: Vec<String>,
}

impl FormTemplate {
    pub fn new(template: &MessageTemplate) -> Self {
        let text = template.used.as_ref().and_then(|used| used.text.as_deref());
        let text = text.unwrap_or_default();
        let is_guide = |line: &str| line.starts_with(&template.comment);
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        let (title, body) = match is_guide(first) {
            true => ("", text),
            false => (first.trim(), rest),
        };
        Self {
            draft: Draft {
                title: title.to_owned(),
                body: body.trim_matches('\n').to_owned(),
            },
            guides: text
                .lines()
                .filter(|line| is_guide(line))
                .map(|line| line.trim_end().to_owned())
                .collect(),
        }
    }

    /// Whether the title is still the one to replace.
    pub fn has_title(&self, title: &str) -> bool {
        !self.draft.title.is_empty() && title.trim() == self.draft.title
    }

    /// The message to commit: without the lines of the template that guide. The ones typed stay,
    /// even when they start the same way.
    pub fn clean(&self, typed: &Draft) -> String {
        if self.guides.is_empty() {
            return typed.message();
        }
        let mut lines: Vec<&str> = Vec::new();
        for line in typed.body.lines() {
            let is_guide = self.guides.iter().any(|guide| guide == line.trim_end());
            // Taken away, a guide would leave two empty lines in a row.
            let is_gap =
                line.trim().is_empty() && lines.last().is_none_or(|last| last.trim().is_empty());
            if !is_guide && !is_gap {
                lines.push(line);
            }
        }
        let body = lines.join("\n");
        Draft {
            title: typed.title.clone(),
            body,
        }
        .message()
    }
}
