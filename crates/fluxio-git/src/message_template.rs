//! The template of commit messages: found in the settings of git, written on demand.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

use fluxio_core::{MessageTemplate, TemplateScope, UsedTemplate};
use gix::config::Source;

use crate::process;
use crate::programs::TerminalEnv;

/// The file proposed, in the repository or in the home folder.
pub const FILE: &str = ".gitmessage";
const KEY: &str = "commit.template";

pub(crate) fn read(repo: &gix::Repository) -> MessageTemplate {
    let Some(root) = repo.workdir() else {
        return MessageTemplate::default();
    };
    let config = repo.config_snapshot();
    let used = config.trusted_path(KEY).ok().flatten().map(|path| {
        let file = root.join(path);
        UsedTemplate {
            text: text_of(&file),
            scope: scope(&config),
            file,
        }
    });
    let brought = root.join(FILE);
    let offered = match &used {
        Some(used) if used.file == brought => None,
        _ => text_of(&brought),
    };
    let comment = ["core.commentString", "core.commentChar"]
        .into_iter()
        .find_map(|key| config.string(key))
        .map(|text| text.to_string())
        .filter(|text| !text.is_empty() && text != "auto");
    MessageTemplate {
        used,
        offered,
        comment: comment.unwrap_or_else(|| "#".into()),
    }
}

/// Where the setting in use is written.
fn scope(config: &gix::config::Snapshot<'_>) -> TemplateScope {
    let sections = config.plumbing().sections_by_name("commit");
    let last = sections
        .into_iter()
        .flatten()
        .filter(|section| section.contains_value_name("template"))
        .last();
    match last.map(|section| section.meta().source) {
        Some(Source::Local | Source::Worktree) => TemplateScope::Here,
        _ => TemplateScope::Everywhere,
    }
}

/// A text with the ends of line of this computer taken away.
fn text_of(file: &Path) -> Option<String> {
    let text = std::fs::read(file).ok()?;
    Some(String::from_utf8_lossy(&text).replace("\r\n", "\n"))
}

/// Changes the template of a repository, or the one of all of them.
#[derive(Clone, Debug)]
pub struct TemplateSetting {
    pub git: PathBuf,
    pub env: TerminalEnv,
    pub root: PathBuf,
}

impl TemplateSetting {
    /// Writes `text` where the template in use for `scope` is, or in the file proposed there.
    ///
    /// A file that no setting names is left alone, unless `before` shows that it was seen.
    pub fn save(&self, text: &str, scope: TemplateScope, before: &MessageTemplate) -> Result<()> {
        let text = format!("{}\n", text.trim_end());
        let used = before.used.as_ref().filter(|used| used.scope == scope);
        if let Some(used) = used {
            return std::fs::write(&used.file, text);
        }
        let (file, flag, value) = match scope {
            TemplateScope::Here => (self.root.join(FILE), "--local", FILE.to_owned()),
            TemplateScope::Everywhere => (self.at_home()?, "--global", format!("~/{FILE}")),
        };
        let seen = before.offered.as_ref();
        let seen = seen.filter(|_| scope == TemplateScope::Here);
        if file.exists() && text_of(&file).as_ref() != seen {
            let name = file.display().to_string();
            return Err(Error::new(ErrorKind::AlreadyExists, name));
        }
        // Used as it is, the file of the repository is not to look changed.
        if seen.is_none_or(|seen| seen.trim_end() != text.trim_end()) {
            std::fs::write(&file, text)?;
        }
        if scope == TemplateScope::Everywhere && before.used.is_some() {
            // The one of the repository would still be used here.
            self.git(&["config", "--local", "--unset-all", KEY])?;
        }
        self.git(&["config", flag, KEY, &value]).map(drop)
    }

    /// Git no longer uses the template. The file stays.
    pub fn remove(&self, scope: TemplateScope) -> Result<()> {
        let flag = match scope {
            TemplateScope::Here => "--local",
            TemplateScope::Everywhere => "--global",
        };
        self.git(&["config", flag, "--unset-all", KEY]).map(drop)
    }

    /// The home folder is the one git knows, whatever the system.
    fn at_home(&self) -> Result<PathBuf> {
        let file = format!("~/{FILE}");
        // Asked as the value of a setting that nobody has.
        let args = [
            "config",
            "--type=path",
            "--default",
            &file,
            "--get",
            "fluxio.none",
        ];
        self.git(&args).map(PathBuf::from)
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let mut command = process::git(&self.git, &self.env, &self.root);
        let said = command.args(args).output()?;
        match said.status.success() {
            true => Ok(String::from_utf8_lossy(&said.stdout).trim_end().to_owned()),
            false => {
                let said = String::from_utf8_lossy(&said.stderr);
                Err(Error::other(said.trim().to_owned()))
            }
        }
    }
}
