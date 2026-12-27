mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::git;
use fluxio_core::{Head, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{GitFailure, GitProblem};
use fluxio_git::create::{CloneProgress, CloneRequest, Creator, look_at_folder};
use fluxio_git::programs::TerminalEnv;
use fluxio_testkit::{program, slashed};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    creator: Creator,
}

/// `lib` with one commit, and a git whose SSH is the script `ssh`.
fn fixture(ssh: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let lib = base.join("lib");
    std::fs::create_dir(&lib).unwrap();
    git(&lib, &["init", "-q", "-b", "main"]);
    std::fs::write(lib.join("a.txt"), "a").unwrap();
    git(&lib, &["add", "a.txt"]);
    git(&lib, &["commit", "-q", "-m", "first"]);
    let ssh = slashed(&program(&base.join("ssh"), ssh));
    let options = format!("-c protocol.file.allow=always -c core.sshCommand='{ssh}'");
    let script = format!("exec git {options} \"$@\"");
    let program = program(&base.join("git-for-tests"), &script);
    Fixture {
        _dir: dir,
        base,
        creator: Creator {
            program,
            env: TerminalEnv::default(),
        },
    }
}

impl Fixture {
    fn request(&self, address: &str) -> CloneRequest {
        CloneRequest {
            address: address.to_owned(),
            folder: self.base.join("new/copy"),
            submodules: true,
            scope: Default::default(),
            without_folders: false,
            profile: None,
        }
    }

    fn lib(&self) -> String {
        slashed(&self.base.join("lib"))
    }

    /// `main`, which holds a submodule cloned from `address`.
    fn main_with_submodule(&self, address: &str) -> String {
        let main = self.base.join("main");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        let lib = self.lib();
        let allow = ["-c", "protocol.file.allow=always"];
        let add = ["submodule", "add", "-q", &lib, "vendor"];
        git(&main, &[&allow[..], &add[..]].concat());
        git(
            &main,
            &[
                "config",
                "-f",
                ".gitmodules",
                "submodule.vendor.url",
                address,
            ],
        );
        git(&main, &["add", ".gitmodules"]);
        git(&main, &["commit", "-q", "-m", "add lib"]);
        main.display().to_string()
    }

    fn clone(&self, request: &CloneRequest) -> Result<(), GitFailure> {
        let never = AtomicBool::new(false);
        self.creator.clone_repository(request, &never, |_| {})
    }

    /// Stops the clone once `when` is true, and gives the time git took to end.
    fn stop_when(
        &self,
        request: &CloneRequest,
        when: impl Fn(&CloneProgress) -> bool + Sync,
    ) -> Duration {
        let cancelled = AtomicBool::new(false);
        let mut stopped = Instant::now();
        let result = self.creator.clone_repository(request, &cancelled, |news| {
            if when(&news) {
                cancelled.store(true, Ordering::Relaxed);
                stopped = Instant::now();
            }
        });
        assert_eq!(result, Err(GitFailure::default()));
        stopped.elapsed()
    }
}

#[test]
fn a_clone_makes_the_folders_and_follows_the_remote() {
    let f = fixture("exit 1");
    let request = f.request(&format!(" {} ", f.lib()));
    f.clone(&request).unwrap();
    assert_eq!(
        std::fs::read_to_string(request.folder.join("a.txt")).unwrap(),
        "a"
    );
    let repo = GixRepository::open(&request.folder).unwrap();
    let tracking = repo.tracking().unwrap();
    assert_eq!(tracking[0].upstream.as_ref().unwrap().name, "origin/main");
}

#[test]
fn a_clone_tells_how_far_it_is() {
    let f = fixture("exit 1");
    let request = f.request(&fluxio_testkit::file_url(&f.base.join("lib")));
    let mut seen = Vec::new();
    let never = AtomicBool::new(false);
    let result = f
        .creator
        .clone_repository(&request, &never, |news| seen.push(news));
    result.unwrap();
    assert!(
        seen.iter().any(|news| news.percent == Some(100)),
        "{seen:?}"
    );
}

#[test]
fn submodules_come_only_when_asked() {
    let f = fixture("exit 1");
    let mut request = f.request(&f.main_with_submodule(&f.lib()));
    f.clone(&request).unwrap();
    assert!(request.folder.join("vendor/a.txt").exists());
    request.folder = f.base.join("alone");
    request.submodules = false;
    f.clone(&request).unwrap();
    assert!(!request.folder.join("vendor/a.txt").exists());
}

#[test]
fn a_repository_whose_submodule_fails_is_kept() {
    let f = fixture("exit 1");
    let request = f.request(&f.main_with_submodule("/nowhere/lib"));
    let failure = f.clone(&request).unwrap_err();
    assert!(failure.done, "{failure:?}");
    assert!(failure.message.contains("/nowhere/lib"), "{failure:?}");
    assert!(GixRepository::open(&request.folder).is_ok());
}

#[test]
fn what_cannot_be_cloned_is_refused_before_git_runs() {
    let f = fixture("exit 1");
    let mut request = f.request("  ");
    let problem = |request: &CloneRequest| f.clone(request).unwrap_err().problem;
    assert_eq!(problem(&request), Some(GitProblem::EmptyUrl));
    request.address = f.lib();
    request.folder = "copy".into();
    assert_eq!(
        problem(&request),
        Some(GitProblem::RelativePath("copy".into()))
    );
    request.folder = f.base.join("lib");
    let full = GitProblem::FolderNotEmpty(request.folder.clone());
    assert_eq!(problem(&request), Some(full));
    request.folder = f.base.join("lib/a.txt");
    let file = GitProblem::FolderNotEmpty(request.folder.clone());
    assert_eq!(problem(&request), Some(file));
}

