//! What git and SSH ask, passed on by the real program and answered here in place of the user.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_git::actions::{Git, GitAction, GitFailure};
use fluxio_git::ask::{Answer, Asked, News, Question, Work};
use fluxio_git::create::{CloneRequest, Creator};
use fluxio_git::programs::TerminalEnv;
use fluxio_testkit::{WebServer, git, program, slashed};

const FLUXIO: &str = env!("CARGO_BIN_EXE_fluxio");

/// Asks for a passphrase as SSH does, up to three times, then runs the command on this computer.
const SSH: &str = r#"
for try in 1 2 3; do
  said=$("$SSH_ASKPASS" "Enter passphrase for key '/home/me/.ssh/id': ") || break
  if [ "$said" = "sésame" ]; then
    for last; do :; done
    eval "exec git ${last#git-}"
  fi
done
echo 'git@example.test: Permission denied (publickey).' >&2
exit 255
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    /// A git whose SSH is the script above.
    program: PathBuf,
}

/// `lib`, and `main` which holds it twice as a submodule.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    for name in ["lib", "main"] {
        let folder = root.join(name);
        std::fs::create_dir(&folder).unwrap();
        git(&folder, &["init", "-q", "-b", "main"]);
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&folder, &["config", "receive.denyCurrentBranch", "ignore"]);
    }
    let ssh = slashed(&program(&root.join("ssh"), SSH));
    let script = format!("exec git -c core.sshCommand='{ssh}' \"$@\"");
    let program = program(&root.join("git-for-tests"), &script);
    Fixture {
        _dir: dir,
        root,
        program,
    }
}

impl Fixture {
    /// Makes `main` hold the repository at `address` in two folders.
    fn hold(&self, address: &str) {
        let main = self.root.join("main");
        let commit = git(&self.root.join("lib"), &["rev-parse", "HEAD"]);
        for folder in ["a", "b"] {
            let key = |name: &str| format!("submodule.{folder}.{name}");
            let set = ["config", "-f", ".gitmodules"];
            git(&main, &[&set[..], &[&key("path"), folder]].concat());
            git(&main, &[&set[..], &[&key("url"), address]].concat());
            let link = format!("160000,{commit},{folder}");
            git(&main, &["update-index", "--add", "--cacheinfo", &link]);
        }
        git(&main, &["add", ".gitmodules"]);
        git(&main, &["commit", "-q", "-m", "hold lib twice"]);
    }

    fn start<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Path, TerminalEnv) -> T + Send + 'static,
    ) -> Work<T> {
        let (program, env) = (self.program.clone(), TerminalEnv::default());
        Work::start(Some(FLUXIO.into()), env, move |env, _| work(&program, env))
    }

    fn clone(&self, address: &str) -> Work<Result<(), GitFailure>> {
        let request = CloneRequest {
            address: address.to_owned(),
            folder: self.root.join("copy"),
            submodules: true,
        };
        self.start(move |program, env| {
            let program = program.to_path_buf();
            let never = AtomicBool::new(false);
            Creator { program, env }.clone_repository(&request, &never, |_| {})
        })
    }

    /// The address of a repository through SSH.
    fn ssh(&self, name: &str) -> String {
        format!("git@example.test:{}", slashed(&self.root.join(name)))
    }
}

/// The next question; panics when the work ended without one.
fn asked<T: std::fmt::Debug + Send + 'static>(work: &Work<T>) -> Asked {
    match work.next() {
        Some(News::Asked(asked)) => asked,
        news => panic!("no question but {news:?}"),
    }
}

/// How the work ended; panics when it asks something more.
fn ended<T: std::fmt::Debug + Send + 'static>(work: &Work<T>) -> T {
    match work.next() {
        Some(News::Ended(result)) => result,
        news => panic!("no end but {news:?}"),
    }
}

fn login(user: &str, secret: &str) -> Answer {
    Answer::Login {
        user: user.to_owned(),
        secret: secret.to_owned(),
    }
}

#[test]
fn a_web_server_is_answered_once_for_a_clone_and_its_submodules() {
    let f = fixture();
    let server = WebServer::start(&f.root, "me@corp.test", "jeton é%40");
    f.hold(&server.address("lib"));
    let work = f.clone(&server.address("main"));
    let question = asked(&work);
    let expected = Question::Login {
        server: server.name(),
        user: None,
    };
    assert_eq!(question.question, expected);
    assert!(!question.refused);
    question.answer(login("me@corp.test", "jeton é%40"));
    ended(&work).unwrap();
    assert!(f.root.join("copy/a/.git").exists() && f.root.join("copy/b/.git").exists());
    assert_eq!(server.logins_tried(), 1);
}

#[test]
fn a_push_asks_only_for_the_secret_of_a_known_name() {
    let f = fixture();
    let server = WebServer::start(&f.root, "me", "token");
    let main = f.root.join("main");
    let address = server.address("lib").replace("//", "//me@");
    git(&main, &["remote", "add", "origin", &address]);
    let root = main.clone();
    let work = f.start(move |program, env| {
        let program = program.to_path_buf();
        let action = GitAction::PushTags {
            remote: "origin".into(),
        };
        Git { program, env, root }.run(&action)
    });
    let question = asked(&work);
    let expected = Question::Login {
        server: server.name(),
        user: Some("me".into()),
    };
    assert_eq!(question.question, expected);
    question.answer(login("me", "token"));
    ended(&work).unwrap();
}

#[test]
fn a_passphrase_is_answered_once_for_a_clone_and_its_submodules() {
    let f = fixture();
    f.hold(&f.ssh("lib"));
    let work = f.clone(&f.ssh("main"));
    let question = asked(&work);
    let key = Some("/home/me/.ssh/id".to_owned());
    assert_eq!(question.question, Question::Passphrase { key });
    question.answer(Answer::Text("sésame".into()));
    ended(&work).unwrap();
    assert!(f.root.join("copy/a/.git").exists() && f.root.join("copy/b/.git").exists());
}

#[test]
fn ssh_that_asks_again_was_refused() {
    let f = fixture();
    let work = f.clone(&f.ssh("lib"));
    for (refused, said) in [(false, "a"), (true, "b"), (true, "sésame")] {
        let question = asked(&work);
        assert_eq!(question.refused, refused, "{said}");
        question.answer(Answer::Text(said.into()));
    }
    ended(&work).unwrap();
}

#[test]
fn nothing_more_is_asked_once_the_user_gave_up() {
    let f = fixture();
    f.hold(&f.ssh("lib"));
    let work = f.clone(&f.ssh("main"));
    drop(asked(&work));
    let failure = ended(&work).unwrap_err();
    assert!(failure.message.contains("Permission denied"), "{failure:?}");
    assert!(!f.root.join("copy").exists());
}

#[test]
fn a_program_chosen_in_the_settings_of_git_answers_first() {
    let mut f = fixture();
    let server = WebServer::start(&f.root, "me", "token");
    let answers = r#"case "$1" in Username*) echo me;; *) echo token;; esac"#;
    let chosen = slashed(&program(&f.root.join("chosen"), answers));
    let script = format!("exec git -c core.askPass='{chosen}' \"$@\"");
    f.program = program(&f.root.join("git-with-askpass"), &script);
    ended(&f.clone(&server.address("lib"))).unwrap();
}

#[test]
fn without_the_app_the_program_says_nothing_and_opens_nothing() {
    for line in ["", "1:abc"] {
        let output = std::process::Command::new(FLUXIO)
            .arg("Password for 'https://example.test': ")
            .env("FLUXIO_ASK", line)
            .output()
            .unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
    }
}
