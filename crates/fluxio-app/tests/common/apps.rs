//! A computer with the applications a test installs on it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fluxio_app::host::System;
use fluxio_app::host::apps::{AppPlaces, Launch};
use fluxio_app::open_with::OpenWith;
use gpui_kit::TestAppContext;

/// Where Windows has the applications of the tests; the other systems name them all alike.
const WINDOWS: [(&str, &str); 5] = [
    ("Zed", "Zed/Zed.exe"),
    ("PhpStorm", "PhpStorm 2026.3/bin/phpstorm64.exe"),
    ("Windows Terminal", "wt.exe"),
    ("Git Bash", "Git/git-bash.exe"),
    ("Calculator", "calc.exe"),
];

pub struct Computer {
    system: System,
    folder: PathBuf,
    started: Rc<RefCell<Vec<Launch>>>,
}

impl Computer {
    /// A computer of this system, that only notes what it is asked to start.
    pub fn new(cx: &mut TestAppContext, system: System, folder: &Path, apps: &[&str]) -> Self {
        let started = Rc::default();
        let computer = Self {
            system,
            folder: folder.to_path_buf(),
            started: Rc::clone(&started),
        };
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        for app in apps {
            computer.install(app);
        }
        let places = AppPlaces {
            system,
            folders: vec![folder.to_path_buf()],
            programs: vec![folder.join("bin")],
        };
        let open_with = OpenWith::new(places, move |launch| started.borrow_mut().push(launch));
        cx.update(|cx| cx.set_global(open_with));
        computer
    }

    /// Two terminals of this system, the first one used first.
    pub fn terminals(&self) -> [&'static str; 2] {
        match self.system {
            System::Mac => ["iTerm", "Ghostty"],
            System::Linux => ["Ghostty", "Console"],
            System::Windows => ["Windows Terminal", "Git Bash"],
        }
    }

    /// What is started for an application: its folder on macOS, its program elsewhere.
    fn place(&self, app: &str) -> PathBuf {
        match self.system {
            System::Mac => self.folder.join(format!("{app}.app")),
            System::Linux => self.folder.join("bin").join(app),
            System::Windows => {
                let (_, program) = WINDOWS.iter().find(|(name, _)| *name == app).unwrap();
                self.folder.join(program)
            }
        }
    }

    pub fn install(&self, app: &str) {
        let place = self.place(app);
        if self.system == System::Mac {
            return std::fs::create_dir_all(place).unwrap();
        }
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        make_program(&place);
        if self.system == System::Linux {
            let category = match app {
                "Zed" | "PhpStorm" => "TextEditor;IDE;",
                "Ghostty" | "Console" => "System;TerminalEmulator;",
                _ => "Utility;",
            };
            let said =
                format!("[Desktop Entry]\nName={app}\nExec={app} %F\nCategories={category}\n");
            std::fs::write(self.folder.join(format!("{app}.desktop")), said).unwrap();
        }
    }

    pub fn uninstall(&self, app: &str) {
        let place = self.place(app);
        let own = place.strip_prefix(&self.folder).unwrap();
        let own = self.folder.join(own.components().next().unwrap());
        match self.system {
            System::Linux => std::fs::remove_file(self.folder.join(format!("{app}.desktop"))),
            _ if own.is_dir() => std::fs::remove_dir_all(own),
            _ => std::fs::remove_file(own),
        }
        .unwrap();
    }

    /// Something in `folder` that can be picked as an application of this system.
    pub fn make_app(&self, folder: &Path, name: &str) -> PathBuf {
        let app = folder.join(match self.system {
            System::Mac => format!("{name}.app"),
            System::Linux => name.to_owned(),
            System::Windows => format!("{name}.exe"),
        });
        std::fs::create_dir_all(folder).unwrap();
        match self.system {
            System::Mac => std::fs::create_dir(&app).unwrap(),
            _ => make_program(&app),
        }
        app
    }

    /// The applications that were started, each with the path it opened.
    pub fn opened(&self) -> Vec<(String, PathBuf)> {
        self.started
            .borrow()
            .iter()
            .map(|launch| {
                let app = match self.system {
                    System::Mac => Path::new(&launch.args[1]),
                    _ => &launch.program,
                };
                let known = WINDOWS.iter().find(|(name, _)| self.place(name) == app);
                let name = app.file_stem().unwrap().to_string_lossy().into_owned();
                let name = known.map_or(name, |(name, _)| (*name).to_owned());
                let given = launch.args.last().map(PathBuf::from);
                (name, launch.folder.clone().or(given).unwrap())
            })
            .collect()
    }
}

/// A file that the system would run.
fn make_program(path: &Path) {
    std::fs::write(path, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
