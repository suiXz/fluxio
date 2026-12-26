//! The profiles of the user: who commits, with which keys, and in which folders.

use std::path::{Path, PathBuf};

use fluxio_git::identity::Identity;
use fluxio_git::profile::{ProfileConfig, RepoIdentity};
use fluxio_git::signing::{Signing, SigningKind, written_key_file};

use crate::host;
use crate::settings::Settings;

pub type ProfileId = u64;

/// The profile that is what git has for every repository.
pub const DEFAULT: ProfileId = 0;

/// What signs the commits of a profile.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileSigning {
    #[default]
    Nothing,
    /// The SSH key of the profile.
    Ssh,
    /// The GPG key with this fingerprint.
    Gpg(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: ProfileId,
    /// What the user calls it, as in "Work".
    pub label: String,
    /// Empty for the default one: git has them, and the keys.
    pub name: String,
    pub email: String,
    /// The private key.
    pub ssh_key: Option<PathBuf>,
    pub signing: ProfileSigning,
    /// A repository opened there takes this profile.
    pub folders: Vec<PathBuf>,
}

/// The profile a repository uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsedProfile {
    Known(ProfileId),
    /// An identity of its own, that no profile has.
    Own,
}

impl Profile {
    pub fn is_default(&self) -> bool {
        self.id == DEFAULT
    }

    /// Whether it can be used: git refuses a commit without a name or an email address.
    pub fn is_complete(&self) -> bool {
        self.is_default() || self.identity().is_complete()
    }

    pub fn identity(&self) -> Identity {
        Identity {
            name: self.name.clone(),
            email: self.email.clone(),
        }
    }

    /// What it writes in a repository; nothing for the default one.
    pub fn config(&self) -> Option<ProfileConfig> {
        if self.is_default() {
            return None;
        }
        let (kind, key) = match (&self.signing, &self.ssh_key) {
            (ProfileSigning::Ssh, Some(key)) => (Some(SigningKind::Ssh), public_part(key)),
            (ProfileSigning::Gpg(key), _) => (Some(SigningKind::Gpg), key.clone()),
            _ => (None, String::new()),
        };
        Some(ProfileConfig {
            identity: self.identity(),
            ssh_key: self.ssh_key.clone(),
            signing: Signing {
                tags: kind.is_some(),
                kind,
                key,
            },
        })
    }
}

/// The public file of a key, as it is written in the settings of git.
fn public_part(key: &Path) -> String {
    let mut public = key.as_os_str().to_owned();
    public.push(".pub");
    let home = host::home().unwrap_or_default();
    written_key_file(Path::new(&public), &home)
}

impl Settings {
    /// The default profile, then the others.
    pub fn all_profiles(&self) -> impl Iterator<Item = &Profile> {
        std::iter::once(&self.default_profile).chain(&self.profiles)
    }

    /// The profiles to choose from; none while there is only one.
    pub fn usable_profiles(&self) -> Vec<&Profile> {
        let usable: Vec<_> = self.all_profiles().filter(|p| p.is_complete()).collect();
        match usable.len() {
            1 => Vec::new(),
            _ => usable,
        }
    }

    pub fn profile(&self, id: ProfileId) -> Option<&Profile> {
        self.all_profiles().find(|profile| profile.id == id)
    }

    pub fn profile_mut(&mut self, id: ProfileId) -> Option<&mut Profile> {
        let mut all = std::iter::once(&mut self.default_profile).chain(&mut self.profiles);
        all.find(|profile| profile.id == id)
    }

    /// Adds a profile to fill in.
    pub fn add_profile(&mut self, label: String, name: String) -> ProfileId {
        let last = self.all_profiles().map(|profile| profile.id).max();
        // The id of a deleted profile may still be the one of a repository.
        let used = self.repo_profiles.values().copied().max();
        let id = last.max(used).unwrap_or(DEFAULT) + 1;
        self.profiles.push(Profile {
            id,
            label,
            name,
            ..Default::default()
        });
        id
    }

    /// Forgets a profile; its repositories stay as they are.
    pub fn remove_profile(&mut self, id: ProfileId) {
        self.profiles.retain(|profile| profile.id != id);
        self.repo_profiles.retain(|_, used| *used != id);
    }

    /// Attaches a folder to a profile, and to no other.
    pub fn attach_folder(&mut self, id: ProfileId, folder: PathBuf) {
        self.default_profile
            .folders
            .retain(|known| *known != folder);
        for profile in &mut self.profiles {
            profile.folders.retain(|known| *known != folder);
        }
        if let Some(profile) = self.profile_mut(id) {
            profile.folders.push(folder);
        }
    }

    /// The profile whose folder holds `repo`, the closest one when there are several.
    pub fn attached_profile(&self, repo: &Path) -> Option<(&Profile, &Path)> {
        let usable = self.all_profiles().filter(|profile| profile.is_complete());
        let folders = usable.flat_map(|p| p.folders.iter().map(move |folder| (p, &**folder)));
        folders
            .filter(|(_, folder)| repo.starts_with(folder))
            .max_by_key(|(_, folder)| folder.components().count())
    }

    /// The profile that writes `config`; the default one writes nothing.
    pub fn profile_with(&self, config: Option<&ProfileConfig>) -> Option<ProfileId> {
        let mut all = self.all_profiles();
        let found = all.find(|profile| profile.config().as_ref() == config);
        found.map(|profile| profile.id)
    }

    /// Notes the profile a repository was cloned with; nothing while there is only one.
    pub fn keep_clone_profile(&mut self, repo: &Path, config: Option<ProfileConfig>) {
        if self.usable_profiles().is_empty() {
            return;
        }
        if let Some(id) = self.profile_with(config.as_ref()) {
            self.repo_profiles.insert(repo.to_path_buf(), id);
        }
    }

    /// The repositories that took a profile.
    pub fn repos_of(&self, id: ProfileId) -> Vec<PathBuf> {
        let used = self.repo_profiles.iter().filter(|(_, used)| **used == id);
        used.map(|(repo, _)| repo.clone()).collect()
    }

    /// The profile `repo` uses, from what git says of it.
    pub fn used_profile(&self, repo: &Path, known: &RepoIdentity) -> UsedProfile {
        if !known.is_own {
            return UsedProfile::Known(DEFAULT);
        }
        let same = |profile: &&Profile| profile.identity() == known.identity;
        let chosen = self.repo_profiles.get(repo).copied();
        // Two profiles may only differ by their keys.
        let chosen = chosen.and_then(|id| self.profile(id)).filter(same);
        match chosen.or_else(|| self.profiles.iter().find(same)) {
            Some(profile) => UsedProfile::Known(profile.id),
            None => UsedProfile::Own,
        }
    }
}
