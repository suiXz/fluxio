//! The rules added to the `.gitignore` at the top of a repository.

use std::io::Result;
use std::path::Path;

use crate::rules::{RuleChange, RuleScope};

const FILE: &str = ".gitignore";

/// The line that ignores `path`, given from the top of the repository, or more.
pub fn line(scope: RuleScope, path: &str) -> Option<String> {
    let target = scope.target(path)?;
    Some(match scope {
        // The first `/` aims at this one alone, not at its namesakes in other folders.
        RuleScope::File => format!("/{}", escape(path)),
        RuleScope::Extension => format!("*.{}", escape(target)),
        RuleScope::Folder => format!("/{}/", escape(target)),
    })
}

/// Adds a line to the file, created if needed.
pub fn add(root: &Path, line: &str) -> Result<RuleChange> {
    RuleChange::add(root.join(FILE), line)
}

/// Keeps git from reading a name as a pattern, or from dropping the spaces at its end.
fn escape(name: &str) -> String {
    let kept = name.trim_end_matches(' ');
    let mut escaped = String::with_capacity(name.len());
    for c in kept.chars() {
        if matches!(c, '\\' | '*' | '?' | '[') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.extend(std::iter::repeat_n("\\ ", name.len() - kept.len()));
    escaped
}
