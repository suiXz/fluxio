//! The file of the settings: reading it or writing it never loses what the user chose.

use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::settings::Settings;

const FILE: &str = "settings.json";
/// Copy of the last file that was replaced without being understood as a whole.
const BACKUP: &str = "settings.backup.json";
/// To raise when a field changes its meaning: an older Fluxio then copies the file before writing it.
const VERSION: u64 = 1;

/// The settings as they are written.
#[derive(serde::Serialize)]
struct Written<'a> {
    version: u64,
    #[serde(flatten)]
    settings: &'a Settings,
}

/// The settings as they were read; `whole` when nothing was left out.
struct Read {
    settings: Settings,
    whole: bool,
}

impl Settings {
    /// What can be read of the file, and the defaults for the rest.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE))
            .map(|bytes| read(&bytes).settings)
            .unwrap_or_default()
    }

    /// Writes a temporary file then renames it, so a crash never leaves half a file. The views go
    /// through `change_settings`, that tells when it fails.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let file = dir.join(FILE);
        match std::fs::read(&file) {
            Ok(bytes) if read(&bytes).whole => {}
            Ok(bytes) => std::fs::write(dir.join(BACKUP), bytes)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let written = Written {
            version: VERSION,
            settings: self,
        };
        let temp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(&temp, serde_json::to_vec_pretty(&written)?)?;
        std::fs::rename(temp, file)
    }
}

fn read(bytes: &[u8]) -> Read {
    let (mut settings, whole) = match serde_json::from_slice::<Settings>(bytes) {
        Ok(settings) => (settings, true),
        Err(_) => (read_in_pieces(bytes), false),
    };
    let version = settings.other.remove("version");
    let newer = version.and_then(|version| version.as_u64()) > Some(VERSION);
    Read {
        settings,
        whole: whole && !newer,
    }
}

fn read_in_pieces(bytes: &[u8]) -> Settings {
    let reads = |value| serde_json::from_value::<Settings>(value).is_ok();
    serde_json::from_slice(bytes)
        .ok()
        .and_then(|value| readable(value, &reads))
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

/// What `reads` accepts of `value`: all of it, or else its entries that can be read alone.
fn readable(value: Value, reads: &dyn Fn(Value) -> bool) -> Option<Value> {
    if reads(value.clone()) {
        return Some(value);
    }
    let kept: Value = match value {
        Value::Object(entries) => entries
            .into_iter()
            .filter_map(|(key, value)| {
                let alone = |value| reads(Map::from_iter([(key.clone(), value)]).into());
                let kept = readable(value, &alone)?;
                Some((key, kept))
            })
            .collect(),
        Value::Array(items) => items
            .into_iter()
            .filter_map(|item| readable(item, &|item| reads(vec![item].into())))
            .collect(),
        _ => return None,
    };
    reads(kept.clone()).then_some(kept)
}
