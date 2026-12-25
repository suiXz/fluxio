//! Windows: an application is a program, in the folder its installer proposes or in another one that
//! it declares.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rust_i18n::t;

use super::{AppKind, AppPlaces, Arg, ExternalApp};

/// Known applications and their program, in a folder that may also bear a version.
/// The first one installed is used until the user picks one.
fn known(kind: AppKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        AppKind::Editor => &[
            ("PhpStorm", "PhpStorm/bin/phpstorm64.exe"),
            ("WebStorm", "WebStorm/bin/webstorm64.exe"),
            ("IntelliJ IDEA", "IntelliJ IDEA/bin/idea64.exe"),
            ("PyCharm", "PyCharm/bin/pycharm64.exe"),
            ("GoLand", "GoLand/bin/goland64.exe"),
            ("RustRover", "RustRover/bin/rustrover64.exe"),
            ("CLion", "CLion/bin/clion64.exe"),
            ("RubyMine", "RubyMine/bin/rubymine64.exe"),
            ("Rider", "JetBrains Rider/bin/rider64.exe"),
            ("Zed", "Zed/Zed.exe"),
            ("Cursor", "cursor/Cursor.exe"),
            ("Visual Studio Code", "Microsoft VS Code/Code.exe"),
            ("VSCodium", "VSCodium/VSCodium.exe"),
            ("Sublime Text", "Sublime Text/sublime_text.exe"),
            ("Notepad++", "Notepad++/notepad++.exe"),
            (NOTEPAD, "notepad.exe"),
        ],
        AppKind::Terminal => &[
            (WINDOWS_TERMINAL, "wt.exe"),
            ("PowerShell", "PowerShell/7/pwsh.exe"),
            ("Git Bash", "Git/git-bash.exe"),
            (
                "Windows PowerShell",
                "WindowsPowerShell/v1.0/powershell.exe",
            ),
            (COMMAND_PROMPT, "cmd.exe"),
        ],
    }
}

const NOTEPAD: &str = "Notepad";
const WINDOWS_TERMINAL: &str = "Windows Terminal";
const COMMAND_PROMPT: &str = "Command Prompt";

pub fn folders(home: &Path, variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let folder = |name, usual: PathBuf| variable(name).map_or(usual, PathBuf::from);
    let own = folder("LOCALAPPDATA", home.join("AppData/Local"));
    let shared = folder("ProgramFiles", "C:/Program Files".into());
    let shared_32 = folder("ProgramFiles(x86)", "C:/Program Files (x86)".into());
    let windows = folder("SystemRoot", "C:/Windows".into());
    vec![
        own.join("Programs"),
        shared.join("JetBrains"),
        shared,
        shared_32,
        own.join("Microsoft/WindowsApps"),
        windows.join("System32"),
    ]
}

/// The folders of the applications that Windows can uninstall, wherever the user wanted them.
#[cfg(windows)]
pub fn declared() -> Vec<PathBuf> {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    const OWN: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const OLD: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let lists = [
        (CURRENT_USER, OWN),
        (LOCAL_MACHINE, OWN),
        (LOCAL_MACHINE, OLD),
    ];
    lists
        .iter()
        .flat_map(|(key, path)| locations(key, path))
        .collect()
}

#[cfg(not(windows))]
pub fn declared() -> Vec<PathBuf> {
    Vec::new()
}

/// The folder of each application of a list, for those that say it.
#[cfg(windows)]
fn locations(key: &windows_registry::Key, path: &str) -> Vec<PathBuf> {
    let Ok(list) = key.open(path) else {
        return Vec::new();
    };
    let names = list.keys().into_iter().flatten();
    let said = names.filter_map(|name| list.open(name).ok()?.get_string("InstallLocation").ok());
    let folders = said.map(|folder| PathBuf::from(folder.trim_matches('"')));
    folders.filter(|folder| folder.is_absolute()).collect()
}

