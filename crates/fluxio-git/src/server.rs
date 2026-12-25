//! Servers that could not be used: why, as git, SSH and Git LFS say it in English.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use fluxio_core::safe_to_copy;

use crate::actions::GitProblem;
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;

/// A server's own words are not trusted to be short.
const MAX_NAME: usize = 100;

/// Why `curl` could not reach a server.
const SILENT: [&str; 10] = [
    "Could not resolve host",
    "Couldn't resolve host",
    "Resolving timed out",
    "Failed to connect to",
    "Connection timed out",
    "Operation timed out",
    "Connection refused",
    "Connection reset",
    "Recv failure",
    "No route to host",
];

/// A server that did not do what git asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Server {
    /// The address of the repository, or only the name of the server when nothing says more.
    pub address: String,
    /// Who asked, when it is known.
    pub user: Option<String>,
}

impl Server {
    fn at(address: &str) -> Self {
        // Git LFS has its own place after the address of the repository.
        let address = address.split("/info/lfs").next().unwrap_or(address);
        Self {
            address: safe_to_copy(address).trim_end_matches('/').to_owned(),
            user: None,
        }
    }

    /// The name of the server, with its port when the address gives one.
    pub fn name(&self) -> &str {
        let address = self.address.as_str();
        let place = address.split_once("://").map_or(address, |(_, rest)| rest);
        let place = place.split('/').next().unwrap_or(place);
        place.rsplit('@').next().unwrap_or(place)
    }
}

/// Whether two addresses lead to the same repository: Git LFS adds the end that git leaves out.
pub(crate) fn is_same(a: &str, b: &str) -> bool {
    let bare = |address: &str| {
        let address = address.trim_end_matches('/');
        address.strip_suffix(".git").unwrap_or(address).to_owned()
    };
    bare(a) == bare(b)
}

/// Reads in the message of a command why a server could not be used; `writes` after a push.
pub(crate) fn explain(message: &str, writes: bool) -> Option<GitProblem> {
    // What a server says comes after a mark: only the programs of this computer are believed.
    let mut lines = message.lines().filter(|line| !line.starts_with("remote:"));
    let problem = lines.find_map(|line| read(line, writes))?;
    Some(match problem {
        GitProblem::NotAllowed { server, writes } => GitProblem::NotAllowed {
            server: Server {
                user: denied(message),
                ..server
            },
            writes,
        },
        problem => problem,
    })
}

fn read(line: &str, writes: bool) -> Option<GitProblem> {
    let says = |words: &str| line.contains(words);
    if let Some(name) = between(line, "Host key for ", " has changed") {
        return Some(GitProblem::KeyChanged(Server::at(name)));
    }
    if let Some((account, ways)) = line.split_once(": Permission denied (") {
        let (user, name) = account.rsplit_once('@')?;
        let server = Server {
            user: Some(user.to_owned()),
            ..Server::at(name)
        };
        let by_password = ways.contains("password") || ways.contains("keyboard-interactive");
        return Some(GitProblem::KeyRefused {
            server,
            by_password,
        });
    }
    if says("Host key verification failed") {
        return Some(GitProblem::UnknownHost);
    }
    if says("could not read Username") || says("could not read Password") {
        return Some(GitProblem::MissingCredentials);
    }
    if let Some(address) = between(line, "Authentication failed for '", "'") {
        return Some(GitProblem::LoginRefused(Server::at(address)));
    }
    // Git LFS, before its version 3.8 and since.
    if says("Authentication required: ") || says("too many authentication attempts") {
        let address = line.split(' ').find(|word| word.starts_with("http"));
        let server = Server::at(address.unwrap_or_default());
        return Some(GitProblem::LoginRefused(server));
    }
    if let Some(address) = between(line, "repository '", "' not found") {
        return Some(GitProblem::NotOnServer(Server::at(address)));
    }
    if let Some((address, why)) =
        after(line, "unable to access '").and_then(|rest| rest.split_once("': "))
    {
        let server = Server::at(address);
        if why.starts_with("The requested URL returned error: 403") {
            return Some(GitProblem::NotAllowed { server, writes });
        }
        let is_silent = SILENT.iter().any(|words| why.contains(words));
        return is_silent.then_some(GitProblem::Unreachable(server));
    }
    let ends = [
        ("ssh: Could not resolve hostname ", ":"),
        ("ssh: connect to host ", " port "),
        ("unable to look up ", " (port "),
        ("unable to connect to ", ":"),
    ];
    let name = ends
        .iter()
        .find_map(|(start, end)| between(line, start, end))?;
    Some(GitProblem::Unreachable(Server::at(name)))
}

