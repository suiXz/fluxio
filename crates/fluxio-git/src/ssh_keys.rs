//! The SSH keys of the user: those there are, and a new one.

use std::path::{Path, PathBuf};

use crate::actions::GitFailure;
use crate::ask::{is_wrong_passphrase, ssh_keygen};
use crate::host;
use crate::programs::TerminalEnv;

/// The name SSH looks for by itself.
pub const NEW_KEY: &str = "id_ed25519";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKey {
    pub path: PathBuf,
    /// The type of the key, as in `ED25519`.
    pub kind: String,
    /// What the user called it, often an email address.
    pub name: String,
    /// The line to give to a server.
    pub public: String,
    /// Whether a passphrase protects it, when `ssh-keygen` can tell.
    pub has_passphrase: Option<bool>,
}

/// The folder of the keys, and the git whose SSH handles them.
#[derive(Clone, Debug)]
pub struct SshKeys {
    pub program: PathBuf,
    pub env: TerminalEnv,
    pub folder: PathBuf,
}

impl SshKeys {
    /// The keys whose two parts are in the folder, sorted by name.
    pub fn list(&self) -> Vec<SshKey> {
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        let mut keys: Vec<_> = files
            .filter_map(|file| self.read(&file.ok()?.path()))
            .collect();
        keys.sort_by(|a, b| a.path.cmp(&b.path));
        keys
    }

    /// Whether a key has the name of the one to make, which is never replaced.
    pub fn has_new_key(&self) -> bool {
        let path = self.folder.join(NEW_KEY);
        path.exists() || path.with_extension("pub").exists()
    }

    /// Makes a key; `asker` is the program that passes the passphrase on, if there is one.
    pub fn make(&self, name: &str, passphrase: &str, asker: &Path) -> Result<SshKey, GitFailure> {
        let failed = |message: String| GitFailure {
            message,
            ..Default::default()
        };
        if self.has_new_key() {
            return Err(failed(format!("{NEW_KEY} exists")));
        }
        host::make_private_folder(&self.folder).map_err(|err| failed(err.to_string()))?;
        let path = self.folder.join(NEW_KEY);
        let file = path.to_string_lossy();
        let mut args = vec!["-q", "-t", "ed25519", "-C", name, "-f", &*file];
        // Only an empty one can be written in a command, which any program can read.
        let passphrase = (!passphrase.is_empty()).then_some((asker, passphrase));
        if passphrase.is_none() {
            args.extend(["-N", ""]);
        }
        ssh_keygen(&self.program, &self.env, passphrase, &args)?;
        self.read(&path.with_extension("pub"))
            .ok_or_else(|| failed(format!("{NEW_KEY}.pub is missing")))
    }

    fn read(&self, public: &Path) -> Option<SshKey> {
        let path = public.with_extension("");
        if public.extension()? != "pub" || !path.is_file() {
            return None;
        }
        let line = std::fs::read_to_string(public).ok()?.trim().to_owned();
        let mut parts = line.splitn(3, ' ');
        let kind = kind(parts.next()?)?;
        parts.next()?;
        let name = parts.next().unwrap_or_default().to_owned();
        let file = path.to_string_lossy();
        // Opened with no passphrase, to see whether it needs one.
        let args = ["-y", "-P", "", "-f", &*file];
        let has_passphrase = match ssh_keygen(&self.program, &self.env, None, &args) {
            Ok(_) => Some(false),
            Err(failure) => is_wrong_passphrase(&failure.message).then_some(true),
        };
        Some(SshKey {
            path,
            kind,
            name,
            public: line,
            has_passphrase,
        })
    }
}

/// `ED25519` for `ssh-ed25519`, `ECDSA` for `ecdsa-sha2-nistp256`; `None` for anything but a key.
fn kind(written: &str) -> Option<String> {
    let kind = match written.strip_prefix("sk-") {
        Some(kind) => kind.split('@').next()?,
        None => written,
    };
    let kind = kind.strip_prefix("ssh-").unwrap_or(kind);
    let kind = kind.split('-').next()?;
    let is_known = matches!(kind, "ed25519" | "rsa" | "dss" | "ecdsa");
    is_known.then(|| kind.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_type_of_a_key_is_read_from_its_public_part() {
        for (written, expected) in [
            ("ssh-ed25519", Some("ED25519")),
            ("ssh-rsa", Some("RSA")),
            ("ecdsa-sha2-nistp256", Some("ECDSA")),
            ("sk-ssh-ed25519@openssh.com", Some("ED25519")),
            ("ssh-ed25519-cert-v01@openssh.com", Some("ED25519")),
            ("-----BEGIN", None),
        ] {
            assert_eq!(kind(written).as_deref(), expected, "{written}");
        }
    }
}
