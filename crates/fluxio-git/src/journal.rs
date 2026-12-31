//! Keeps the commands that an action runs: what was asked of git, what it answered, how it ended.

use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fluxio_core::{CommitId, Timestamp, without_secrets};

use crate::process::without_colors;
use crate::rebase::shell_quote;

/// The most that is kept of an answer: its end, where git says what went wrong.
const KEPT: usize = 64 * 1024;

/// The commands of an action, shared by the copies of an environment.
#[derive(Clone, Debug, Default)]
pub struct Journal(Arc<Mutex<Vec<RanCommand>>>);

/// A command that has ended. No password nor token is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RanCommand {
    /// As it would be typed in a terminal, without the settings that Fluxio adds.
    pub line: String,
    /// The same with these settings.
    pub whole_line: String,
    /// In the time zone of this computer.
    pub began: Timestamp,
    pub lasted: Duration,
    pub end: CommandEnd,
    /// What git wrote, its errors included, in the order they came.
    pub said: String,
    /// Whether the start of what git wrote is missing.
    pub is_cut: bool,
    /// Remote branches that it took away.
    pub gone: Vec<GoneBranch>,
}

/// A remote branch gone from the server, and where it was: it can be made again from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoneBranch {
    /// Such as "origin/topic".
    pub name: String,
    pub commit: CommitId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandEnd {
    /// Zero when it went well.
    Code(i32),
    /// The user stopped it, or the system did.
    Stopped,
    /// There was no such program, or it could not be run.
    NotStarted,
}

impl Journal {
    /// The commands run so far, in order.
    pub fn take(&self) -> Vec<RanCommand> {
        std::mem::take(&mut *self.commands())
    }

    /// Adds what the last command took away.
    pub(crate) fn note_gone(&self, gone: Vec<GoneBranch>) {
        if let Some(last) = self.commands().last_mut() {
            last.gone = gone;
        }
    }

    fn commands(&self) -> MutexGuard<'_, Vec<RanCommand>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PartialEq for Journal {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Journal {}

/// A command under way.
pub(crate) struct Recorder {
    journal: Journal,
    lines: [String; 2],
    began: Timestamp,
    since: Instant,
    said: Vec<u8>,
    is_cut: bool,
}

impl Recorder {
    pub fn new(journal: &Journal, command: &Command) -> Self {
        Self {
            journal: journal.clone(),
            lines: lines(command),
            began: now(),
            since: Instant::now(),
            said: Vec::new(),
            is_cut: false,
        }
    }

    pub fn hear(&mut self, text: &[u8]) {
        self.said.extend_from_slice(text);
        if self.said.len() > 2 * KEPT {
            self.cut();
        }
    }

    pub fn end(mut self, end: CommandEnd) {
        let lasted = self.since.elapsed();
        self.cut();
        let said = String::from_utf8_lossy(&self.said);
        let [line, whole_line] = self.lines;
        self.journal.commands().push(RanCommand {
            line,
            whole_line,
            began: self.began,
            lasted,
            end,
            said: readable(&said),
            is_cut: self.is_cut,
            gone: Vec::new(),
        });
    }

    /// Cuts after a space: half an address would show the password it holds.
    fn cut(&mut self) {
        let Some(extra) = self.said.len().checked_sub(KEPT).filter(|extra| *extra > 0) else {
            return;
        };
        let space = |byte: &u8| byte.is_ascii_whitespace();
        let next = self.said[extra..].iter().position(space);
        let end = next.map_or(self.said.len(), |next| extra + next + 1);
        self.said.drain(..end);
        self.is_cut = true;
    }
}

fn now() -> Timestamp {
    let now = gix::date::Time::now_local_or_utc();
    Timestamp {
        seconds: now.seconds,
        offset_minutes: now.offset / 60,
    }
}

/// A command as it is typed: without what Fluxio sets first, then with it.
fn lines(command: &Command) -> [String; 2] {
    let args: Vec<_> = command
        .get_args()
        .map(|arg| arg.to_string_lossy())
        .collect();
    let settings = args.chunks(2).take_while(|pair| pair[0] == "-c").count();
    let own = args.get(2 * settings..).unwrap_or_default();
    [own, &args].map(|args| {
        let args = args.iter().map(|arg| typed(&without_secrets(arg)));
        let line = std::iter::once("git".to_owned()).chain(args);
        line.collect::<Vec<_>>().join(" ")
    })
}

/// An argument, between quotes when a shell would read something else in it.
fn typed(arg: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "-_./:=@,+%•".contains(c);
    match !arg.is_empty() && arg.chars().all(is_plain) {
        true => arg.to_owned(),
        false => shell_quote(arg),
    }
}

/// What a terminal would show in the end: a line written again and again is there once.
fn readable(said: &str) -> String {
    let plain = without_colors(said);
    let lines = plain.lines().map(|line| {
        let line = line.trim_end_matches('\r');
        line.rsplit('\r').next().unwrap_or(line).trim_end()
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    without_secrets(text.trim_end()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded(args: &[&str], said: &[u8]) -> RanCommand {
        let journal = Journal::default();
        let mut command = Command::new("/usr/bin/git");
        command.args(args);
        let mut recorder = Recorder::new(&journal, &command);
        recorder.hear(said);
        recorder.end(CommandEnd::Code(0));
        journal.take().remove(0)
    }

    #[test]
    fn the_settings_that_fluxio_adds_are_only_in_the_whole_line() {
        let ran = recorded(&["-c", "tag.gpgSign=false", "fetch", "--all"], b"");
        assert_eq!(ran.line, "git fetch --all");
        assert_eq!(ran.whole_line, "git -c tag.gpgSign=false fetch --all");
    }

    #[test]
    fn a_line_can_be_pasted_in_a_terminal() {
        let ran = recorded(&["merge", "-m", "it's done", "", "stash@{0}"], b"");
        assert_eq!(ran.line, r"git merge -m 'it'\''s done' '' 'stash@{0}'");
    }

    #[test]
    fn no_password_is_kept() {
        let address = "https://alice:s3cret@acme.test/demo.git";
        let said = format!("fatal: unable to access '{address}/'");
        let ran = recorded(&["remote", "add", "origin", address], said.as_bytes());
        for text in [&ran.line, &ran.whole_line, &ran.said] {
            assert!(!text.contains("s3cret"), "{text}");
            assert!(text.contains("acme.test/demo.git"), "{text}");
        }
    }

    #[test]
    fn a_long_answer_keeps_its_end_and_never_half_an_address() {
        let address = "https://alice:s3cret@acme.test/demo.git";
        // The cut falls in the password.
        let rest = "x".repeat(KEPT - "cret@acme.test/demo.git\n".len());
        let long = format!("{}{address}\n{rest}", "a\n".repeat(100));
        let ran = recorded(&["push"], long.as_bytes());
        assert!(ran.is_cut && ran.said.len() <= KEPT);
        assert!(!ran.said.contains("cret"));
        assert!(ran.said.ends_with('x'));
    }

    #[test]
    fn a_line_written_again_is_there_once_and_without_colors() {
        let said = b"\x1b[31mCounting: 10%\rCounting: 100%\x1b[0m\r\nDone\n\n";
        assert_eq!(recorded(&["gc"], said).said, "Counting: 100%\nDone");
    }
}
