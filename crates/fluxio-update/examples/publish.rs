//! Makes the key that signs the updates of Fluxio, and signs a version with it.
//!
//! - `publish key <file>`: the private key goes to this file, the public one to the app;
//! - `publish sign <folder> <version> <notes>`: describes the files of the folder in `update.json`,
//!   with the private key in the variable `UPDATE_KEY`.

use std::io::{self, Write};
use std::path::Path;

use fluxio_update::publish::publish;
use fluxio_update::signature::{PrivateKey, PublicKey};

/// The key that the app is built with.
const PUBLIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fluxio-app/update-key.txt");

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["key", file] => make_key(Path::new(file)),
        ["sign", folder, version, notes] => sign(Path::new(folder), version, Path::new(notes)),
        _ => Err(io::Error::other(
            "usage: publish key <file> | publish sign <folder> <version> <notes>",
        )),
    }
}

fn make_key(file: &Path) -> io::Result<()> {
    let failed = || io::Error::other("no key could be made");
    let private = PrivateKey::make().ok_or_else(failed)?;
    let public = PrivateKey::read(&private).ok_or_else(failed)?.public();
    let mut options = std::fs::OpenOptions::new();
    // Another key would leave the versions installed without updates.
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(private.as_bytes())?;
    std::fs::write(PUBLIC, format!("{public}\n"))?;
    println!("Private key, to keep secret: {}", file.display());
    println!("Public key, to commit: crates/fluxio-app/update-key.txt");
    Ok(())
}

fn sign(folder: &Path, version: &str, notes: &Path) -> io::Result<()> {
    let version = version
        .parse()
        .map_err(|_| io::Error::other(format!("{version} is not a version")))?;
    let private = std::env::var("UPDATE_KEY").ok();
    let private = private.and_then(|key| PrivateKey::read(key.trim()));
    let private = private.ok_or_else(|| io::Error::other("UPDATE_KEY is not a private key"))?;
    let public = PublicKey::read(std::fs::read_to_string(PUBLIC)?.trim());
    let public = public.ok_or_else(|| io::Error::other(format!("{PUBLIC} has no key")))?;
    let notes = std::fs::read_to_string(notes)?;
    publish(folder, version, &notes, &private, &public)
}
