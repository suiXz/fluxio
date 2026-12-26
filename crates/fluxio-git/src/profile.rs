//! Who commits in one repository, and with which keys: written in the settings of that repository,
//! so that the terminal and the hooks have them too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::actions::GitFailure;
use crate::identity::{Identity, UserConfig};
use crate::process::{self, Stop};
use crate::rebase::shell_quote;
use crate::signing::{Signing, SigningKind};

/// What a profile writes in a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileConfig {
    pub identity: Identity,
    /// The private key given to the servers; the ones SSH chooses without it.
    pub ssh_key: Option<PathBuf>,
    /// Commits are not signed without a kind, whatever the user does elsewhere.
    pub signing: Signing,
}

/// Who commits in a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoIdentity {
    pub identity: Identity,
    /// Chosen for this repository or its folder, rather than the one of the user everywhere.
    pub is_own: bool,
}

/// Ends the command that names a key: SSH would otherwise try the keys of its agent first.
const ONLY: &str = "-o IdentitiesOnly=yes";

const SSH: &str = "core.sshcommand";
const NAME: &str = "user.name";
const EMAIL: &str = "user.email";
const KEY: &str = "user.signingkey";
const FORMAT: &str = "gpg.format";
const SIGN: &str = "commit.gpgsign";
const SIGN_TAGS: &str = "tag.forcesignannotated";
const SIGN_ALL_TAGS: &str = "tag.gpgsign";

/// Everything a profile decides.
const DECIDED: [&str; 8] = [
    NAME,
    EMAIL,
    SSH,
    FORMAT,
    KEY,
    SIGN,
    SIGN_TAGS,
    SIGN_ALL_TAGS,
];

impl ProfileConfig {
    /// The values to write; `ssh` is the command that the user's git has elsewhere.
    fn values(&self, ssh: &str) -> Vec<(&'static str, String)> {
        let mut values = vec![
            (NAME, self.identity.name.clone()),
            (EMAIL, self.identity.email.clone()),
        ];
        if let Some(key) = &self.ssh_key {
            values.push((SSH, ssh_command(ssh, key)));
        }
        let format = match self.signing.kind {
            Some(SigningKind::Ssh) => "ssh",
            Some(SigningKind::Gpg) => "openpgp",
            Some(SigningKind::Other) | None => {
                let off = [SIGN, SIGN_TAGS, SIGN_ALL_TAGS];
                values.extend(off.map(|key| (key, "false".to_owned())));
                return values;
            }
        };
        let tags = self.signing.tags.to_string();
        values.extend([
            (FORMAT, format.to_owned()),
            (KEY, self.signing.key.clone()),
            (SIGN_TAGS, tags),
            // It would sign the light tags too, which cannot be.
            (SIGN_ALL_TAGS, "false".to_owned()),
            (SIGN, "true".to_owned()),
        ]);
        values
    }
}

/// `ssh`, or what the user has in its place, with one key and no other.
fn ssh_command(ssh: &str, key: &Path) -> String {
    let ssh = if ssh.is_empty() { "ssh" } else { ssh };
    // Read by the shell of git, on Windows too.
    let key = key.to_string_lossy().replace('\\', "/");
    format!("{ssh} -i {} {ONLY}", shell_quote(&key))
}

/// Whether a profile wrote this command, not the user.
fn is_from_profile(command: &str) -> bool {
    command.contains(" -i '") && command.ends_with(ONLY)
}

impl UserConfig {
    /// Who commits in the repository of `folder`, wherever it is said.
    pub fn repo_identity(&self, folder: &Path) -> RepoIdentity {
        let own = self.local(folder);
        let get = |key: &str| self.get_in(folder, key);
        let identity = Identity {
            name: get(NAME),
            email: get(EMAIL),
        };
        // The user's own settings may already choose by folder.
        let is_own =
            [NAME, EMAIL].iter().any(|key| own.contains_key(*key)) || identity != self.identity();
        RepoIdentity { identity, is_own }
    }

