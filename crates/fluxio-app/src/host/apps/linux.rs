//! Linux: the files that fill the menu of the desktop describe the applications.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::desktop_entry::DesktopEntry;
use super::{AppKind, AppPlaces, Arg, ExternalApp};

/// These come first, in this order, and the other ones follow by name.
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
            "Rider",
            "Zed",
            "Cursor",
            "Visual Studio Code",
            "VSCodium",
            "Sublime Text",
            "Kate",
            "Text Editor",
        ],
        AppKind::Terminal => &[
            "Ghostty",
            "Warp",
            "kitty",
            "Alacritty",
            "WezTerm",
            "Ptyxis",
            "Console",
            "Terminal",
            "Konsole",
            "Xfce Terminal",
            "MATE Terminal",
            "QTerminal",
            "LXTerminal",
        ],
    }
}

/// Where a user keeps what they installed for themselves.
pub fn own_data(home: &Path, variable: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    let own = variable("XDG_DATA_HOME").filter(|folder| !folder.is_empty());
    own.map_or_else(|| home.join(".local/share"), PathBuf::from)
}

/// An application of the user comes before one of the computer.
pub fn folders(home: &Path, variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let own = own_data(home, variable);
    let shared = list(variable("XDG_DATA_DIRS"), "/usr/local/share:/usr/share");
    // Flatpak and Snap have places of their own, which not every session is told about.
    let flatpak = own.join("flatpak/exports/share");
    let others = ["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"];
    let places = [own]
        .into_iter()
        .chain(shared)
        .chain([flatpak])
        .chain(others.map(PathBuf::from));
    let mut seen = HashSet::new();
    places
        .map(|place| place.join("applications"))
        .filter(|folder| seen.insert(folder.clone()))
        .collect()
}

pub fn programs(variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    list(variable("PATH"), "/usr/local/bin:/usr/bin:/bin")
}

fn list(value: Option<OsString>, usual: &str) -> Vec<PathBuf> {
    let value = value.and_then(|value| value.into_string().ok());
    let value = value.unwrap_or_else(|| usual.to_owned());
    value.split(':').map(PathBuf::from).collect()
}

pub fn find(kind: AppKind, places: &AppPlaces, language: &str) -> Vec<ExternalApp> {
    let mut seen = HashSet::new();
    let files = places.folders.iter().flat_map(|folder| folder.read_dir());
    let files = files
        .flat_map(|files| files.flatten())
        .filter(|file| file.path().extension().is_some_and(|e| e == "desktop"))
        // The first file with a name replaces the next ones, even to hide the application.
        .filter(|file| seen.insert(file.file_name()));
    let mut apps: Vec<_> = files
        .filter_map(|file| std::fs::read_to_string(file.path()).ok())
        .filter_map(|text| described(kind, &DesktopEntry::read(&text), places, language))
        .collect();
    apps.sort_by_key(|app| (rank(kind, &app.key), app.name.to_lowercase()));
    apps.dedup_by(|next, app| next.key == app.key);
    apps
}

/// Its place among the known ones; some have a version or an edition in their name.
fn rank(kind: AppKind, name: &str) -> usize {
    let known = known(kind);
    let same = |known: &&str| {
        let rest = name.strip_prefix(known);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    known.iter().position(same).unwrap_or(known.len())
}

/// The application of a file, if it does what is wanted and is installed.
fn described(
    kind: AppKind,
    entry: &DesktopEntry,
    places: &AppPlaces,
    language: &str,
) -> Option<ExternalApp> {
    let categories: &[&str] = match kind {
        AppKind::Editor => &["TextEditor", "IDE"],
        AppKind::Terminal => &["TerminalEmulator"],
    };
    // An editor made for a terminal would open nowhere.
    let unwanted = ["NoDisplay", "Hidden", "Terminal"].map(|key| entry.is(key));
    if !entry.is_one_of(categories) || unwanted.contains(&true) {
        return None;
    }
    if let Some(needed) = entry.text("TryExec") {
        program(needed, places)?;
    }
    let mut command = entry.command()?.into_iter();
    let path = program(command.next()?.text.to_str()?, places)?;
    let args = match kind {
        AppKind::Editor => told_the_file(command.collect()),
        AppKind::Terminal => told_the_folder(command.collect(), entry),
    };
    Some(ExternalApp {
        key: entry.text("Name")?.to_owned(),
        name: entry.name(language)?.to_owned(),
        program: path.clone(),
        path,
        args,
    })
}

/// An editor that names no place for the file gets it last.
fn told_the_file(mut args: Vec<Arg>) -> Vec<Arg> {
    if args.iter().all(|arg| arg.target.is_none()) {
        args.push(Arg::TARGET);
    }
    args
}

/// A terminal opens the folder it starts in, unless its file says how to tell it.
/// <https://github.com/Vladimir-csp/xdg-terminal-exec>
fn told_the_folder(mut args: Vec<Arg>, entry: &DesktopEntry) -> Vec<Arg> {
    // A Ghostty already open would take the folder of its last window.
    args.retain(|arg| arg.target.is_none() && arg.text != "--gtk-single-instance=true");
    let option = entry
        .text("X-TerminalArgDir")
        .or_else(|| entry.text("TerminalArgDir"));
    match option {
        Some(option) if option.ends_with('=') => {
            let text = option.into();
            args.push(Arg {
                text,
                ..Arg::TARGET
            });
        }
        Some(option) if !option.is_empty() => args.extend([Arg::text(option), Arg::TARGET]),
        _ => {}
    }
    args
}

pub fn picked(kind: AppKind, path: &Path) -> Option<ExternalApp> {
    let name = path.file_name()?.to_str()?;
    is_program(path).then(|| ExternalApp::program(kind, name, path))
}

/// Where a program is, given in full or by its name.
fn program(name: &str, places: &AppPlaces) -> Option<PathBuf> {
    let mut places = places.programs.iter().map(|folder| folder.join(name));
    places.find(|path| is_program(path))
}

fn is_program(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|file| file.is_file() && may_run(&file))
}

