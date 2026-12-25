//! The command laid out as the installer does it, with a Fluxio that only writes down what it is given.

use std::env::consts::EXE_SUFFIX;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fluxio_testkit::{program, real_path};

struct Computer {
    dir: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let computer = Self { dir };
        for folder in ["My Programs/bin", "home", "work/sub folder"] {
            fs::create_dir_all(computer.path(folder)).unwrap();
        }
        // A link rather than a copy: a program just written can be busy, except on Windows.
        let command = env!("CARGO_BIN_EXE_fluxio-command");
        let place = computer.command();
        let done = fs::hard_link(command, &place).or_else(|_| fs::copy(command, &place).map(drop));
        done.unwrap();
        // It waits to be asked, so that a command that waits for it is noticed. The shell does it all by
        // itself: another program takes long to start on Windows.
        let script = r#"i=0
            while [ ! -f asked ] && [ $i -lt 100000 ]; do i=$((i + 1)); done
            [ -f asked ] && { printf '%s\n' "$@"; echo end; } >given"#;
        program(&computer.path("My Programs/fluxio"), script);
        computer
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self) -> PathBuf {
        self.path(&format!("My Programs/bin/fluxio{EXE_SUFFIX}"))
    }

    /// Types the command in the folder `work`: whether it went well, and what it says of its errors.
    fn run(&self, args: &[&str]) -> (bool, String) {
        let said = self.path("said");
        let status = Command::new(self.command())
            .args(args)
            .current_dir(self.path("work"))
            .env("HOME", self.path("home"))
            .env("USERPROFILE", self.path("home"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&said).unwrap())
            .status();
        let said = fs::read_to_string(said).unwrap();
        (status.unwrap().success(), said)
    }

    /// What Fluxio was given: it is in the home folder, where nobody misses the folder it starts in.
    fn given(&self) -> Vec<String> {
        fs::write(self.path("home/asked"), "").unwrap();
        let start = Instant::now();
        loop {
            let text = fs::read_to_string(self.path("home/given")).unwrap_or_default();
            if let Some(given) = text.strip_suffix("end\n") {
                return given.lines().map(str::to_owned).collect();
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{text:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn it_opens_a_folder_and_frees_the_terminal() {
    let folders: [(&[&str], &str); 3] = [
        (&[], "work"),
        (&["sub folder"], "work/sub folder"),
        (&[".."], "."),
    ];
    for (args, folder) in folders {
        let computer = Computer::new();
        assert_eq!(computer.run(args), (true, String::new()));
        let given = computer.given();
        assert_eq!(given.len(), 1, "{given:?}");
        let opened = Path::new(&given[0]);
        assert!(opened.is_absolute(), "{given:?}");
        assert_eq!(real_path(opened), real_path(&computer.path(folder)));
    }
}

#[test]
fn what_is_not_a_folder_is_told_in_the_terminal() {
    let computer = Computer::new();
    fs::write(computer.path("work/notes.txt"), "").unwrap();
    for name in ["missing", "notes.txt"] {
        let (done, said) = computer.run(&[name]);
        assert!(!done);
        assert!(said.contains(name), "{said}");
    }
}

#[test]
fn a_fluxio_that_is_gone_is_told_too() {
    let computer = Computer::new();
    let app = format!("My Programs/fluxio{EXE_SUFFIX}");
    fs::remove_file(computer.path(&app)).unwrap();
    let (done, said) = computer.run(&[]);
    assert!(!done);
    assert!(said.contains("My Programs"), "{said}");
}