pub fn find(kind: AppKind, places: &AppPlaces) -> Vec<ExternalApp> {
    let folders = places.folders.iter();
    let folders: Vec<_> = folders.map(|folder| (folder, names(folder))).collect();
    let found = known(kind).iter().filter_map(|&(name, program)| {
        let mut usual = folders.iter();
        let usual = usual.find_map(|(folder, names)| installed(folder, names, program));
        let path = usual.or_else(|| {
            let (_, inside) = program.split_once('/')?;
            let mut elsewhere = places.programs.iter().map(|folder| folder.join(inside));
            elsewhere.find(|path| is_there(path))
        })?;
        let mut app = ExternalApp::program(kind, name, &path);
        app.name = match name {
            NOTEPAD => t!("apps.notepad").into_owned(),
            WINDOWS_TERMINAL => t!("apps.windows_terminal").into_owned(),
            COMMAND_PROMPT => t!("apps.command_prompt").into_owned(),
            _ => app.name,
        };
        if name == WINDOWS_TERMINAL {
            // It opens the home folder unless told to stay where it starts.
            app.args = vec![Arg::text("-d"), Arg::text(".")];
        }
        Some(app)
    });
    found.collect()
}

pub fn picked(kind: AppKind, path: &Path) -> Option<ExternalApp> {
    let is_program = path.extension()?.eq_ignore_ascii_case("exe") && is_there(path);
    let name = path.file_stem()?.to_str()?;
    is_program.then(|| ExternalApp::program(kind, name, path))
}

/// The names in a folder.
fn names(folder: &Path) -> Vec<String> {
    let entries = folder.read_dir().into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// The program of an application in a folder that has these names: the newest of its versions.
fn installed(folder: &Path, names: &[String], program: &str) -> Option<PathBuf> {
    let place = folder.join(program);
    if is_there(&place) {
        return Some(place);
    }
    let (own, inside) = program.split_once('/')?;
    let versions = names
        .iter()
        .filter(|name| name.strip_prefix(own).is_some_and(|v| v.starts_with(' ')));
    let mut versions: Vec<_> = versions.collect();
    versions.sort_by_key(|name| numbers(name));
    let mut places = versions
        .iter()
        .rev()
        .map(|name| folder.join(name).join(inside));
    places.find(|place| is_there(place))
}

/// The numbers of a version, which text would sort wrongly.
fn numbers(name: &str) -> Vec<u64> {
    let parts = name.split(|c: char| !c.is_ascii_digit());
    parts.filter_map(|part| part.parse().ok()).collect()
}

/// Never follows a link: the Store gives programs that cannot be read, only started.
fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|file| !file.is_dir())
}

#[cfg(test)]
mod tests {
    use super::super::{Launch, System};
    use super::*;

