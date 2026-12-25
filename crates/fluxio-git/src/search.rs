//! Finds the commits that change a text or a file, as git reads them one after the other.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{MAIN_SEPARATOR, Path};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use fluxio_core::{CommitId, ReadError};

use crate::actions::{GitFailure, GitProblem};
use crate::convert::object_id;
use crate::process::git;
use crate::programs::TerminalEnv;

/// How often a stop is looked for while git is silent.
const CHECK_EVERY: Duration = Duration::from_millis(50);
/// Commits given to git at once: few, so that the progress stays close to what it has read.
const BATCH: usize = 256;
/// Starts the line of a commit; no file name of git can hold what follows it.
const MARK: u8 = 1;

/// Variables that would change what a path means.
const PATH_RULES: [&str; 4] = [
    "GIT_LITERAL_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
];

/// What to look for in the changes of the commits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistorySearch {
    /// Text whose number of occurrences changed; any change of `path` counts without it.
    pub text: Option<String>,
    pub ignore_case: bool,
    /// Part of the name of a file or a folder, at any depth; a whole folder when it ends with a slash.
    pub path: Option<String>,
}

/// A commit found, with the files that match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub commit: CommitId,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchNews {
    Found(Vec<Found>),
    /// How many of the commits have been given to git.
    Searched(usize),
}

impl HistorySearch {
    /// Searches `commits` in their order, without the merges, and tells `heard` what comes.
    ///
    /// The failure is empty when `cancelled` stopped the search.
    pub fn run(
        &self,
        program: &Path,
        env: &TerminalEnv,
        folder: &Path,
        commits: &[CommitId],
        cancelled: &AtomicBool,
        mut heard: impl FnMut(SearchNews),
    ) -> Result<(), GitFailure> {
        let mut command = git(program, env, folder);
        for name in PATH_RULES {
            command.env_remove(name);
        }
        command
            // Searching never uses the network, even where files are missing.
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_FLUSH", "1")
            .args(self.arguments())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|err| {
            let program = program.to_string_lossy().into_owned();
            GitFailure::from(GitProblem::CannotRun(program, err.to_string()))
        })?;

        let given = Arc::new(AtomicUsize::new(0));
        if let Some(mut stdin) = child.stdin.take() {
            let ids: Vec<CommitId> = commits.to_vec();
            let given = given.clone();
            std::thread::spawn(move || {
                for ids in ids.chunks(BATCH) {
                    let lines: String = ids.iter().map(|id| format!("{id}\n")).collect();
                    // git is gone when it cannot be written to.
                    if stdin.write_all(lines.as_bytes()).is_err() {
                        break;
                    }
                    given.fetch_add(ids.len(), Ordering::Relaxed);
                }
            });
        }
        let errors = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut said = Vec::new();
                let _ = pipe.read_to_end(&mut said);
                String::from_utf8_lossy(&said).trim_end().to_owned()
            })
        });
        let (sender, pieces) = mpsc::channel::<Vec<u8>>();
        if let Some(mut pipe) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut buffer = [0; 16 * 1024];
                while let Ok(size @ 1..) = pipe.read(&mut buffer) {
                    if sender.send(buffer[..size].to_vec()).is_err() {
                        break;
                    }
                }
            });
        }

        let mut answer = Answer::default();
        let mut told = 0;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitFailure::default());
            }
            let ended = match pieces.recv_timeout(CHECK_EVERY) {
                Ok(piece) => {
                    answer.read(&piece);
                    false
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => true,
            };
            if ended {
                answer.finish();
            }
            if !answer.found.is_empty() {
                heard(SearchNews::Found(std::mem::take(&mut answer.found)));
            }
            let count = given.load(Ordering::Relaxed);
            if count != told {
                told = count;
                heard(SearchNews::Searched(count));
            }
            if ended {
                break;
            }
        }
        let message = errors.and_then(|errors| errors.join().ok());
        match child.wait() {
            Ok(status) if status.success() => {
                if told != commits.len() {
                    heard(SearchNews::Searched(commits.len()));
                }
                Ok(())
            }
            _ => Err(GitFailure {
                message: message.unwrap_or_default(),
                ..Default::default()
            }),
        }
    }

    fn arguments(&self) -> Vec<String> {
        let fixed = [
            "diff-tree",
            "--stdin",
            "-r",
            "--root",
            "--name-only",
            "-z",
            "--format=%x01%H",
            "--no-textconv",
            "--no-ext-diff",
        ];
        let mut arguments: Vec<String> = fixed.map(str::to_owned).into();
        if let Some(text) = &self.text {
            // Found again under its new name, a moved file has gained no text.
            arguments.push("-M".to_owned());
            // Joined to its option: the text can never be read as another one.
            arguments.push(format!("-S{text}"));
            if self.ignore_case {
                arguments.push("-i".to_owned());
            }
        }
        arguments.push("--".to_owned());
        arguments.extend(self.path.iter().flat_map(|path| pathspecs(path)));
        arguments
    }
}

