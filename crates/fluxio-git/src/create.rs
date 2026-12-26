//! Makes a repository that is not there yet: clones one, or starts an empty one.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fluxio_core::without_secrets;

use crate::actions::{GitFailure, GitProblem, is_branch_name};
use crate::identity::UserConfig;
use crate::process::{self, Stop};
use crate::profile::ProfileConfig;
use crate::programs::TerminalEnv;
use crate::server;

/// The first branch when the user's settings name none.
const FIRST_BRANCH: &str = "main";

/// How long a stopped clone may still hold its files, and the pause between two tries.
const LET_GO: Duration = Duration::from_secs(3);
const TRY_EVERY: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloneRequest {
    /// Where the repository is: a web or SSH address, or a folder.
    pub address: String,
    /// The folder to make, given in full.
    pub folder: PathBuf,
    pub submodules: bool,
    pub scope: CloneScope,
    /// Only the files of the root come on the disk: the folders are chosen next.
    pub without_folders: bool,
    /// Who works in it, when it is not the user that git knows.
    pub profile: Option<ProfileConfig>,
}

/// What a clone receives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloneScope {
    #[default]
    Everything,
    /// Every commit, but the files of the old ones only come when they are needed.
    FilesOnDemand,
    /// As many commits of every branch, from its last one.
    LastCommits(NonZeroU32),
}

/// What git is doing during a clone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloneStage {
    #[default]
    Connecting,
    /// The server gathers what it will send.
    Preparing,
    Receiving,
    Resolving,
    WritingFiles,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloneProgress {
    pub stage: CloneStage,
    pub percent: Option<u8>,
    /// Bytes received so far.
    pub received: Option<u64>,
    /// Whether git has gone on to the submodules.
    pub in_submodules: bool,
    /// Whether the server sends every file, as it cannot leave the old ones out.
    pub sends_all: bool,
}

/// What is in the folder of a repository to create.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderLook {
    /// Files and folders at its top.
    pub entries: usize,
    pub is_repository: bool,
    /// The repository this folder is inside of.
    pub inside: Option<PathBuf>,
}

/// The user's git, where there is no repository yet.
#[derive(Clone, Debug)]
pub struct Creator {
    pub program: PathBuf,
    pub env: TerminalEnv,
}

impl Creator {
    /// Clones a repository, and leaves nothing behind once `cancelled` is set.
    ///
    /// A failure that is `done` left a repository all the same: only its submodules are missing.
    pub fn clone_repository(
        &self,
        request: &CloneRequest,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(CloneProgress),
    ) -> Result<(), GitFailure> {
        let folder = &request.folder;
        let address = request.address.trim();
        if address.is_empty() {
            return Err(GitProblem::EmptyUrl.into());
        }
        if !folder.is_absolute() {
            return Err(GitProblem::RelativePath(folder.clone()).into());
        }
        let existed = folder.exists();
        if existed && count(folder) != Some(0) {
            return Err(GitProblem::FolderNotEmpty(folder.clone()).into());
        }
        let mut command = process::git(&self.program, &self.env, &existing_parent(folder));
        // Git translates its progress, which must be read here.
        command.env("LANGUAGE", "en").args(["clone", "--progress"]);
        if request.submodules {
            command.arg("--recurse-submodules");
        }
        if request.without_folders {
            command.arg("--sparse");
        }
        // Git copies the whole of a folder of this computer, unless it is read like a server.
        match request.scope {
            CloneScope::Everything => {}
            CloneScope::FilesOnDemand => {
                command.args(["--no-local", "--filter=blob:none"]);
            }
            CloneScope::LastCommits(count) => {
                // With a single branch, the others would never come.
                command.args(["--no-local", "--no-single-branch", "--depth"]);
                command.arg(count.to_string());
            }
        }
        if let Some(profile) = &request.profile {
            let user = UserConfig {
                program: self.program.clone(),
                env: self.env.clone(),
            };
            for option in user.clone_options(profile) {
                command.arg("-c").arg(option);
            }
            // The submodules are cloned apart, without the settings of the new repository.
            if let Some(ssh) = user.profile_ssh(profile) {
                command.env("GIT_SSH_COMMAND", ssh);
            }
        }
        command.arg("--").arg(address).arg(folder);

        let mut reader = ProgressReader::default();
        let heard = |piece: &[u8]| {
            if let Some(news) = reader.read(piece) {
                progress(news);
            }
        };
        let result = process::run_whole(
            &mut command,
            &self.env,
            None,
            cancelled,
            false,
            Stop::Ask,
            heard,
        );
        // A stop can come just after the end of git.
        let stopped = cancelled.load(Ordering::Relaxed);
        let mut failure = match result {
            Ok(_) if !stopped => return Ok(()),
            Ok(_) => GitFailure::default(),
            Err(failure) => failure,
        };
        if stopped {
            // Git keeps the main repository when it is stopped in the submodules.
            clear(folder, existed);
            return Err(failure);
        }
        failure.done = folder.join(".git").exists();
        failure.message = without_secrets(&without_progress(&failure.message)).into_owned();
        if failure.problem.is_none() {
            failure.problem = server::explain(&failure.message, false);
        }
        Err(failure)
    }