/// Whether an SSH server has hung up, as one does on a user who takes their time.
pub(crate) fn was_cut(message: &str) -> bool {
    const ENDS: [&str; 4] = [
        "Connection closed by ",
        "closed by remote host",
        "Connection reset by ",
        ": Broken pipe",
    ];
    message
        .lines()
        .filter(|line| !line.starts_with("remote:"))
        .any(|line| ENDS.iter().any(|end| line.contains(end)))
}

/// The account GitHub names: `Permission to team/app.git denied to alice.`
fn denied(message: &str) -> Option<String> {
    let mut lines = message.lines().filter(|line| line.starts_with("remote:"));
    let name = lines
        .find_map(|line| after(line, " denied to "))?
        .trim_end();
    let name = name.trim_end_matches('.');
    let is_name = !name.is_empty() && name.len() <= MAX_NAME && !name.contains(char::is_whitespace);
    is_name.then(|| name.to_owned())
}

fn after<'a>(line: &'a str, start: &str) -> Option<&'a str> {
    line.split_once(start).map(|(_, rest)| rest)
}

fn between<'a>(line: &'a str, start: &str, end: &str) -> Option<&'a str> {
    after(line, start)?
        .split_once(end)
        .map(|(inside, _)| inside)
}

/// Whether git has a program of its own that keeps the logins of this server.
pub fn keeps_logins(program: &Path, env: &TerminalEnv, folder: &Path, server: &str) -> bool {
    let mut command = process::git(program, env, folder);
    command.args(["config", "--get-urlmatch", "credential.helper", server]);
    let said = command.output().ok().filter(|said| said.status.success());
    said.is_some_and(|said| !said.stdout.trim_ascii().is_empty())
}

