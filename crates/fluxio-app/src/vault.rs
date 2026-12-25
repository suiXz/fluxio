//! Where the system keeps the secrets of the user.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gpui_kit::{App, AppContext, Global, Task};

use crate::host::System;

/// What every secret is filed under.
const SERVICE: &str = "Fluxio";

/// Keeps secrets, each under a name.
pub trait Vault: Send + Sync {
    /// Whether secrets can be kept; a Linux session may have no keyring, and only asking it tells.
    fn is_there(&self, cx: &App) -> Task<bool>;
    fn read(&self, name: &str, cx: &App) -> Task<Option<String>>;
    /// Whether the secret is now kept.
    fn write(&self, name: &str, secret: &str, cx: &App) -> Task<bool>;
    fn remove(&self, name: &str, cx: &App) -> Task<()>;
}

/// The vault in use; without it, nothing is kept after Fluxio closes.
#[derive(Clone)]
pub struct UsedVault(pub Arc<dyn Vault>);

impl Global for UsedVault {}

pub fn vault(cx: &App) -> Option<Arc<dyn Vault>> {
    cx.try_global::<UsedVault>().map(|vault| vault.0.clone())
}

/// Uses the vault of this system.
pub fn use_system_vault(cx: &mut App) {
    cx.set_global(UsedVault(match System::HERE {
        System::Mac => Arc::new(Keychain::default()),
        System::Windows | System::Linux => Arc::new(Credentials),
    }));
}

/// The credentials of Windows, or the keyring of a Linux session.
struct Credentials;

fn address(name: &str) -> String {
    format!("{SERVICE}:{name}")
}

impl Vault for Credentials {
    fn is_there(&self, cx: &App) -> Task<bool> {
        let answer = cx.read_credentials(SERVICE);
        cx.background_spawn(async move { answer.await.is_ok() })
    }

    fn read(&self, name: &str, cx: &App) -> Task<Option<String>> {
        let kept = cx.read_credentials(&address(name));
        cx.background_spawn(async move {
            let (_, secret) = kept.await.ok()??;
            String::from_utf8(secret).ok()
        })
    }

    fn write(&self, name: &str, secret: &str, cx: &App) -> Task<bool> {
        let written = cx.write_credentials(&address(name), SERVICE, secret.as_bytes());
        cx.background_spawn(async move { written.await.is_ok() })
    }

    fn remove(&self, name: &str, cx: &App) -> Task<()> {
        let removed = cx.delete_credentials(&address(name));
        cx.background_spawn(async move { drop(removed.await) })
    }
}

/// The keychain of macOS, through the program Apple gives: macOS knows Fluxio by its
/// signature, which changes with every version, and would ask for the password of the session each time.
#[derive(Clone)]
pub struct Keychain {
    pub program: PathBuf,
    /// Another keychain than the one of the session.
    pub file: Option<PathBuf>,
}

impl Default for Keychain {
    fn default() -> Self {
        Self {
            program: "/usr/bin/security".into(),
            file: None,
        }
    }
}

impl Keychain {
    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(&self.program);
        command.args([name, "-s", SERVICE]);
        command
    }

    pub fn find(&self, name: &str) -> Option<String> {
        let mut command = self.command("find-generic-password");
        let output = command
            .args(["-a", &plain(name), "-w"])
            .args(&self.file)
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let said = String::from_utf8(output.stdout).ok()?;
        output.status.success().then(|| from_plain(said.trim_end()))
    }

    pub fn add(&self, name: &str, secret: &str) -> bool {
        // Given as an argument, the secret would show in the list of the programs that run.
        let mut line = format!(
            "add-generic-password -U -s {SERVICE} -a {} -w {}",
            plain(name),
            plain(secret)
        );
        if let Some(file) = &self.file {
            line += &format!(" \"{}\"", file.display());
        }
        let written = || -> std::io::Result<()> {
            let mut child = Command::new(&self.program)
                .arg("-i")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            if let Some(mut input) = child.stdin.take() {
                writeln!(input, "{line}")?;
            }
            child.wait().map(drop)
        };
        // It does not say when a line has failed.
        written().is_ok() && self.find(name).as_deref() == Some(secret)
    }

    pub fn delete(&self, name: &str) {
        let mut command = self.command("delete-generic-password");
        let _ = command
            .args(["-a", &plain(name)])
            .args(&self.file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl Vault for Keychain {
    fn is_there(&self, _: &App) -> Task<bool> {
        Task::ready(true)
    }

    fn read(&self, name: &str, cx: &App) -> Task<Option<String>> {
        let (keychain, name) = (self.clone(), name.to_owned());
        cx.background_spawn(async move { keychain.find(&name) })
    }

    fn write(&self, name: &str, secret: &str, cx: &App) -> Task<bool> {
        let (keychain, name, secret) = (self.clone(), name.to_owned(), secret.to_owned());
        cx.background_spawn(async move { keychain.add(&name, &secret) })
    }

    fn remove(&self, name: &str, cx: &App) -> Task<()> {
        let (keychain, name) = (self.clone(), name.to_owned());
        cx.background_spawn(async move { keychain.delete(&name) })
    }
}

/// The text in letters that `security` reads and writes as they are.
fn plain(text: &str) -> String {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b);
    text.bytes()
        .map(|b| match is_plain(b) {
            true => char::from(b).to_string(),
            false => format!("%{b:02X}"),
        })
        .collect()
}

fn from_plain(text: &str) -> String {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let code = part
            .get(..2)
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.extend(code);
        bytes.extend(part.get(2..).unwrap_or_default().bytes());
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_text_comes_back_as_it_was() {
        for text in ["", "ghp_abc", "é 'a\" \\ %41 \n", "https://me@a.test"] {
            let written = plain(text);
            assert!(written.is_ascii() && !written.contains([' ', '"', '\'', '\n']));
            assert_eq!(from_plain(&written), text);
        }
    }

    /// With a keychain of its own: the one of the user is left alone.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_keychain_keeps_and_forgets_any_secret() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my test.keychain");
        let security = |args: &[&str]| {
            let mut command = Command::new("/usr/bin/security");
            assert!(command.args(args).arg(&file).status().unwrap().success());
        };
        security(&["create-keychain", "-p", "test"]);
        let keychain = Keychain {
            file: Some(file.clone()),
            ..Default::default()
        };
        let name = "https://git.example.test René";
        assert_eq!(keychain.find(name), None);
        for secret in ["ghp_abc", "é 'a\" \\ %41"] {
            assert!(keychain.add(name, secret));
            assert_eq!(keychain.find(name).as_deref(), Some(secret));
        }
        keychain.delete(name);
        assert_eq!(keychain.find(name), None);
        security(&["delete-keychain"]);
    }
}