    /// Whether the repository has nothing that a profile would replace. The settings of a linked
    /// worktree are those of its repository, which may be elsewhere.
    pub fn is_free_for_profile(&self, folder: &Path) -> bool {
        let own = self.local(folder);
        !DECIDED.iter().any(|key| own.contains_key(*key))
            && !self.repo_identity(folder).is_own
            && !self.is_linked_worktree(folder)
    }

    fn is_linked_worktree(&self, folder: &Path) -> bool {
        let mut command = self.command(folder);
        command.args(["rev-parse", "--git-dir", "--git-common-dir"]);
        let said = command.output().ok().filter(|said| said.status.success());
        let said = said.map(|said| said.stdout).unwrap_or_default();
        let said = String::from_utf8_lossy(&said).into_owned();
        let mut folders = said.lines().map(|line| folder.join(line));
        folders.next() != folders.next()
    }

    /// Writes a profile in the settings of a repository, in place of the one before.
    pub fn set_profile(&self, folder: &Path, profile: &ProfileConfig) -> Result<(), GitFailure> {
        self.write(folder, &profile.values(&self.get(SSH)))
    }

    /// Gives a repository back the identity and the keys the user has everywhere.
    pub fn clear_profile(&self, folder: &Path) -> Result<(), GitFailure> {
        self.write(folder, &[])
    }

    /// What makes git clone with a profile, and keep it in the new repository.
    pub(crate) fn clone_options(&self, profile: &ProfileConfig) -> Vec<String> {
        let values = profile.values(&self.get(SSH)).into_iter();
        values
            .map(|(key, value)| format!("{key}={value}"))
            .collect()
    }

    /// The command that reaches a server with the key of a profile.
    pub(crate) fn profile_ssh(&self, profile: &ProfileConfig) -> Option<String> {
        let key = profile.ssh_key.as_ref()?;
        Some(ssh_command(&self.get(SSH), key))
    }

    /// Writes only what changes, and removes what no profile says any more.
    fn write(&self, folder: &Path, values: &[(&'static str, String)]) -> Result<(), GitFailure> {
        let own = self.local(folder);
        for key in DECIDED {
            let wanted = values.iter().find(|(name, _)| *name == key);
            let known = own.get(key);
            match (wanted, known) {
                (Some((_, value)), known) if known != Some(value) => {
                    self.change(folder, &["--replace-all", "--", key, value])?;
                }
                // An SSH command that the user wrote is not the one of a profile.
                (None, Some(command)) if key == SSH && !is_from_profile(command) => {}
                (None, Some(_)) => self.change(folder, &["--unset-all", key])?,
                _ => {}
            }
        }
        Ok(())
    }

    fn change(&self, folder: &Path, args: &[&str]) -> Result<(), GitFailure> {
        let mut command = self.command(folder);
        command.args(["config", "--local"]).args(args);
        let never = AtomicBool::new(false);
        process::run(&mut command, None, &never, false, Stop::Kill, |_| {}).map(drop)
    }

    /// The settings of the repository alone, by their key in lowercase.
    fn local(&self, folder: &Path) -> BTreeMap<String, String> {
        let mut command = self.command(folder);
        command.args(["config", "--local", "--null", "--list"]);
        let said = command.output().ok().filter(|said| said.status.success());
        let said = said.map(|said| said.stdout).unwrap_or_default();
        let entries = String::from_utf8_lossy(&said).into_owned();
        let entries = entries.split('\0').filter(|entry| !entry.is_empty());
        // Without any value, a setting is on.
        let read = |entry: &str| match entry.split_once('\n') {
            Some((key, value)) => (key.to_owned(), value.to_owned()),
            None => (entry.to_owned(), "true".to_owned()),
        };
        entries.map(read).collect()
    }

    fn get_in(&self, folder: &Path, key: &str) -> String {
        let mut command = self.command(folder);
        command.args(["config", "--get", key]);
        let said = command.output().ok().filter(|said| said.status.success());
        said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned())
            .unwrap_or_default()
    }
}
