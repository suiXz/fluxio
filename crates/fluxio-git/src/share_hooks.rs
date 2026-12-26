//! Hooks that a repository brings with it: given to the team, then used by each one who agrees.

use std::collections::BTreeMap;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};

use fluxio_core::{HOOK_NAMES, Hook, HookPlace, HookSource};

use crate::hooks::{OF_LFS, is_of_lfs, save, script_of, script_of_lfs};
use crate::process;
use crate::programs::TerminalEnv;

/// The folder of the shared hooks, from the root of the repository.
pub const FOLDER: &str = ".githooks";
const HOOKS_PATH: &str = "core.hooksPath";
/// Git for Windows would give the scripts lines that no shell reads.
const ATTRIBUTES: &str = "* text eol=lf\n";

/// The scripts that a repository brings, whether git runs them or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub scripts: Vec<Hook>,
    /// Husky puts them in place itself, with the packages of the project.
    pub is_husky: bool,
}

impl Offer {
    /// Reads what the files of `root` bring.
    pub fn read(root: &Path) -> Self {
        let own = scripts(&root.join(FOLDER), HookSource::Script);
        if !own.is_empty() {
            return Self {
                scripts: own,
                is_husky: false,
            };
        }
        Self {
            scripts: scripts(&root.join(".husky"), HookSource::Husky),
            is_husky: true,
        }
    }

    /// What each script was, by the name of its hook: tells later which ones have changed.
    pub fn marks(&self) -> BTreeMap<String, String> {
        let mark = |hook: &Hook| {
            let script = hook.script.as_deref().unwrap_or_default().as_bytes();
            let (sha1, blob) = (gix::hash::Kind::Sha1, gix::objs::Kind::Blob);
            let id = gix::objs::compute_hash(sha1, blob, script).ok()?;
            Some((hook.name.clone(), id.to_string()))
        };
        self.scripts.iter().filter_map(mark).collect()
    }
}

/// The ones of Git LFS are left out: they do the same everywhere.
fn scripts(folder: &Path, source: HookSource) -> Vec<Hook> {
    let hook = |name: &str| {
        let file = folder.join(name);
        let script = file.is_file().then(|| script_of(&file))?;
        let is_lfs = script.as_deref().is_some_and(is_of_lfs);
        (!is_lfs).then(|| Hook {
            name: name.to_owned(),
            file,
            is_on: true,
            source: source.clone(),
            script,
        })
    };
    HOOK_NAMES.into_iter().filter_map(hook).collect()
}

/// Changes which hooks a repository uses.
#[derive(Clone, Debug)]
pub struct Sharing {
    pub git: PathBuf,
    pub env: TerminalEnv,
    pub root: PathBuf,
}

impl Sharing {
    /// Puts these hooks in the repository, staged for the next commit, and uses them from there.
    pub fn share(&self, hooks: &[Hook], of_lfs: &[String]) -> Result<()> {
        let folder = self.root.join(FOLDER);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(".gitattributes"), ATTRIBUTES)?;
        for hook in hooks {
            let script = hook.script.as_deref().unwrap_or_default();
            save(&folder.join(&hook.name), &script.replace("\r\n", "\n"))?;
        }
        self.add_lfs(of_lfs)?;
        self.git(&["add", "--force", "--", FOLDER])?;
        // Windows does not tell git that a file can be run.
        let mut files = vec!["update-index".to_owned(), "--chmod=+x".into(), "--".into()];
        let names = HOOK_NAMES.iter().filter(|name| folder.join(name).is_file());
        files.extend(names.map(|name| format!("{FOLDER}/{name}")));
        self.git(&files)?;
        self.activate(of_lfs)
    }

    /// Lets git run the hooks that the repository brings.
    pub fn activate(&self, of_lfs: &[String]) -> Result<()> {
        self.add_lfs(of_lfs)?;
        self.git(&["config", "--local", HOOKS_PATH, FOLDER])
    }

    /// Goes back to the hooks of this computer alone. The files stay.
    pub fn leave(&self) -> Result<()> {
        self.git(&["config", "--local", "--unset-all", HOOKS_PATH])
    }

    /// Large files must go on being sent: git no longer looks in the folder that had these.
    fn add_lfs(&self, of_lfs: &[String]) -> Result<()> {
        let folder = self.root.join(FOLDER);
        let missing = of_lfs
            .iter()
            .filter(|name| OF_LFS.contains(&name.as_str()))
            .map(|name| (folder.join(name), name))
            .filter(|(file, _)| !file.exists());
        for (file, name) in missing {
            save(&file, &script_of_lfs(name))?;
        }
        Ok(())
    }

    fn git(&self, args: &[impl AsRef<std::ffi::OsStr>]) -> Result<()> {
        let mut command = process::git(&self.git, &self.env, &self.root);
        let said = command.args(args).output()?;
        match said.status.success() {
            true => Ok(()),
            false => {
                let said = String::from_utf8_lossy(&said.stderr);
                Err(Error::other(said.trim().to_owned()))
            }
        }
    }
}

/// Whether these hooks can be shared: another tool may own the folder.
pub fn can_share(hooks: &[Hook], place: &HookPlace) -> bool {
    let is_script = |hook: &&Hook| hook.source == HookSource::Script && hook.script.is_some();
    let has_tool = hooks
        .iter()
        .any(|hook| matches!(hook.source, HookSource::Tool { .. }));
    *place == HookPlace::Own && !has_tool && hooks.iter().filter(is_script).count() > 0
}