    /// A computer with these programs, in the folders `own` and `shared`.
    fn computer(programs: &[&str]) -> (tempfile::TempDir, AppPlaces) {
        let dir = tempfile::tempdir().unwrap();
        for program in programs {
            let path = dir.path().join(program);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let folders = ["own", "shared", "missing"].map(|name| dir.path().join(name));
        let places = AppPlaces {
            system: System::Windows,
            folders: folders.to_vec(),
            programs: Vec::new(),
        };
        (dir, places)
    }

    /// The programs of these applications, from the folder of the test.
    fn programs(apps: &[ExternalApp], dir: &Path) -> Vec<String> {
        let paths = apps.iter().map(|app| app.path.strip_prefix(dir).unwrap());
        paths
            .map(|path| path.to_str().unwrap().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn the_folders_are_those_of_the_variables() {
        let none = |_: &str| None;
        let home = Path::new("C:/Users/alice");
        assert_eq!(
            folders(home, &none),
            [
                "C:/Users/alice/AppData/Local/Programs",
                "C:/Program Files/JetBrains",
                "C:/Program Files",
                "C:/Program Files (x86)",
                "C:/Users/alice/AppData/Local/Microsoft/WindowsApps",
                "C:/Windows/System32",
            ]
            .map(PathBuf::from)
        );
        let said = |name: &str| Some(format!("D:/{name}").into());
        assert_eq!(
            folders(home, &said)[1],
            Path::new("D:/ProgramFiles/JetBrains")
        );
    }

    #[test]
    fn the_newest_version_of_an_application_is_used() {
        let (dir, places) = computer(&[
            "shared/PhpStorm 2024.9/bin/phpstorm64.exe",
            "shared/PhpStorm 2024.10.1/bin/phpstorm64.exe",
            // Half removed: its folder stays, with what it wrote.
            "shared/PhpStorm 2025.1/bin/idea.properties",
            "shared/PhpStormer 2026/bin/phpstorm64.exe",
            "own/Zed/Zed.exe",
            "shared/Zed/Zed.exe",
        ]);
        let found = find(AppKind::Editor, &places);
        assert_eq!(
            programs(&found, dir.path()),
            [
                "shared/PhpStorm 2024.10.1/bin/phpstorm64.exe",
                "own/Zed/Zed.exe",
            ]
        );
        assert_eq!(found[0].name, "PhpStorm");
    }

    #[test]
    fn an_application_installed_elsewhere_is_found_where_it_says_it_is() {
        let (dir, mut places) = computer(&[
            "disk/ide/bin/phpstorm64.exe",
            "disk/My Zed/Zed.exe",
            "disk/Git/git-bash.exe",
            "own/Zed/Zed.exe",
        ]);
        places.programs = ["disk/gone", "disk/ide", "disk/My Zed", "disk/Git"]
            .map(|folder| dir.path().join(folder))
            .to_vec();
        assert_eq!(
            programs(&find(AppKind::Editor, &places), dir.path()),
            ["disk/ide/bin/phpstorm64.exe", "own/Zed/Zed.exe"]
        );
        assert_eq!(
            programs(&find(AppKind::Terminal, &places), dir.path()),
            ["disk/Git/git-bash.exe"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_folders_of_the_applications_are_read_in_the_registry() {
        let path = format!(r"Software\Fluxio test {}", std::process::id());
        let user = windows_registry::CURRENT_USER;
        let list = user
            .options()
            .read()
            .write()
            .create()
            .volatile()
            .open(&path);
        let list = list.unwrap();
        for (name, folder) in [
            ("A", Some(r"D:\Tools\Zed\")),
            ("B", Some(r#""D:\My Tools\Code""#)),
            ("C", Some("")),
            ("D", None),
        ] {
            let app = list.options().write().create().volatile().open(name);
            if let Some(folder) = folder {
                app.unwrap().set_string("InstallLocation", folder).unwrap();
            }
        }
        let found = locations(user, &path);
        user.remove_tree(&path).unwrap();
        assert_eq!(
            found,
            [r"D:\Tools\Zed", r"D:\My Tools\Code"].map(PathBuf::from)
        );
        assert!(locations(user, &path).is_empty());
    }

    #[test]
    fn an_editor_gets_the_file_and_a_terminal_starts_in_the_folder() {
        let (dir, places) = computer(&["own/Zed/Zed.exe", "own/wt.exe", "own/cmd.exe"]);
        let target = Path::new("C:/work; a");
        let [zed] = &find(AppKind::Editor, &places)[..] else {
            panic!("one editor");
        };
        let zed = zed.launch(target);
        assert_eq!((zed.args, zed.folder), (vec![target.into()], None));
        let terminals = find(AppKind::Terminal, &places);
        let launches: Vec<_> = terminals.iter().map(|app| app.launch(target)).collect();
        let launch = |program: &str, args: &[&str]| Launch {
            program: dir.path().join(program),
            args: args.iter().map(OsString::from).collect(),
            folder: Some(target.to_path_buf()),
        };
        let expected = [
            launch("own/wt.exe", &["-d", "."]),
            launch("own/cmd.exe", &[]),
        ];
        assert_eq!(launches, expected);
    }

    #[test]
    fn only_a_program_can_be_picked() {
        let (dir, _) = computer(&["own/Edit.EXE", "own/edit.bat"]);
        let picked = |name: &str| picked(AppKind::Editor, &dir.path().join("own").join(name));
        assert_eq!(picked("Edit.EXE").unwrap().name, "Edit");
        for other in ["edit.bat", "gone.exe", ""] {
            assert_eq!(picked(other), None, "{other}");
        }
    }
}
