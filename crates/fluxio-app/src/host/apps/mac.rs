//! macOS: an application is a folder with its name, that `open` starts.

use std::path::{Path, PathBuf};

use super::{AppKind, Arg, ExternalApp};

/// The first one installed is used until the user picks one.
fn known(kind: AppKind) -> &'static [&'static str] {
    match kind {
        AppKind::Editor => &[
            "PhpStorm",
            "WebStorm",
            "IntelliJ IDEA",
            "PyCharm",
            "GoLand",
            "RustRover",
            "CLion",
            "RubyMine",
            "Zed",
            "Cursor",
            "Visual Studio Code",
            "Sublime Text",
            "Nova",
            "BBEdit",
            "TextEdit",
        ],
        AppKind::Terminal => &["iTerm", "Ghostty", "Warp", "Terminal"],
    }
}

pub fn folders(home: &Path) -> Vec<PathBuf> {
    vec![
        "/Applications".into(),
        home.join("Applications"),
        "/System/Applications".into(),
        "/System/Applications/Utilities".into(),
    ]
}

pub fn find(kind: AppKind, folders: &[PathBuf]) -> Vec<ExternalApp> {
    let found = known(kind).iter().filter_map(|name| {
        let mut places = folders
            .iter()
            .map(|folder| folder.join(format!("{name}.app")));
        picked(&places.find(|path| path.is_dir())?)
    });
    found.collect()
}

/// Always names the application: macOS alone could run a script instead of showing it.
pub fn picked(path: &Path) -> Option<ExternalApp> {
    if path.extension()? != "app" || !path.is_dir() {
        return None;
    }
    let name = path.file_stem()?.to_str()?.to_owned();
    Some(ExternalApp {
        key: name.clone(),
        name,
        path: path.to_path_buf(),
        program: "/usr/bin/open".into(),
        args: vec![Arg::text("-a"), Arg::text(path), Arg::TARGET],
    })
}
