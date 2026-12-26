//! Whether the signature of a commit is good, as git says it.

use std::io::Write;
use std::path::{Path, PathBuf};

use fluxio_core::{CommitId, SigningKind};

use crate::identity::UserConfig;
use crate::signing::key_file;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Good,
    /// Nothing here can tell: the key is not known, or its program is missing.
    Unknown,
    /// The signature or its key had an end date, now past.
    Expired,
    Revoked,
    /// The commit is not the one that was signed.
    False,
}

/// What is known of a signature; its texts are empty when git does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub verdict: Verdict,
    /// Who signed, when the key is known here.
    pub by: String,
    /// The file of an SSH key of the user, or what identifies the key.
    pub key: String,
}

impl Checked {
    /// When git cannot even be asked.
    pub fn unknown() -> Self {
        Self {
            verdict: Verdict::Unknown,
            by: String::new(),
            key: String::new(),
        }
    }
}

/// The programs that check signatures, and their name when the user has not chosen another one.
const PROGRAMS: [(&str, &str); 4] = [
    ("gpg.program", "gpg"),
    ("gpg.openpgp.program", ""),
    ("gpg.ssh.program", "ssh-keygen"),
    ("gpg.x509.program", "gpgsm"),
];

impl UserConfig {
    /// Checks the signature of a commit of the repository at `root`. The SSH keys of the user, in
    /// `keys` and `home`, are known without any setting.
    pub fn check_signature(
        &self,
        root: &Path,
        id: &CommitId,
        kind: SigningKind,
        keys: Option<&Path>,
        home: Option<&Path>,
    ) -> Option<Checked> {
        let mut command = self.command(root);
        // Only the user says what runs: showing a commit must not start a program that the
        // settings of the repository name.
        let gpg = self.get("gpg.program");
        for (key, usual) in PROGRAMS {
            let chosen = match key {
                "gpg.program" => gpg.clone(),
                _ => self.get(key),
            };
            let program = [&*chosen, usual, &*gpg, "gpg"];
            let program = program.into_iter().find(|name| !name.is_empty())?;
            command.args(["-c", &format!("{key}={program}")]);
        }
        let own = (kind == SigningKind::Ssh && !self.knows_signers(root))
            .then(|| OwnKeys::write(self, keys, home))
            .flatten();
        if let Some(own) = &own {
            let file = own.file.display();
            command.args(["-c", &format!("gpg.ssh.allowedSignersFile={file}")]);
        }
        command.args(["log", "-1", "--no-show-signature", "--no-patch"]);
        command.args(["--format=%G?%x00%GS%x00%GK%x00%GG", id.as_str(), "--"]);
        let said = command.output().ok().filter(|said| said.status.success())?;
        let mut checked = read(&String::from_utf8_lossy(&said.stdout))?;
        if let Some(own) = &own
            && let Some((by, file)) = own.named(&checked.by)
        {
            checked.by = by;
            checked.key = file;
        }
        Some(checked)
    }

    /// Whether git has a list of the SSH keys it can trust.
    fn knows_signers(&self, root: &Path) -> bool {
        let mut command = self.command(root);
        command.args(["config", "--get", "gpg.ssh.allowedSignersFile"]);
        command.output().is_ok_and(|said| said.status.success())
    }
}

/// Reads what git says of a signature, field after field.
fn read(said: &str) -> Option<Checked> {
    let mut fields = said.trim_end().splitn(4, '\0');
    let [state, by, key, words] = [(); 4].map(|()| fields.next().unwrap_or_default().trim());
    let verdict = match state {
        // Its key is there, even if the user has not said how far to trust it.
        "G" => Verdict::Good,
        "U" if !by.is_empty() => Verdict::Good,
        "X" | "Y" => Verdict::Expired,
        "R" => Verdict::Revoked,
        // Git says the same when the program to check with does not run.
        "B" if !words.is_empty() => Verdict::False,
        "U" | "B" | "E" | "N" => Verdict::Unknown,
        _ => return None,
    };
    Some(Checked {
        verdict,
        by: by.to_owned(),
        key: key.to_owned(),
    })
}

/// The SSH keys of the user, in a file that git reads and that goes away with this.
struct OwnKeys {
    file: PathBuf,
    email: String,
    names: Vec<String>,
}

impl OwnKeys {
    fn write(git: &UserConfig, keys: Option<&Path>, home: Option<&Path>) -> Option<Self> {
        let folder = keys.and_then(|keys| std::fs::read_dir(keys).ok());
        let files = folder.into_iter().flatten().flatten();
        let mut files: Vec<PathBuf> = files.map(|file| file.path()).collect();
        files.retain(|file| file.extension().is_some_and(|end| end == "pub"));
        files.sort();
        let signing = git.get("user.signingKey");
        let signing = home.map(|home| key_file(&signing, home));
        files.extend(signing.filter(|file| file.is_absolute()));
        let (mut lines, mut names) = (String::new(), Vec::new());
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            // The type and the key, without the comment.
            let mut words = text.split_whitespace();
            let (Some(kind), Some(key)) = (words.next(), words.next()) else {
                continue;
            };
            if !kind.contains('-') || !key.starts_with("AAAA") {
                continue;
            }
            lines.push_str(&format!("{} {kind} {key}\n", signer(names.len())));
            let name = file.file_stem().unwrap_or_default();
            names.push(name.to_string_lossy().into_owned());
        }
        let mut name = [0; 16];
        getrandom::fill(&mut name).ok()?;
        let name = format!("fluxio-keys-{:032x}", u128::from_ne_bytes(name));
        let file = std::env::temp_dir().join(name);
        let mut made = std::fs::File::create_new(&file).ok()?;
        let own = Self {
            file,
            email: git.get("user.email"),
            names,
        };
        made.write_all(lines.as_bytes()).ok()?;
        Some(own)
    }

    /// The email address of the user and the name of the key, for a name written in the file.
    fn named(&self, by: &str) -> Option<(String, String)> {
        let name = (0..self.names.len()).find(|i| signer(*i) == by)?;
        let name = &self.names[name];
        let by = match self.email.is_empty() {
            true => name,
            false => &self.email,
        };
        Some((by.clone(), name.clone()))
    }
}

impl Drop for OwnKeys {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// How the key at this place is called in the file.
fn signer(place: usize) -> String {
    format!("fluxio-key-{place}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_of_git_says_what_the_signature_is_worth() {
        for (said, verdict) in [
            ("G\0Alice\0A1\0good", Verdict::Good),
            ("U\0Alice\0A1\0good", Verdict::Good),
            ("U\0\0SHA256:x\0No principal matched.", Verdict::Unknown),
            ("E\0\0A1\0No public key", Verdict::Unknown),
            ("X\0Alice\0A1\0expired", Verdict::Expired),
            ("Y\0Alice\0A1\0expired", Verdict::Expired),
            ("R\0Alice\0A1\0revoked", Verdict::Revoked),
            ("B\0Alice\0A1\0BAD signature", Verdict::False),
            ("B\0\0\0\n", Verdict::Unknown),
            ("N\0\0\0\n", Verdict::Unknown),
        ] {
            assert_eq!(read(said).unwrap().verdict, verdict, "{said:?}");
        }
        assert_eq!(read(""), None);
    }
}