    /// Starts an empty repository in `folder`, made if needed; the files there stay as they are.
    pub fn init_repository(&self, folder: &Path, branch: &str) -> Result<(), GitFailure> {
        if !is_branch_name(branch) {
            return Err(GitProblem::InvalidName(branch.to_owned()).into());
        }
        if !folder.is_absolute() {
            return Err(GitProblem::RelativePath(folder.to_path_buf()).into());
        }
        if is_repository(folder) {
            return Err(GitProblem::AlreadyRepository(folder.to_path_buf()).into());
        }
        let mut command = process::git(&self.program, &self.env, &existing_parent(folder));
        command
            .args(["init", "--quiet"])
            .arg(format!("--initial-branch={branch}"))
            .arg("--")
            .arg(folder);
        let never = AtomicBool::new(false);
        process::run(&mut command, None, &never, false, Stop::Kill, |_| {}).map(drop)
    }

    /// The same git, which has forgotten its login for `address` and asks for another one.
    pub fn forget_login(self, address: &str) -> Self {
        let env = server::forget_login(&self.program, &self.env, Path::new("/"), address);
        Self { env, ..self }
    }

    /// The name the user's settings give to a first branch.
    pub fn first_branch(&self) -> String {
        let mut command = process::git(&self.program, &self.env, Path::new("/"));
        command.args(["config", "--get", "init.defaultBranch"]);
        let said = command.output().ok().filter(|said| said.status.success());
        let name = said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned());
        name.filter(|name| is_branch_name(name))
            .unwrap_or_else(|| FIRST_BRANCH.to_owned())
    }
}

/// Looks at the folder of a repository to create, which may not exist.
pub fn look_at_folder(folder: &Path) -> FolderLook {
    let is_repository = is_repository(folder);
    let above = folder.ancestors().skip(1);
    FolderLook {
        entries: count(folder).unwrap_or_default(),
        is_repository,
        inside: above
            .filter(|parent| parent.join(".git").exists())
            .map(Path::to_path_buf)
            .next(),
    }
}

/// Whether the top of a repository is here, with its files or bare.
fn is_repository(folder: &Path) -> bool {
    let bare = || folder.join("HEAD").is_file() && folder.join("objects").is_dir();
    folder.join(".git").exists() || bare()
}

/// What a folder holds; nothing when it cannot be read as one.
fn count(folder: &Path) -> Option<usize> {
    std::fs::read_dir(folder).ok().map(Iterator::count)
}

/// The closest folder that exists: git must be started somewhere.
fn existing_parent(folder: &Path) -> PathBuf {
    let above = folder.ancestors().skip(1);
    above
        .filter(|parent| parent.is_dir())
        .map(Path::to_path_buf)
        .next()
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Removes what a stopped clone left in a folder that was missing or empty before it.
fn clear(folder: &Path, existed: bool) {
    // Windows keeps the folder of a program for a moment after it was killed.
    let end = Instant::now() + LET_GO;
    loop {
        remove_all(folder, existed);
        let is_gone = if existed {
            count(folder) == Some(0)
        } else {
            !folder.exists()
        };
        if is_gone || Instant::now() >= end {
            return;
        }
        std::thread::sleep(TRY_EVERY);
    }
}

/// Removes a folder, or only what it holds when it is to be kept.
fn remove_all(folder: &Path, keep: bool) {
    if !keep {
        let _ = std::fs::remove_dir_all(folder);
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // A link is removed, never followed.
        let _ = match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            true => std::fs::remove_dir_all(path),
            false => std::fs::remove_file(path),
        };
    }
}

