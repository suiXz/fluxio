//! How the commits of the user are signed: the settings git keeps for all their repositories, and
//! what goes wrong.

use std::path::{Path, PathBuf};

use crate::actions::GitFailure;
use crate::identity::UserConfig;

/// What signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningKind {
    Ssh,
    Gpg,
    /// A choice of the user that Fluxio only shows.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signing {
    /// Commits are not signed without it.
    pub kind: Option<SigningKind>,
    /// As git has it: the file of an SSH key, or the id of a GPG one.
    pub key: String,
    /// Annotated tags are signed too.
    pub tags: bool,
}

/// A key of GPG that can sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpgKey {
    pub fingerprint: String,
    /// The name and the email address of its owner.
    pub owner: String,
}

/// Why nothing could be signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SigningProblem {
    /// The key is not there any more; empty when none was chosen.
    NoKey(String),
    NoGpg,
    /// GPG has no window of its own to ask for a passphrase.
    CannotAsk,
    /// The user did not give the passphrase.
    GaveUp,
    Other,
}

/// What a repository can decide by itself.
const OWN: &str =
    r"^(commit\.gpgsign|tag\.gpgsign|tag\.forcesignannotated|user\.signingkey|gpg\.format)$";

// Errors of GPG.
const NO_PINENTRY: u32 = 85;
const CANCELED: u32 = 99;
const FULLY_CANCELED: u32 = 198;
const NO_TERMINAL: u32 = 32870;

impl UserConfig {
    pub fn signing(&self) -> Signing {
        let kind = || match &*self.get("gpg.format") {
            "ssh" => SigningKind::Ssh,
            "" | "openpgp" => SigningKind::Gpg,
            _ => SigningKind::Other,
        };
        Signing {
            kind: self.is_on("commit.gpgSign").then(kind),
            key: self.get("user.signingKey"),
            tags: self.is_on("tag.forceSignAnnotated") || self.is_on("tag.gpgSign"),
        }
    }

    /// Writes only what changes; commits are signed last, once the rest is there.
    pub fn set_signing(&self, signing: &Signing) -> Result<(), GitFailure> {
        let format = match signing.kind {
            Some(SigningKind::Ssh) => Some("ssh"),
            Some(SigningKind::Gpg) => Some("openpgp"),
            Some(SigningKind::Other) | None => None,
        };
        if let Some(format) = format {
            let known = self.get("gpg.format");
            if known != format && !(known.is_empty() && format == "openpgp") {
                self.set("gpg.format", format)?;
            }
            if self.get("user.signingKey") != signing.key {
                self.set("user.signingKey", &signing.key)?;
            }
        }
        let tags = signing.tags && signing.kind.is_some();
        if !tags && self.is_on("tag.gpgSign") {
            // It would sign the light tags too, which cannot be.
            self.set("tag.gpgSign", "false")?;
        }
        let wanted = [
            ("tag.forceSignAnnotated", tags),
            ("commit.gpgSign", signing.kind.is_some()),
        ];
        for (key, on) in wanted {
            if self.is_on(key) != on {
                self.set(key, if on { "true" } else { "false" })?;
            }
        }
        Ok(())
    }

    /// The keys of GPG that can sign; nothing without GPG.
    pub fn gpg_keys(&self) -> Option<Vec<GpgKey>> {
        let own = ["gpg.openpgp.program", "gpg.program"].map(|key| self.get(key));
        let program = own.into_iter().find(|own| !own.is_empty());
        let program = program
            .unwrap_or_else(|| "gpg".into())
            .replace('\'', r"'\''");
        // Started by git, which looks where it will when it signs.
        let list = "--batch --list-secret-keys --with-colons";
        let alias = format!("alias.fluxio-gpg-keys=!'{program}' {list}");
        let mut command = self.command(Path::new("/"));
        command.args(["-c", &alias, "fluxio-gpg-keys"]);
        let said = command.output().ok().filter(|said| said.status.success())?;
        Some(read_keys(&String::from_utf8_lossy(&said.stdout)))
    }

    /// Whether the repository in `folder` has settings of its own for the signatures.
    pub fn signs_apart(&self, folder: &Path) -> bool {
        let mut command = self.command(folder);
        command.args(["config", "--local", "--get-regexp", OWN]);
        command.output().is_ok_and(|said| said.status.success())
    }
}

/// The file that a setting of git names, when it is one of the home folder of the user.
pub fn key_file(written: &str, home: &Path) -> PathBuf {
    match written.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(written),
    }
}

/// How to write a file in a setting, so that it is good on another computer too.
pub fn written_key_file(file: &Path, home: &Path) -> String {
    match file.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display().to_string().replace('\\', "/")),
        Err(_) => file.display().to_string(),
    }
}

/// Reads the list of GPG: a key that can sign, then its fingerprint and its owner.
fn read_keys(list: &str) -> Vec<GpgKey> {
    let mut keys: Vec<GpgKey> = Vec::new();
    let mut is_wanted = false;
    for line in list.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        let field = |at: usize| fields.get(at).copied().unwrap_or_default();
        match field(0) {
            "sec" => {
                // Expired, revoked or disabled keys do not sign any more.
                let is_dead = matches!(field(1), "e" | "r" | "d" | "i");
                is_wanted = !is_dead && field(11).contains('S');
                if is_wanted {
                    keys.push(GpgKey {
                        fingerprint: String::new(),
                        owner: String::new(),
                    });
                }
            }
            "ssb" => is_wanted = false,
            "fpr" if is_wanted => {
                if let Some(key) = keys.last_mut() {
                    key.fingerprint = field(9).to_owned();
                }
            }
            // The first one is the main one.
            "uid" => {
                if let Some(key) = keys.last_mut().filter(|key| key.owner.is_empty()) {
                    key.owner = field(9).replace("\\x3a", ":");
                }
            }
            _ => {}
        }
    }
    keys.retain(|key| !key.fingerprint.is_empty());
    keys
}

