use std::path::Path;

use fluxio_update::publish::{DESCRIPTION, publish};
use fluxio_update::signature::{PrivateKey, PublicKey};
use fluxio_update::{Release, Version};

const VERSION: Version = Version(1, 1, 0);

fn key() -> (PrivateKey, PublicKey) {
    let private = PrivateKey::read(&PrivateKey::make().unwrap()).unwrap();
    let public = PublicKey::read(&private.public()).unwrap();
    (private, public)
}

fn files(folder: &Path) {
    for name in [
        "Fluxio-1.1.0-arm64.dmg",
        "Fluxio-1.1.0-arm64.dmg.sha256",
        "Fluxio-1.1.0-x86_64.AppImage",
        "Fluxio-1.1.0-x64-setup.exe",
    ] {
        std::fs::write(folder.join(name), name).unwrap();
    }
}

#[test]
fn each_system_finds_its_file() {
    let (folder, (private, public)) = (tempfile::tempdir().unwrap(), key());
    files(folder.path());
    publish(folder.path(), VERSION, "- New.\n", &private, &public).unwrap();
    let text = std::fs::read_to_string(folder.path().join(DESCRIPTION)).unwrap();
    let release = Release::read(&text, &public).unwrap();
    assert_eq!(
        (release.version, release.notes.as_str()),
        (VERSION, "- New.")
    );
    for (system, name) in [
        ("macos-aarch64", "Fluxio-1.1.0-arm64.dmg"),
        ("linux-x86_64", "Fluxio-1.1.0-x86_64.AppImage"),
        ("windows-x86_64", "Fluxio-1.1.0-x64-setup.exe"),
    ] {
        assert_eq!(release.file(system).unwrap().name, name);
    }
}

#[test]
fn a_version_that_could_not_be_installed_is_not_described() {
    let (folder, (private, public)) = (tempfile::tempdir().unwrap(), key());
    files(folder.path());
    let (_, other) = key();
    let refused = publish(folder.path(), VERSION, "", &private, &other);
    assert!(refused.unwrap_err().to_string().contains("would refuse"));

    std::fs::remove_file(folder.path().join("Fluxio-1.1.0-x64-setup.exe")).unwrap();
    let missing = publish(folder.path(), VERSION, "", &private, &public);
    assert!(missing.unwrap_err().to_string().contains("-setup.exe"));
    assert!(!folder.path().join(DESCRIPTION).exists());
}