/// Drops the lines git keeps rewriting, of which only the last state was ever on screen.
fn without_progress(message: &str) -> String {
    let lines = message.split('\n').map(|line| {
        let line = line.trim_end_matches('\r');
        line.rsplit('\r').next().unwrap_or(line)
    });
    let kept = lines.filter(|line| stage(line).is_none() && !line.starts_with("Cloning into"));
    kept.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// Follows a clone in what git writes, cut anywhere.
#[derive(Default)]
struct ProgressReader {
    line: Vec<u8>,
    clones: usize,
    last: CloneProgress,
}

impl ProgressReader {
    /// The state after this piece, when it has changed.
    fn read(&mut self, piece: &[u8]) -> Option<CloneProgress> {
        let before = self.last.clone();
        for &byte in piece {
            if byte != b'\r' && byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
            self.read_line(&line);
        }
        (self.last != before).then(|| self.last.clone())
    }

    fn read_line(&mut self, line: &str) {
        if line.starts_with("Cloning into") {
            self.clones += 1;
            self.last = CloneProgress {
                in_submodules: self.clones > 1,
                sends_all: self.last.sends_all,
                ..Default::default()
            };
        } else if line.contains("filtering not recognized by server") {
            self.last.sends_all = true;
        } else if let Some(stage) = stage(line) {
            self.last = CloneProgress {
                stage,
                percent: percent(line),
                received: received(line).or(self.last.received),
                in_submodules: self.last.in_submodules,
                sends_all: self.last.sends_all,
            };
        }
    }
}

fn stage(line: &str) -> Option<CloneStage> {
    let line = line.trim_start();
    if let Some(remote) = line.strip_prefix("remote: ") {
        let gathers = [
            "Enumerating objects",
            "Counting objects",
            "Compressing objects",
        ];
        let gathers = gathers.iter().any(|words| remote.starts_with(words));
        return gathers.then_some(CloneStage::Preparing);
    }
    let stages = [
        ("Receiving objects:", CloneStage::Receiving),
        ("Resolving deltas:", CloneStage::Resolving),
        ("Updating files:", CloneStage::WritingFiles),
    ];
    let found = stages.iter().find(|(words, _)| line.starts_with(words));
    found.map(|(_, stage)| *stage)
}

/// The number before the percent sign.
fn percent(line: &str) -> Option<u8> {
    let (before, _) = line.split_once('%')?;
    before.rsplit(' ').next()?.parse().ok()
}

/// Reads the size in `Receiving objects:  62% (5/8), 18.40 MiB | 2.00 MiB/s`.
fn received(line: &str) -> Option<u64> {
    let (_, after) = line.split_once("), ")?;
    let mut words = after.split([' ', ',']);
    let number: f64 = words.next()?.parse().ok()?;
    let unit = match words.next()? {
        "bytes" => 1_u64,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        _ => return None,
    };
    Some((number * unit as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps a file in its folder for a moment, like a program that has not quite ended.
    fn hold(file: PathBuf) {
        #[cfg(windows)]
        let release = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut alone = std::fs::OpenOptions::new();
            let held = alone.read(true).share_mode(0).open(file).unwrap();
            move || drop(held)
        };
        #[cfg(unix)]
        let release = {
            use std::os::unix::fs::PermissionsExt;
            let folder = file.parent().unwrap().to_path_buf();
            let allow = |mode| std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&folder, allow(0o555)).unwrap();
            move || drop(std::fs::set_permissions(&folder, allow(0o755)))
        };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            release();
        });
    }

    #[test]
    fn what_is_still_held_is_removed_once_let_go() {
        for existed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("copy");
            std::fs::create_dir_all(folder.join("lib")).unwrap();
            std::fs::write(folder.join("lib/a.txt"), "a").unwrap();
            hold(folder.join("lib/a.txt"));
            clear(&folder, existed);
            assert!(!folder.join("lib").exists(), "{existed}");
            assert_eq!(folder.exists(), existed);
        }
    }

    #[test]
    fn progress_is_read_whatever_the_cuts() {
        let said = "Cloning into 'a'...\nremote: Counting objects: 100% (8/8), done.\n\
                    Receiving objects:  62% (5/8), 18.50 MiB | 2.00 MiB/s\rResolving deltas:   0% (0/3)\r";
        for size in [1, 7, 4096] {
            let mut reader = ProgressReader::default();
            let pieces = said.as_bytes().chunks(size);
            let seen: Vec<_> = pieces.filter_map(|piece| reader.read(piece)).collect();
            let last = seen.last().unwrap();
            assert_eq!(last.stage, CloneStage::Resolving);
            assert_eq!(last.percent, Some(0));
            assert_eq!(last.received, Some(19_398_656));
            if size == 1 {
                let stages: Vec<_> = seen.iter().map(|news| (news.stage, news.percent)).collect();
                let expected = [
                    (CloneStage::Preparing, Some(100)),
                    (CloneStage::Receiving, Some(62)),
                    (CloneStage::Resolving, Some(0)),
                ];
                assert_eq!(stages, expected);
            }
        }
    }

    #[test]
    fn a_second_clone_is_the_one_of_a_submodule() {
        let mut reader = ProgressReader::default();
        reader.read(b"Cloning into 'a'...\nReceiving objects: 100% (8/8), 2.00 KiB, done.\n");
        assert!(!reader.last.in_submodules);
        assert_eq!(reader.last.received, Some(2048));
        let news = reader.read(b"Cloning into '/x/a/lib'...\n").unwrap();
        assert!(news.in_submodules);
        assert_eq!(news.received, None);
    }

    #[test]
    fn only_the_reason_of_a_failure_is_kept() {
        let said = "Cloning into 'a'...\nReceiving objects:   1%\rReceiving objects:   2%\n\
                    fatal: early EOF";
        assert_eq!(without_progress(said), "fatal: early EOF");
    }
}
