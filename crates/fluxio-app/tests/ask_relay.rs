//! What git and SSH ask, passed on by the real program and answered here in place of the user.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::ask::{Answer, Asked, News, Question, Work};
use fluxio_git::create::{CloneRequest, Creator};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::server::Server;
use fluxio_git::ssh_keys::SshKeys;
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

    /// Runs an action in `main`.
    fn act(&self, action: GitAction) -> Work<()> {
        let (program, root) = (self.program.clone(), self.root.join("main"));
        Work::start(
            Some(FLUXIO.into()),
            &self.program,
            TerminalEnv::default(),
            move |env, _| {
                let (program, root) = (program.clone(), root.clone());
                Git { program, env, root }.run(&action)
            },
        )
    }

    /// The same for a login that is not enough: git gets another one first.
    fn act_with_other_login(&self, action: GitAction, server: &WebServer) -> Work<()> {
        let (program, root) = (self.program.clone(), self.root.join("main"));
        let address = server.address("lib");
        Work::start(
            Some(FLUXIO.into()),
            &self.program,
            TerminalEnv::default(),
            move |env, _| {
                let (program, root) = (program.clone(), root.clone());
                let git = Git { program, env, root };
                git.forget_login(&address).run(&action)
            },
        )
    }

    /// Makes git keep what it is told in a file, already filled with a login for `server`.
    fn keep_login(&mut self, server: &WebServer, login: &str) -> PathBuf {
        let file = self.root.join("kept");
        let kept = server.name().replace("//", &format!("//{login}@"));
        std::fs::write(&file, kept + "\n").unwrap();
        let script = format!(
            "exec git -c credential.helper='store --file=\"{}\"' \"$@\"",
            slashed(&file)
        );
        self.program = program(&self.root.join("git-that-keeps"), &script);
        file
    }

    /// Makes `origin` of `main` the repository `lib` of the server.
    fn follow(&self, address: &str) {
        git(
            &self.root.join("main"),
            &["remote", "add", "origin", address],
        );
    }

    fn clone(&self, address: &str) -> Work<()> {
        let request = CloneRequest {
            address: address.to_owned(),
            folder: self.root.join("copy"),
            submodules: true,
            scope: Default::default(),
            without_folders: false,
            profile: None,
        };
        let program = self.program.clone();
        Work::start(
            Some(FLUXIO.into()),
            &self.program,
            TerminalEnv::default(),
            move |env, _| {
                let (program, never) = (program.clone(), AtomicBool::new(false));
                Creator { program, env }.clone_repository(&request, &never, |_| {})
            },
        )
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
fn ended<T: std::fmt::Debug + Send + 'static>(work: &Work<T>) -> Result<T, GitFailure> {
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

fn push_tags() -> GitAction {
    GitAction::PushTags {
        remote: "origin".into(),
    }
}

fn fetch() -> GitAction {
    GitAction::Fetch { remote: None }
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
    f.follow(&server.address("lib").replace("//", "//me@"));
    let work = f.act(push_tags());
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
fn a_refused_login_is_asked_again_from_its_name() {
    let f = fixture();
    let server = WebServer::start(&f.root, "me", "token");
    let add = GitAction::AddSubmodule {
        url: server.address("lib"),
        path: "a".into(),
        branch: None,
    };
    let work = f.act(add);
    asked(&work).answer(login("me", "old"));
    let again = asked(&work);
    assert!(again.refused && again.user.as_deref() == Some("me"));
    again.answer(login("me", "token"));
    ended(&work).unwrap();
    assert!(f.root.join("main/a/.git").exists());
}

#[test]
fn an_old_login_kept_by_git_is_replaced() {
    let mut f = fixture();
    let server = WebServer::start(&f.root, "me", "new");
    let kept = f.keep_login(&server, "me:old");
    f.follow(&server.address("lib"));
    let work = f.act(fetch());
    let question = asked(&work);
    assert!(!question.refused && question.user.is_none());
    question.answer(login("me", "new"));
    ended(&work).unwrap();
    let kept = std::fs::read_to_string(kept).unwrap();
    assert!(kept.contains("me:new@") && !kept.contains("old"), "{kept}");
    // Nothing is asked any more.
    ended(&f.act(fetch())).unwrap();
}

#[test]
fn what_a_server_does_not_allow_is_explained() {
    let f = fixture();
    let server = WebServer::start(&f.root, "me", "token");
    f.follow(&server.address("lib"));
    let told = Server {
        address: server.address("lib"),
        user: Some("me".into()),
    };
    let problems = [
        (
            403,
            push_tags(),
            GitProblem::NotAllowed {
                server: told.clone(),
                writes: true,
            },
        ),
        (
            403,
            fetch(),
            GitProblem::NotAllowed {
                server: told.clone(),
                writes: false,
            },
        ),
        (404, fetch(), GitProblem::NotOnServer(told)),
    ];
    for (status, action, problem) in problems {
        server.refuse(Some(status));
        let work = f.act(action);
        asked(&work).answer(login("me", "token"));
        assert_eq!(ended(&work).unwrap_err().problem, Some(problem));
    }
}

#[test]
fn a_login_too_weak_is_forgotten_when_asked() {
    let mut f = fixture();
    let server = WebServer::start(&f.root, "me", "strong");
    let kept = f.keep_login(&server, "other:weak");
    f.follow(&server.address("lib"));
    let work = f.act_with_other_login(push_tags(), &server);
    asked(&work).answer(login("me", "strong"));
    ended(&work).unwrap();
    let kept = std::fs::read_to_string(kept).unwrap();
    assert!(
        kept.contains("me:strong@") && !kept.contains("weak"),
        "{kept}"
    );
}

#[test]
fn the_other_accounts_of_a_server_are_not_forgotten() {
    let mut f = fixture();
    let server = WebServer::start(&f.root, "work", "strong");
    let kept = f.keep_login(&server, "me:mine");
    let mut both = std::fs::read_to_string(&kept).unwrap();
    both.push_str(&both.replace("me:mine", "work:weak"));
    std::fs::write(&kept, &both).unwrap();
    // The address says which account is meant, as for a second one on the same server.
    f.follow(&server.address("lib").replace("//", "//work@"));
    let work = f.act_with_other_login(push_tags(), &server);
    asked(&work).answer(login("work", "strong"));
    ended(&work).unwrap();
    let kept = std::fs::read_to_string(kept).unwrap();
    assert!(kept.contains("me:mine@"), "{kept}");
    assert!(
        kept.contains("work:strong@") && !kept.contains("weak"),
        "{kept}"
    );
}

#[test]
fn a_helper_that_never_forgets_is_left_out() {
    let mut f = fixture();
    let server = WebServer::start(&f.root, "me", "strong");
    f.follow(&server.address("lib"));
    let helper = "!f() { test \"$1\" = get && echo username=other && echo password=weak; }; f";
    let main = f.root.join("main");
    let name = format!("credential.{}.helper", server.name());
    git(&main, &["config", &name, helper]);
    f.program = "git".into();
    let work = f.act_with_other_login(push_tags(), &server);
    asked(&work).answer(login("me", "strong"));
    ended(&work).unwrap();
}

#[test]
fn a_server_that_is_gone_is_named() {
    let f = fixture();
    // Free again as soon as it is known: nobody listens there.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let place = listener.local_addr().unwrap().to_string();
    drop(listener);
    let address = format!("http://{place}/lib");
    f.follow(&address);
    let failure = ended(&f.act(fetch())).unwrap_err();
    let Some(GitProblem::Unreachable(server)) = failure.problem else {
        panic!("{failure:?}");
    };
    assert_eq!(server.name(), place);
    assert_eq!(server.address, address);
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
fn a_wrong_passphrase_is_known_before_ssh_has_it() {
    let mut f = fixture();
    // In a folder with a space, as many are on Windows.
    let folder = f.root.join("my keys");
    std::fs::create_dir(&folder).unwrap();
    let key = slashed(&folder.join("id"));
    let made = std::process::Command::new("git")
        .args(["-c", "alias.k=!ssh-keygen", "k", "-q", "-t", "ed25519"])
        .args(["-N", "sésame", "-f", &key])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let asks = format!(
        r#"said=$("$SSH_ASKPASS" "Enter passphrase for key '{key}': ") || exit 255
echo "$said" >&2
exit 255"#
    );
    let ssh = slashed(&program(&f.root.join("ssh"), &asks));
    let script = format!("exec git -c core.sshCommand='{ssh}' \"$@\"");
    f.program = program(&f.root.join("git-with-key"), &script);
    let work = f.clone("git@example.test:a");
    // More times than SSH would ask.
    for (tries, said) in ["a", "b", "c", "d", "sésame"].iter().enumerate() {
        let question = asked(&work);
        assert_eq!(question.refused, tries > 0);
        question.answer(Answer::Text((*said).into()));
    }
    let failure = ended(&work).unwrap_err();
    assert!(failure.message.contains("sésame"), "{failure:?}");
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

#[test]
fn a_new_key_is_made_with_its_passphrase_and_never_replaced() {
    let f = fixture();
    let keys = |folder: &str| SshKeys {
        program: "git".into(),
        env: TerminalEnv::default(),
        folder: f.root.join(folder).join(".ssh"),
    };
    for (home, passphrase) in [("my home", ""), ("other", "sésame 'ouvre' toi")] {
        let keys = keys(home);
        assert!(keys.list().is_empty() && !keys.has_new_key());
        let made = keys.make("me@example.test", passphrase, FLUXIO.as_ref());
        let made = made.unwrap();
        assert!(made.public.starts_with("ssh-ed25519 "));
        assert!(made.public.ends_with(" me@example.test"));
        assert_eq!((&*made.kind, &*made.name), ("ED25519", "me@example.test"));
        assert_eq!(made.has_passphrase, Some(!passphrase.is_empty()));
        // Neither a public part alone nor another file is a key.
        std::fs::write(keys.folder.join("alone.pub"), &made.public).unwrap();
        std::fs::write(keys.folder.join("known_hosts"), "x").unwrap();
        assert_eq!(keys.list(), std::slice::from_ref(&made));

        assert!(keys.has_new_key());
        keys.make("again", "", FLUXIO.as_ref()).unwrap_err();
        assert_eq!(keys.list(), [made]);
    }
}