/// Makes git forget the login it has for `address`, and gives the environment where it asks for
/// another one.
pub(crate) fn forget_login(
    program: &Path,
    env: &TerminalEnv,
    folder: &Path,
    address: &str,
) -> TerminalEnv {
    let credential = |name: &str, login: &str| {
        let mut command = process::git(program, env, folder);
        command
            .args(["credential", name])
            // Only what is kept: nobody must be asked, not even by a window of the helper.
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "")
            .env("GCM_INTERACTIVE", "never");
        let input = Some(format!("url={address}\n{login}\n").into_bytes());
        let never = AtomicBool::new(false);
        process::run(&mut command, input, &never, true, Stop::Kill, |_| {}).ok()
    };
    let kept = || {
        let [_, said] = credential("fill", "")?;
        let is_login = |line: &&str| line.starts_with("username=") || line.starts_with("password=");
        let login = said.lines().filter(is_login);
        Some(login.map(|line| format!("{line}\n")).collect::<String>())
    };
    let before = kept();
    if let Some(login) = &before {
        // The whole of it: the other accounts of the server stay.
        credential("reject", login);
    }
    TerminalEnv {
        // Some helpers, as the one of `gh`, always give the same login.
        without_helpers: before.is_some() && kept() == before,
        ..env.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(address: &str) -> Server {
        Server {
            address: address.to_owned(),
            user: None,
        }
    }

    fn unreachable(address: &str) -> Option<GitProblem> {
        Some(GitProblem::Unreachable(at(address)))
    }

    #[test]
    fn a_server_has_a_name() {
        for (address, name) in [
            ("https://example.test/a.git", "example.test"),
            ("http://127.0.0.1:8123", "127.0.0.1:8123"),
            ("ssh://git@example.test/a", "example.test"),
            ("example.test", "example.test"),
            ("", ""),
        ] {
            assert_eq!(at(address).name(), name);
        }
    }

    #[test]
    fn a_refused_login_is_recognized() {
        let git = "remote: Invalid username or token.\n\
                   fatal: Authentication failed for 'https://example.test/team/a.git/'";
        let refused = |address| Some(GitProblem::LoginRefused(at(address)));
        assert_eq!(
            explain(git, true),
            refused("https://example.test/team/a.git")
        );
        let lfs = "batch response: Authentication required: Authorization error: \
                   https://example.test/a.git/info/lfs/objects/batch";
        assert_eq!(explain(lfs, true), refused("https://example.test/a.git"));
        let lfs = "batch response: too many authentication attempts\nerror: failed to push";
        assert_eq!(explain(lfs, true), refused(""));
    }

    #[test]
    fn a_missing_right_names_who_lacks_it() {
        let git = "remote: Permission to team/a.git denied to alice-martin.\n\
                   fatal: unable to access 'https://example.test/team/a.git/': \
                   The requested URL returned error: 403";
        let mut server = at("https://example.test/team/a.git");
        server.user = Some("alice-martin".into());
        let writes = true;
        assert_eq!(
            explain(git, writes),
            Some(GitProblem::NotAllowed { server, writes })
        );
        let key = git.replace("alice-martin", "deploy key");
        let server = at("https://example.test/team/a.git");
        let writes = false;
        assert_eq!(
            explain(&key, writes),
            Some(GitProblem::NotAllowed { server, writes })
        );
    }

    #[test]
    fn a_missing_repository_is_recognized() {
        let git = "remote: Repository not found.\n\
                   fatal: repository 'https://example.test/team/a.git/' not found";
        let server = at("https://example.test/team/a.git");
        assert_eq!(explain(git, false), Some(GitProblem::NotOnServer(server)));
    }

    #[test]
    fn a_server_that_does_not_answer_is_recognized() {
        for why in [
            "Failed to connect to example.test port 443 after 2 ms: Couldn't connect to server",
            "Could not resolve host: example.test",
            "Recv failure: Connection reset by peer",
        ] {
            let git = format!("fatal: unable to access 'https://example.test/a.git/': {why}");
            assert_eq!(
                explain(&git, false),
                unreachable("https://example.test/a.git")
            );
        }
        for said in [
            "ssh: Could not resolve hostname example.test: Name or service not known",
            "ssh: connect to host example.test port 22: Connection refused",
            "fatal: unable to look up example.test (port 9418) (Name or service not known)",
            "fatal: unable to connect to example.test:\nexample.test[0: 192.0.2.1]: errno=…",
        ] {
            let git = format!("{said}\nfatal: Could not read from remote repository.");
            assert_eq!(explain(&git, false), unreachable("example.test"), "{said}");
        }
    }

    #[test]
    fn what_a_server_says_itself_is_not_believed() {
        let git = "remote: fatal: Authentication failed for 'https://other.test/a.git/'\n\
                   fatal: the remote end hung up unexpectedly";
        assert_eq!(explain(git, false), None);
    }

    #[test]
    fn other_failures_keep_the_words_of_git() {
        for said in [
            "fatal: unable to access 'https://example.test/a/': The requested URL returned error: 500",
            "fatal: unable to access 'https://example.test/a/': server certificate verification failed.",
            "fatal: '/none' does not appear to be a git repository",
            "",
        ] {
            assert_eq!(explain(said, false), None, "{said}");
        }
    }

    #[test]
    fn what_ssh_says_of_keys_is_recognized() {
        let end = "\nfatal: Could not read from remote repository.";
        for (ways, by_password) in [("publickey", false), ("publickey,password", true)] {
            let said = format!("git@example.test: Permission denied ({ways}).{end}");
            let mut server = at("example.test");
            server.user = Some("git".into());
            let expected = GitProblem::KeyRefused {
                server,
                by_password,
            };
            assert_eq!(explain(&said, false), Some(expected));
        }
        let said = format!(
            "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
             Host key for [example.test]:2222 has changed and you have requested strict checking.\n\
             Host key verification failed.{end}"
        );
        let changed = GitProblem::KeyChanged(at("[example.test]:2222"));
        assert_eq!(explain(&said, false), Some(changed));
    }

    #[test]
    fn a_server_that_hangs_up_is_recognized() {
        assert!(was_cut("Connection closed by 192.0.2.1 port 22\nfatal: …"));
        assert!(!was_cut("remote: Connection closed by us\nfatal: …"));
    }

    #[test]
    fn an_unknown_server_and_a_missing_login_are_recognized() {
        let ssh = "Host key verification failed.\nfatal: Could not read from remote repository.";
        assert_eq!(explain(ssh, false), Some(GitProblem::UnknownHost));
        for what in ["Username", "Password"] {
            let git = format!(
                "error: unable to read askpass response from 'fluxio'\n\
                 fatal: could not read {what} for 'https://example.test': terminal prompts disabled"
            );
            assert_eq!(explain(&git, false), Some(GitProblem::MissingCredentials));
        }
    }
}