/// Reads why a signature failed in what git says; the words of git are translated, those of GPG
/// that are read here and of `ssh-keygen` are not.
pub(crate) fn explain(message: &str) -> Option<SigningProblem> {
    let after = |start: &str| {
        let rest = message.split_once(start)?.1;
        Some(rest.trim_start_matches('"'))
    };
    if let Some(rest) = after("Couldn't load public key ") {
        let file = rest.split(": ").next().unwrap_or(rest);
        return Some(SigningProblem::NoKey(file.trim_end_matches(':').to_owned()));
    }
    if let Some(rest) = after("No private key found for public key ") {
        let file = rest.split('"').next().unwrap_or(rest);
        return Some(SigningProblem::NoKey(file.to_owned()));
    }
    if message.contains("gpg.ssh.defaultKeyCommand") {
        return Some(SigningProblem::NoKey(String::new()));
    }
    if message.contains("[GNUPG:]") {
        let failure = after("[GNUPG:] FAILURE sign ").and_then(|rest| rest.lines().next());
        // The rest of the number only says which program it comes from.
        let code = failure.and_then(|code| Some(code.trim().parse::<u32>().ok()? & 0xffff));
        return Some(if let Some(rest) = after("[GNUPG:] INV_SGNR ") {
            let line = rest.lines().next().unwrap_or(rest);
            let key = line.split_once(' ').map_or("", |(_, key)| key);
            SigningProblem::NoKey(key.to_owned())
        } else {
            match code {
                Some(CANCELED | FULLY_CANCELED) => SigningProblem::GaveUp,
                Some(NO_PINENTRY | NO_TERMINAL) => SigningProblem::CannotAsk,
                _ => SigningProblem::Other,
            }
        });
    }
    // Git says it in the language of the user, and GPG has said nothing.
    let gpg = message.lines().any(|line| {
        let words = line.split_once(": ").map_or(line, |(_, words)| words);
        words.starts_with("gpg ")
    });
    gpg.then_some(SigningProblem::NoGpg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_what_is_missing() {
        let no_key = |key: &str| Some(SigningProblem::NoKey(key.into()));
        let gpg = "error: gpg failed to sign the data:\n";
        for (message, expected) in [
            (
                "error: Couldn't load public key /a b/none.pub: No such file or directory?",
                no_key("/a b/none.pub"),
            ),
            (
                "error: No private key found for public key \"/a/id.pub\"?",
                no_key("/a/id.pub"),
            ),
            (
                "fatal: either user.signingkey or gpg.ssh.defaultKeyCommand needs to be configured",
                no_key(""),
            ),
            (
                &*format!(
                    "{gpg}[GNUPG:] INV_SGNR 9 Alice <alice@example.com>\n[GNUPG:] FAILURE sign 17"
                ),
                no_key("Alice <alice@example.com>"),
            ),
            (
                &*format!(
                    "{gpg}[GNUPG:] PINENTRY_LAUNCHED 15 curses\n[GNUPG:] FAILURE sign 83918950"
                ),
                Some(SigningProblem::CannotAsk),
            ),
            (
                &*format!("{gpg}[GNUPG:] PINENTRY_LAUNCHED 15 mac\n[GNUPG:] FAILURE sign 83886179"),
                Some(SigningProblem::GaveUp),
            ),
            (
                &*format!("{gpg}(no gpg output)"),
                Some(SigningProblem::NoGpg),
            ),
            ("the hook says no", None),
        ] {
            assert_eq!(explain(message), expected, "{message}");
        }
    }

    #[test]
    fn only_the_gpg_keys_that_sign_are_listed() {
        let list = "sec:u:255:22:C773:179:::u:::scSC:::+::ed25519:::0:\n\
                    fpr:::::::::4976:\n\
                    uid:u::::17::06::Alice \\x3a Martin <alice@example.com>::::::::::0:\n\
                    uid:u::::17::07::Alice <other@example.com>::::::::::0:\n\
                    ssb:u:255:18:AAAA:179::::::e:::+::cv25519::\n\
                    fpr:::::::::BBBB:\n\
                    sec:e:255:22:C53E:179:::u:::scSC:::+::ed25519:::0:\n\
                    fpr:::::::::9CFA:\n\
                    uid:e::::17::08::Bob <bob@example.com>::::::::::0:\n";
        let alice = GpgKey {
            fingerprint: "4976".into(),
            owner: "Alice : Martin <alice@example.com>".into(),
        };
        assert_eq!(read_keys(list), [alice]);
    }

    #[test]
    fn a_key_of_the_home_folder_is_written_without_it() {
        let home = Path::new("/home/alice");
        let file = home.join(".ssh/id_ed25519.pub");
        assert_eq!(written_key_file(&file, home), "~/.ssh/id_ed25519.pub");
        assert_eq!(key_file("~/.ssh/id_ed25519.pub", home), file);
        assert_eq!(key_file("/keys/a.pub", home), Path::new("/keys/a.pub"));
    }
}
