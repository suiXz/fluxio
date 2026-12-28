//! Launches the user's git, reads what it says and stops it.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use crate::actions::{GitFailure, GitProblem};
use crate::journal::{CommandEnd, Recorder};
use crate::programs::{Lfs, TerminalEnv, bundled_env};
use crate::{ask, hook_run, host, large_files, lfs};

/// How long the last errors of a git that succeeded are waited for.
const LAST_ERRORS: Duration = Duration::from_millis(50);
const CHECK_EVERY: Duration = Duration::from_millis(20);
const LAST_WORDS: Duration = Duration::from_secs(1);
/// What git gets to clean up after itself before it is killed.
const CLEAN_UP: Duration = Duration::from_secs(5);

/// Variables that would send git to another repository than the one on screen.
const FOREIGN: [&str; 4] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
];

/// How a command ends when the user stops it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Kill,
    /// Asks git and the programs it started to end, so that they remove what they had begun.
    Ask,
}

/// A part of what a command writes, with the moment it came.
pub struct Piece {
    pub text: Vec<u8>,
    pub at: SystemTime,
    pub from: Stream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Errors,
    Output,
}

/// The user's git, about to run in `folder`; what it asks goes to the asker of `env`, or fails.
pub fn git(program: &Path, env: &TerminalEnv, folder: &Path) -> Command {
    let mut command = Command::new(program);
    host::without_window(&mut command)
        .current_dir(folder)
        .stdin(Stdio::null())
        // Nobody could answer a question asked in a terminal.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", ":");
    for name in FOREIGN {
        command.env_remove(name);
    }
    let values = [("PATH", &env.path), ("SSH_AUTH_SOCK", &env.ssh_agent)];
    for (name, value) in values {
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    command.envs(bundled_env(program).into_iter().flatten());
    if env.english {
        command.env("LANGUAGE", "en");
    }
    if env.without_helpers {
        // An empty name drops the helpers of every settings file.
        command.args(["-c", "credential.helper="]);
    }
    if env.unsigned {
        for key in ["commit.gpgSign", "tag.gpgSign", "tag.forceSignAnnotated"] {
            command.args(["-c", &format!("{key}=false")]);
        }
    }
    if env.lfs == Lfs::NotSetUp {
        for (key, value) in lfs::SETTINGS {
            command.arg("-c");
            command.arg(format!("filter.{}.{key}={value}", lfs::FILTER));
        }
    }
    if let Some(file) = &env.lfs_progress {
        command.env(large_files::VARIABLE, file);
    }
    if env.left_out.is_some() {
        command.env(large_files::GO_ON, "1");
    }
    if let Some(asker) = &env.asker {
        // Git turns to it last: a program the user chose, in `core.askPass`, comes before.
        command
            .env_remove("GIT_ASKPASS")
            .env("SSH_ASKPASS", &asker.path)
            // SSH would look for a terminal first.
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env(ask::VARIABLE, &asker.line);
    }
    if env.quiet {
        // The program chosen in `core.askPass` could open a window: this one comes before it.
        let asker = env.asker.as_ref().map(|asker| asker.path.as_os_str());
        command
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ASKPASS", asker.unwrap_or_default());
        if asker.is_none() {
            command.env("SSH_ASKPASS_REQUIRE", "never");
        }
    }
    command
}

/// Runs a command until its end, or until `cancelled` is set: the failure is then empty.
///
/// `heard` gets what it writes as it comes. The errors are given back, then the normal output,
/// when `keep` is set.
pub fn run(
    command: &mut Command,
    input: Option<Vec<u8>>,
    cancelled: &AtomicBool,
    keep: bool,
    stop: Stop,
    heard: impl FnMut(&Piece),
) -> Result<[String; 2], GitFailure> {
    let (_, result) = run_to_end(command, input, cancelled, keep, stop, heard)?;
    result
}

/// Like `run`, and tells how the command ended. The outer failure is of one that did not end.
fn run_to_end(
    command: &mut Command,
    input: Option<Vec<u8>>,
    cancelled: &AtomicBool,
    keep: bool,
    stop: Stop,
    mut heard: impl FnMut(&Piece),
) -> Result<(ExitStatus, Result<[String; 2], GitFailure>), GitFailure> {
    let program = command.get_program().to_string_lossy().into_owned();
    let unusable = |err: std::io::Error| {
        GitFailure::from(GitProblem::CannotRun(program.clone(), err.to_string()))
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    if stop == Stop::Ask {
        host::lead_group(command);
    }
    let mut child = command.spawn().map_err(unusable)?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // Written apart: git may answer before it has read everything.
        std::thread::spawn(move || stdin.write_all(&input));
    }
    // Read apart: git would wait for ever once a pipe nobody reads is full.
    let (pieces, news) = mpsc::channel();
    let said = [
        read(child.stderr.take(), Stream::Errors, pieces.clone()),
        read(child.stdout.take(), Stream::Output, pieces),
    ];
    let status = loop {
        news.try_iter().for_each(|piece: Piece| heard(&piece));
        if cancelled.load(Ordering::Relaxed) {
            end(&mut child, stop);
            // The last programs of the group hold the pipe until they are gone.
            let _ = said[0].recv_timeout(LAST_WORDS);
            return Err(GitFailure::default());
        }
        match child.try_wait().map_err(unusable)? {
            Some(status) => break status,
            None => std::thread::sleep(CHECK_EVERY),
        }
    };
    let limit = Instant::now() + LAST_ERRORS;
    while let Ok(piece) = news.recv_timeout(limit.saturating_duration_since(Instant::now())) {
        heard(&piece);
    }
    if status.success() && !keep {
        return Ok((status, Ok(Default::default())));
    }
    // A program started by a hook may keep the pipe open after git has ended.
    let said = said.map(|text| text.recv_timeout(LAST_WORDS).unwrap_or_default());
    let result = match status.success() {
        true => Ok(said),
        false => Err(failure(&said)),
    };
    Ok((status, result))
}

/// Like `run`, and keeps the large files that git went on without. `heard` gets the errors only.
pub fn run_whole(
    command: &mut Command,
    env: &TerminalEnv,
    input: Option<Vec<u8>>,
    cancelled: &AtomicBool,
    keep: bool,
    stop: Stop,
    mut heard: impl FnMut(&[u8]),
) -> Result<[String; 2], GitFailure> {
    let mut errors = Vec::new();
    let mut recorder = env.journal.as_ref().map(|it| Recorder::new(it, command));
    let mut end = CommandEnd::NotStarted;
    let go = |command: &mut Command, kill: &AtomicBool, also: &dyn Fn(&Piece)| {
        let ran = run_to_end(command, input, kill, keep, stop, |piece| {
            if let Some(recorder) = &mut recorder {
                recorder.hear(&piece.text);
            }
            if piece.from == Stream::Output {
                return;
            }
            if env.left_out.is_some() {
                errors.extend_from_slice(&piece.text);
            }
            also(piece);
            heard(&piece.text);
        });
        end = match &ran {
            Ok((status, _)) => status.code().map_or(CommandEnd::Stopped, CommandEnd::Code),
            Err(_) if kill.load(Ordering::Relaxed) => CommandEnd::Stopped,
            Err(_) => CommandEnd::NotStarted,
        };
        ran.and_then(|(_, result)| result)
    };
    let result = match &env.hooks {
        Some(watch) => hook_run::followed(command, watch, cancelled, go),
        None => go(command, cancelled, &|_| {}),
    };
    if let Some(recorder) = recorder {
        recorder.end(end);
    }
    if let Some(left_out) = &env.left_out {
        left_out.read(&String::from_utf8_lossy(&errors));
    }
    match result {
        Err(failure) if cancelled.load(Ordering::Relaxed) && !failure.done => {
            Err(GitFailure::default())
        }
        result => result,
    }
}

fn end(child: &mut Child, stop: Stop) {
    if stop == Stop::Ask {
        let limit = Instant::now() + CLEAN_UP;
        let asked = host::ask_group_to_end(child.id());
        while asked && Instant::now() < limit {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(CHECK_EVERY);
        }
        host::kill_group(child.id());
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads a pipe to its end; `pieces` gets each part as it comes, said to be `from` it.
fn read(
    pipe: Option<impl Read + Send + 'static>,
    from: Stream,
    pieces: mpsc::Sender<Piece>,
) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut said = Vec::new();
        let mut buffer = [0; 4096];
        if let Some(mut pipe) = pipe {
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => {
                        said.extend_from_slice(&buffer[..size]);
                        let _ = pieces.send(Piece {
                            text: buffer[..size].to_vec(),
                            at: SystemTime::now(),
                            from,
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = sender.send(String::from_utf8_lossy(&said).into_owned());
    });
    receiver
}

/// Reads what git wrote: its errors, then its normal output.
fn failure(said: &[String; 2]) -> GitFailure {
    let errors = without_colors(&said[0]);
    let said = said.iter().map(|text| without_colors(text));
    let said = said.map(|text| text.trim_end().to_owned());
    let message = said
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    // Whatever its language, git writes each file on its own line, after a tab. Its normal output
    // may hold a whole `git status`.
    let files = errors
        .lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|file| file.trim().to_owned())
        .collect();
    GitFailure {
        message,
        files,
        ..Default::default()
    }
}

/// Drops the color codes a hook may print.
pub(crate) fn without_colors(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        plain.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::AskProgram;

    #[test]
    fn the_git_of_the_app_is_told_where_the_rest_of_it_is() {
        let folder = Path::new("Fluxio.app/Contents/Resources/git");
        let told = |program: &Path| {
            let command = git(program, &TerminalEnv::default(), Path::new("."));
            let value = command
                .get_envs()
                .find(|(name, _)| *name == "GIT_EXEC_PATH");
            value.and_then(|(_, value)| Some(value?.to_owned()))
        };
        let expected = folder.join("libexec/git-core").into_os_string();
        assert_eq!(told(&folder.join("bin/git")), Some(expected));
        assert_eq!(told(Path::new("/usr/bin/git")), None);
    }

    #[test]
    fn a_quiet_git_lets_no_other_program_ask() {
        let asker = AskProgram {
            path: "fluxio".into(),
            line: "1:a".into(),
        };
        for (asker, git_asks, ssh_asks) in [(Some(asker), "fluxio", "force"), (None, "", "never")] {
            let env = TerminalEnv {
                asker,
                quiet: true,
                ..Default::default()
            };
            let command = git(Path::new("git"), &env, Path::new("."));
            let told = |name: &str| {
                let value = command.get_envs().find(|(key, _)| *key == name);
                value.and_then(|(_, value)| value?.to_str())
            };
            assert_eq!(told("GCM_INTERACTIVE"), Some("never"));
            assert_eq!(told("GIT_ASKPASS"), Some(git_asks));
            assert_eq!(told("SSH_ASKPASS_REQUIRE"), Some(ssh_asks));
        }
    }

    #[test]
    fn git_lfs_is_given_its_settings_only_when_git_has_none() {
        for (lfs, given) in [(Lfs::Missing, 0), (Lfs::NotSetUp, 4), (Lfs::Ready, 0)] {
            let env = TerminalEnv {
                lfs,
                ..Default::default()
            };
            let command = git(Path::new("git"), &env, Path::new("."));
            let settings = command.get_args().filter(|arg| *arg != "-c");
            assert_eq!(settings.count(), given, "{lfs:?}");
        }
    }
}