#[cfg(unix)]
fn may_run(file: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    file.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn may_run(_: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::super::Launch;
    use super::*;

    /// A computer whose applications are in `own`, then in `shared`.
    struct Computer {
        dir: tempfile::TempDir,
        places: AppPlaces,
    }

    impl Computer {
        fn new(programs: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let [own, shared, bin] = ["own", "shared", "bin"].map(|name| dir.path().join(name));
            for folder in [&own, &shared, &bin] {
                std::fs::create_dir(folder).unwrap();
            }
            for name in programs {
                let program = bin.join(name);
                std::fs::write(&program, "").unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let may_run = std::fs::Permissions::from_mode(0o755);
                    std::fs::set_permissions(&program, may_run).unwrap();
                }
            }
            let places = AppPlaces {
                system: super::super::System::Linux,
                folders: vec![own, shared, dir.path().join("missing")],
                programs: vec![dir.path().join("missing"), bin],
            };
            Self { dir, places }
        }

        fn describe(&self, file: &str, lines: &str) {
            let text = format!("[Desktop Entry]\nType=Application\n{lines}\n");
            std::fs::write(self.dir.path().join(file), text).unwrap();
        }

        fn names(&self, kind: AppKind, language: &str) -> Vec<String> {
            let apps = find(kind, &self.places, language).into_iter();
            apps.map(|app| app.name).collect()
        }

        /// How the only application of this kind opens `/work/a b`.
        fn launch(&self, kind: AppKind) -> Launch {
            let apps = find(kind, &self.places, "en");
            assert_eq!(apps.len(), 1);
            apps[0].launch(Path::new("/work/a b"))
        }
    }

    #[test]
    fn the_folders_are_those_of_the_user_then_of_the_computer() {
        let home = Path::new("/home/alice");
        let none = |_: &str| None;
        assert_eq!(
            folders(home, &none),
            [
                "/home/alice/.local/share/applications",
                "/usr/local/share/applications",
                "/usr/share/applications",
                "/home/alice/.local/share/flatpak/exports/share/applications",
                "/var/lib/flatpak/exports/share/applications",
                "/var/lib/snapd/desktop/applications",
            ]
            .map(PathBuf::from)
        );
        let said = |name: &str| match name {
            "XDG_DATA_HOME" => Some("/data".into()),
            "XDG_DATA_DIRS" => Some("/shared/:/var/lib/flatpak/exports/share".into()),
            _ => None,
        };
        assert_eq!(
            folders(home, &said),
            [
                "/data/applications",
                "/shared/applications",
                "/var/lib/flatpak/exports/share/applications",
                "/data/flatpak/exports/share/applications",
                "/var/lib/snapd/desktop/applications",
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn known_editors_come_first_and_the_others_by_name() {
        let computer = Computer::new(&["edit"]);
        for (file, name) in [
            ("a", "mousepad"),
            ("b", "Zed Preview"),
            ("c", "Pluma"),
            ("d", "PhpStorm 2026.3"),
            ("e", "Kate"),
        ] {
            let lines = format!("Name={name}\nExec=edit %F\nCategories=Utility;TextEditor;");
            computer.describe(&format!("shared/{file}.desktop"), &lines);
        }
        assert_eq!(
            computer.names(AppKind::Editor, "en"),
            [
                "PhpStorm 2026.3",
                "Zed Preview",
                "Kate",
                "mousepad",
                "Pluma"
            ]
        );
        assert!(computer.names(AppKind::Terminal, "en").is_empty());
    }

    #[test]
    fn only_what_can_open_a_file_in_a_window_is_an_editor() {
        let computer = Computer::new(&["edit"]);
        for (file, lines) in [
            ("vim", "Exec=edit %F\nTerminal=true\nCategories=TextEditor;"),
            (
                "url",
                "Exec=edit %U\nNoDisplay=true\nCategories=TextEditor;",
            ),
            ("gone", "Exec=edit %F\nHidden=true\nCategories=TextEditor;"),
            ("removed", "Exec=removed %F\nCategories=TextEditor;"),
            ("half", "Exec=edit\nTryExec=removed\nCategories=TextEditor;"),
            ("viewer", "Exec=edit %F\nCategories=Graphics;Viewer;"),
            ("broken", "Exec=edit \"%F\nCategories=TextEditor;"),
        ] {
            let lines = format!("Name={file}\n{lines}");
            computer.describe(&format!("shared/{file}.desktop"), &lines);
        }
        computer.describe("shared/note.txt", "Name=Note\nExec=edit\nCategories=IDE;");
        assert!(computer.names(AppKind::Editor, "en").is_empty());
    }

    #[test]
    fn a_file_of_the_user_replaces_the_one_of_the_computer() {
        let computer = Computer::new(&["edit"]);
        let editor = |name: &str, more: &str| {
            format!("Name={name}\nExec=edit\nCategories=TextEditor;\n{more}")
        };
        computer.describe("shared/kate.desktop", &editor("Kate", ""));
        computer.describe("shared/zed.desktop", &editor("Zed", ""));
        computer.describe("own/kate.desktop", &editor("Kate", "NoDisplay=true"));
        // The same application, installed in two ways.
        computer.describe("own/dev.zed.Zed.desktop", &editor("Zed", ""));
        assert_eq!(computer.names(AppKind::Editor, "en"), ["Zed"]);
    }

    #[test]
    fn an_application_keeps_its_key_in_every_language() {
        let computer = Computer::new(&["edit"]);
        computer.describe(
            "shared/text.desktop",
            "Name=Text Editor\nName[fr]=Éditeur de texte\nExec=edit %U\nCategories=TextEditor;",
        );
        let apps = find(AppKind::Editor, &computer.places, "fr");
        assert_eq!(apps[0].name, "Éditeur de texte");
        assert!(apps[0].is("Text Editor"));
        let path = computer.places.programs[1].join("edit");
        assert!(apps[0].is(path.to_str().unwrap()));
    }

    #[test]
    fn an_editor_gets_the_file_where_it_wants_it_or_last() {
        for (exec, args) in [
            (
                "edit --reuse %F --wait",
                vec!["--reuse", "/work/a b", "--wait"],
            ),
            ("edit --new", vec!["--new", "/work/a b"]),
            ("edit @@u %U @@", vec!["@@u", "file:///work/a%20b", "@@"]),
        ] {
            let computer = Computer::new(&["edit"]);
            let lines = format!("Name=Zed\nExec={exec}\nCategories=IDE;");
            computer.describe("shared/zed.desktop", &lines);
            let launch = computer.launch(AppKind::Editor);
            assert_eq!(launch.program, computer.places.programs[1].join("edit"));
            assert_eq!(launch.args, args, "{exec}");
            assert_eq!(launch.folder, None);
        }
    }

    #[test]
    fn only_a_program_can_be_picked() {
        let computer = Computer::new(&["my-editor"]);
        let bin = &computer.places.programs[1];
        let picked = |path: &Path| picked(AppKind::Editor, path).map(|app| app.name);
        assert_eq!(picked(&bin.join("my-editor")).unwrap(), "my-editor");
        for other in [bin.clone(), bin.join("gone"), PathBuf::new()] {
            assert_eq!(picked(&other), None, "{other:?}");
        }
        // Windows has nothing that tells a script from a program.
        #[cfg(unix)]
        {
            let script = computer.dir.path().join("notes");
            std::fs::write(&script, "").unwrap();
            assert_eq!(picked(&script), None);
        }
    }

    #[test]
    fn a_terminal_starts_in_the_folder_unless_it_wants_to_be_told() {
        let folder = PathBuf::from("/work/a b");
        for (lines, args, starts) in [
            ("Exec=term %U", vec![], Some(folder.clone())),
            ("Exec=term start", vec!["start"], Some(folder)),
            (
                "Exec=term --gtk-single-instance=true\nX-TerminalArgDir=--working-directory=",
                vec!["--working-directory=/work/a b"],
                None,
            ),
            (
                "Exec=term\nTerminalArgDir=--workdir",
                vec!["--workdir", "/work/a b"],
                None,
            ),
        ] {
            let computer = Computer::new(&["term"]);
            let lines = format!("Name=Term\nCategories=System;TerminalEmulator;\n{lines}");
            computer.describe("shared/term.desktop", &lines);
            let launch = computer.launch(AppKind::Terminal);
            assert_eq!(launch.args, args, "{lines}");
            assert_eq!(launch.folder, starts, "{lines}");
        }
    }
}