#[test]
fn a_failure_leaves_nothing_and_hides_the_password() {
    let f = fixture("exit 1");
    let request = f.request("nothing://me:secret@example.test/a.git");
    let failure = f.clone(&request).unwrap_err();
    assert!(!failure.done);
    assert!(
        !failure.message.is_empty() && !failure.message.contains("secret"),
        "{failure:?}"
    );
    assert!(!request.folder.exists());
}

#[test]
fn an_unknown_ssh_server_is_explained() {
    let f = fixture("echo 'Host key verification failed.' >&2\nexit 255");
    let failure = f.clone(&f.request("ssh://example.test/a.git")).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::UnknownHost));
    assert!(failure.message.starts_with("Host key"), "{failure:?}");
}

#[test]
fn a_stopped_clone_leaves_nothing() {
    let f = fixture("exec sleep 60");
    let request = f.request("ssh://example.test/a.git");
    let cancelled = AtomicBool::new(false);
    let took = std::thread::scope(|scope| {
        let clone = scope.spawn(|| f.creator.clone_repository(&request, &cancelled, |_| {}));
        while !request.folder.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let asked = Instant::now();
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(clone.join().unwrap(), Err(GitFailure::default()));
        asked.elapsed()
    });
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert!(!request.folder.exists());
}

#[test]
fn a_clone_stopped_as_git_ends_leaves_nothing_either() {
    let mut f = fixture("exit 1");
    // The last words of git come once it has ended, or too late to be heard: it is then tried again.
    let script = "mkdir -p new/copy/.git\n(sleep 0.03; echo 'Receiving objects: 100%' >&2) &";
    f.creator.program = program(&f.base.join("quick-git"), script);
    let request = f.request("ssh://example.test/a.git");
    let cancelled = AtomicBool::new(false);
    let stop = |_| cancelled.store(true, Ordering::Relaxed);
    let mut result = Ok(());
    while !cancelled.load(Ordering::Relaxed) {
        let _ = std::fs::remove_dir_all(&request.folder);
        result = f.creator.clone_repository(&request, &cancelled, stop);
    }
    assert_eq!(result, Err(GitFailure::default()));
    assert!(!request.folder.exists());
}

#[test]
fn a_clone_stopped_in_its_submodules_leaves_nothing_either() {
    let f = fixture("exec sleep 60");
    let request = f.request(&f.main_with_submodule("ssh://example.test/lib.git"));
    let took = f.stop_when(&request, |news| news.in_submodules);
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert!(!request.folder.exists());
}

#[test]
fn an_empty_folder_is_emptied_but_kept() {
    let f = fixture("exec sleep 60");
    let request = f.request(&f.main_with_submodule("ssh://example.test/lib.git"));
    std::fs::create_dir_all(&request.folder).unwrap();
    f.stop_when(&request, |news| news.in_submodules);
    assert_eq!(look_at_folder(&request.folder).entries, 0);
    assert!(request.folder.is_dir());
}

#[test]
fn a_new_repository_keeps_the_files_of_its_folder() {
    let f = fixture("exit 1");
    let folder = f.base.join("notes");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("todo.txt"), "x").unwrap();
    assert_eq!(look_at_folder(&folder).entries, 1);
    f.creator.init_repository(&folder, "trunk").unwrap();
    let head = GixRepository::open(&folder).unwrap().head().unwrap();
    let name = "trunk".to_owned();
    assert_eq!(head, Head::Unborn { name });
    assert_eq!(
        std::fs::read_to_string(folder.join("todo.txt")).unwrap(),
        "x"
    );
}

#[test]
fn a_new_repository_can_make_its_folder() {
    let f = fixture("exit 1");
    let folder = f.base.join("a/b");
    f.creator.init_repository(&folder, "main").unwrap();
    assert!(look_at_folder(&folder).is_repository);
}

#[test]
fn a_repository_that_cannot_be_made_is_refused_before_git_runs() {
    let f = fixture("exit 1");
    let problem = |folder: &Path, branch: &str| {
        let failure = f.creator.init_repository(folder, branch).unwrap_err();
        failure.problem.unwrap()
    };
    let (lib, new) = (f.base.join("lib"), f.base.join("new"));
    assert_eq!(
        problem(&new, "a..b"),
        GitProblem::InvalidName("a..b".into())
    );
    assert_eq!(
        problem(Path::new("new"), "main"),
        GitProblem::RelativePath("new".into())
    );
    assert_eq!(
        problem(&lib, "main"),
        GitProblem::AlreadyRepository(lib.clone())
    );
    assert!(!new.exists());
}

#[test]
fn a_folder_inside_a_repository_is_seen() {
    let f = fixture("exit 1");
    let look = look_at_folder(&f.base.join("lib/sub/deep"));
    assert_eq!(look.inside, Some(f.base.join("lib")));
    assert!(!look.is_repository);
    assert!(look_at_folder(&f.base.join("lib")).is_repository);
    assert_eq!(look_at_folder(&f.base.join("other")).inside, None);
}

#[test]
fn a_bare_repository_is_one_already() {
    let f = fixture("exit 1");
    git(&f.base, &["init", "-q", "--bare", "bare"]);
    assert!(look_at_folder(&f.base.join("bare")).is_repository);
}

#[test]
fn the_first_branch_follows_the_settings_of_the_user() {
    let mut f = fixture("exit 1");
    let named = |f: &Fixture, name: &str| {
        let script = format!("exec git -c init.defaultBranch='{name}' \"$@\"");
        program(&f.base.join("git-with-a-name"), &script)
    };
    f.creator.program = named(&f, "trunk");
    assert_eq!(f.creator.first_branch(), "trunk");
    // Git refuses such a name later: the window must not propose it.
    f.creator.program = named(&f, "a..b");
    assert_eq!(f.creator.first_branch(), "main");
}