/// Where git looks for `path`, written by the user: `form`, `src/login/`, `*.toml`.
///
/// A part of a name is enough, unless a slash ends it or it has its own wildcards.
fn pathspecs(path: &str) -> Vec<String> {
    let path = path.trim().replace(MAIN_SEPARATOR, "/");
    let name = path.trim_matches('/');
    if name.is_empty() {
        return Vec::new();
    }
    let folder = path.ends_with('/');
    let part = !folder && !name.contains(['*', '?']);
    // Not `\[`: git on Windows reads every `\` as a slash.
    let mut name = name.replace('\\', "\\\\").replace('[', "[[]");
    if part {
        name = format!("*{name}*");
    }
    let inside = format!(":(glob,icase)**/{name}/**");
    match folder {
        true => vec![inside],
        false => vec![format!(":(glob,icase)**/{name}"), inside],
    }
}

/// What git wrote so far: a mark and the commit, then each of its files, all ended by a zero.
#[derive(Default)]
struct Answer {
    rest: Vec<u8>,
    commit: Option<Found>,
    found: Vec<Found>,
}

impl Answer {
    fn read(&mut self, piece: &[u8]) {
        for &byte in piece {
            match byte {
                0 => {
                    let field = std::mem::take(&mut self.rest);
                    self.take(&field);
                }
                byte => self.rest.push(byte),
            }
        }
    }

    fn take(&mut self, field: &[u8]) {
        if let Some(id) = marked_commit(field) {
            self.finish();
            self.commit = Some(Found {
                commit: CommitId::new(id),
                files: Vec::new(),
            });
        } else if let Some(found) = &mut self.commit {
            // A line feed parts the commit from its first file.
            let name = match (found.files.is_empty(), field) {
                (true, [b'\n', name @ ..]) => name,
                (_, name) => name,
            };
            if !name.is_empty() {
                found.files.push(String::from_utf8_lossy(name).into_owned());
            }
        }
    }

    /// A commit is complete once the next one begins, or at the end.
    fn finish(&mut self) {
        let commit = self.commit.take().filter(|found| !found.files.is_empty());
        self.found.extend(commit);
    }
}

/// The commit named after the last mark; git may have repeated an id it does not know just before.
fn marked_commit(field: &[u8]) -> Option<&str> {
    let mark = field.iter().rposition(|byte| *byte == MARK)?;
    let id = std::str::from_utf8(&field[mark + 1..]).ok()?;
    let is_id = id.len() >= 40 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_id.then_some(id)
}

/// The commits of `ids` whose whole message contains `lowercase`, whatever its case.
pub(crate) fn find_in_messages(
    repo: &gix::Repository,
    ids: &[CommitId],
    lowercase: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<CommitId>, ReadError> {
    let mut found = Vec::new();
    for id in ids {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        // A commit that cannot be read is not found; the others still are.
        let commit = object_id(id).and_then(|id| repo.find_commit(id).ok());
        let message = commit.as_ref().and_then(|c| c.message_raw().ok());
        if message.is_some_and(|m| m.to_string().to_lowercase().contains(lowercase)) {
            found.push(id.clone());
        }
    }
    Ok(found)
}

/// Whether the repository was cloned without all its files, which git gets when they are asked for.
pub fn is_partial_clone(common_dir: &Path) -> bool {
    let Ok(repo) = gix::open(common_dir) else {
        return false;
    };
    let settings = repo.config_snapshot();
    let names: HashSet<_> = repo.remote_names().into_iter().collect();
    names.iter().any(|name| {
        let key = format!("remote.{name}.promisor");
        settings.boolean(key.as_str()) == Some(true)
            || settings
                .string(format!("remote.{name}.partialclonefilter").as_str())
                .is_some()
    })
}
