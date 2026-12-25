//! Follows the files that Git LFS sends and receives, whatever started it: a push, a checkout, a clone.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::actions::GitProblem;

/// Names the file where Git LFS writes how far it is.
pub(crate) const VARIABLE: &str = "GIT_LFS_PROGRESS";
/// Lets git go on without the files that Git LFS cannot get, instead of stopping halfway.
pub(crate) const GO_ON: &str = "GIT_LFS_SKIP_DOWNLOAD_ERRORS";
const READ_EVERY: Duration = Duration::from_millis(200);

/// A large file on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeFile {
    pub path: String,
    /// To the server, rather than from it.
    pub is_sent: bool,
    pub done: u64,
    pub size: u64,
}

/// A large file that a command which succeeded could not get.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub path: String,
    /// The server does not have it, rather than does not give it.
    pub is_missing: bool,
}

/// What went wrong with large files while git succeeded, shared by the copies of an environment.
#[derive(Clone, Debug, Default)]
pub struct LeftOuts(Arc<Mutex<Left>>);

#[derive(Debug, Default)]
struct Left {
    files: Vec<LeftOut>,
    not_sent: Option<GitProblem>,
}

impl LeftOuts {
    /// Keeps the files named in what a command wrote.
    pub(crate) fn read(&self, said: &str) {
        let files = &mut self.left().files;
        for file in said.lines().filter_map(left_out) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }

    /// Keeps what a push went without.
    pub(crate) fn not_sent(&self, problem: GitProblem) {
        self.left().not_sent = Some(problem);
    }

    /// What the user has to be told.
    pub(crate) fn take(&self) -> Option<GitProblem> {
        let left = std::mem::take(&mut *self.left());
        let files = (!left.files.is_empty()).then(|| GitProblem::of_left_out(left.files));
        left.not_sent.or(files)
    }

    fn left(&self) -> MutexGuard<'_, Left> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PartialEq for LeftOuts {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LeftOuts {}

/// Reads `Error downloading object: film.mov (a4e3ce5): Smudge error: why`.
fn left_out(line: &str) -> Option<LeftOut> {
    let named = line.strip_prefix("Error downloading object: ")?;
    let (path, why) = named.match_indices(" (").find_map(|(at, _)| {
        let (id, why) = named[at + 2..].split_once("): ")?;
        let is_id = id.len() == 7 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_id.then_some((&named[..at], why))
    })?;
    Some(LeftOut {
        path: path.to_owned(),
        is_missing: says_missing(why),
    })
}

/// Whether the server says that it does not have a file.
pub(crate) fn says_missing(why: &str) -> bool {
    why.contains("does not exist on the server") || why.contains("missing object")
}

/// Says how far Git LFS is until it is dropped.
pub(crate) struct Follower {
    file: PathBuf,
    /// Dropped to end the thread.
    _stop: mpsc::Sender<()>,
}

impl Follower {
    /// Nothing when no file can be made.
    pub(crate) fn start(tell: impl Fn(LargeFile) + Send + 'static) -> Option<Self> {
        let mut name = [0; 16];
        getrandom::fill(&mut name).ok()?;
        let name = format!("fluxio-lfs-{:032x}", u128::from_ne_bytes(name));
        let file = std::env::temp_dir().join(name);
        let (stop, stopped) = mpsc::channel();
        let read = file.clone();
        std::thread::spawn(move || {
            let mut reader = None;
            let mut line = Vec::new();
            while stopped.recv_timeout(READ_EVERY) == Err(RecvTimeoutError::Timeout) {
                reader = reader.or_else(|| std::fs::File::open(&read).ok().map(BufReader::new));
                let Some(reader) = &mut reader else {
                    continue;
                };
                if let Some(last) = last_line(reader, &mut line).as_deref().and_then(parse) {
                    tell(last);
                }
            }
        });
        Some(Self { file, _stop: stop })
    }

    pub(crate) fn file(&self) -> &Path {
        &self.file
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// The last whole line written since the one before; `begun` keeps the start of the next one.
fn last_line(reader: &mut impl BufRead, begun: &mut Vec<u8>) -> Option<String> {
    let mut last = None;
    while reader.read_until(b'\n', begun).is_ok_and(|read| read > 0) {
        if begun.last() != Some(&b'\n') {
            break;
        }
        last = Some(String::from_utf8_lossy(begun).trim_end().to_owned());
        begun.clear();
    }
    last
}

/// Reads `upload 1/3 32768/40000000 film.mov`.
fn parse(line: &str) -> Option<LargeFile> {
    let mut words = line.splitn(4, ' ');
    let is_sent = match words.next()? {
        "upload" => true,
        "download" => false,
        _ => return None,
    };
    let (done, size) = words.nth(1)?.split_once('/')?;
    Some(LargeFile {
        is_sent,
        done: done.parse().ok()?,
        size: size.parse().ok()?,
        path: words.next()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_left_out_is_named_with_what_its_server_says() {
        let name = "Error downloading object: my files/a (1).psd (f693691): Smudge error: ";
        for (why, is_missing) in [
            ("[f69] Object does not exist on the server: [404]", true),
            ("remote missing object f69", true),
            ("dial tcp: connection refused", false),
        ] {
            let path = "my files/a (1).psd".to_owned();
            let expected = LeftOut { path, is_missing };
            assert_eq!(left_out(&format!("{name}{why}")), Some(expected));
        }
        assert_eq!(left_out("Downloading a.psd (6 B)"), None);
        assert_eq!(left_out("Error downloading object: a.psd"), None);
    }

    #[test]
    fn a_line_says_which_file_and_how_much_of_it() {
        let file = parse("upload 1/3 32768/40000000 my videos/a.mov").unwrap();
        let expected = LargeFile {
            path: "my videos/a.mov".into(),
            is_sent: true,
            done: 32768,
            size: 40_000_000,
        };
        assert_eq!(file, expected);
        assert!(!parse("download 1/1 5/5 a.mov").unwrap().is_sent);
        for other in ["", "checkout 1/1 5/5 a", "upload 1/1 5 a", "upload 1/1 5/5"] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn a_line_cut_in_two_is_read_once_whole() {
        let mut begun = Vec::new();
        let last = last_line(&mut &b"one\ntwo\nthr"[..], &mut begun);
        assert_eq!(last.as_deref(), Some("two"));
        let last = last_line(&mut &b"ee\n"[..], &mut begun);
        assert_eq!(last.as_deref(), Some("three"));
    }

    #[test]
    fn what_is_written_is_told_and_the_file_goes_away() {
        let (sender, heard) = mpsc::channel();
        let follower = Follower::start(move |file| drop(sender.send(file))).unwrap();
        let file = follower.file().to_owned();
        std::fs::write(&file, "upload 1/1 1/4 a\nupload 1/1 3/4 a\n").unwrap();
        let told = heard.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((told.done, told.size), (3, 4));
        drop(follower);
        assert!(!file.exists() || cfg!(windows));
    }
}
