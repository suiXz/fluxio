//! Work that may ask the user something before it ends.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use super::key;
use super::line::{Asked, Line};
use super::memory::Answer;
use super::question::Question;
use crate::actions::{GitFailure, GitProblem};
use crate::hook_run::{FailedHook, HookRun, HookWatch, RunningHook};
use crate::large_files::{Follower, LargeFile, LeftOuts};
use crate::programs::{AskProgram, Lfs, TerminalEnv};
use crate::server;

/// What is heard from work under way: `Ended` comes last.
#[derive(Debug)]
pub enum News<T, P = ()> {
    /// How far it is.
    Progress(P),
    /// How far Git LFS is with a file.
    LargeFile(LargeFile),
    /// Git ends well, but without some large files.
    LeftOut(GitProblem),
    /// A hook has been running for a while; nothing once it has ended.
    Hook(Option<RunningHook>),
    /// A hook failed once the work was done.
    HookFailed(Box<FailedHook>),
    /// The hooks that ran, in order.
    HooksRan(Vec<HookRun>),
    /// It waits for the user.
    Asked(Asked),
    Ended(Result<T, GitFailure>),
}

/// Work under way in a thread of its own. Dropped, it goes on, but what it asks is refused.
pub struct Work<T, P = ()> {
    news: mpsc::Receiver<News<T, P>>,
}

impl<T: Send + 'static, P: Send + 'static> Work<T, P> {
    /// Starts `work`, which gets the environment to give to git and a way to tell how far it is.
    /// It is done again when a server refuses a login, or has not waited for the user: nothing has
    /// changed by then.
    ///
    /// Git starts `asker` to ask something; without it, what needs an answer fails.
    pub fn start(
        asker: Option<PathBuf>,
        git: &Path,
        env: TerminalEnv,
        work: impl Fn(TerminalEnv, &dyn Fn(P)) -> Result<T, GitFailure> + Send + 'static,
    ) -> Self {
        let (sender, news) = mpsc::channel();
        let git = git.to_owned();
        std::thread::spawn(move || {
            let told = sender.clone();
            let line = asker.and_then(|program| {
                let show = move |asked| drop(told.send(News::Asked(asked)));
                let (judge, env) = (program.clone(), env.clone());
                let is_right = move |question: &Question, answer: &Answer| match (question, answer)
                {
                    (Question::Passphrase { key: Some(path) }, Answer::Text(text)) => {
                        !key::is_wrong(&git, &env, &judge, path, text)
                    }
                    _ => true,
                };
                Some((program, Line::open(show, is_right).ok()?))
            });
            let asker = line.as_ref().map(|(program, line)| AskProgram {
                path: program.clone(),
                line: line.address(),
            });
            let told = sender.clone();
            let follower = (env.lfs != Lfs::Missing)
                .then(|| Follower::start(move |file| drop(told.send(News::LargeFile(file)))))
                .flatten();
            let lfs_progress = follower.as_ref().map(|follower| follower.file().to_owned());
            let left_out = (env.lfs != Lfs::Missing).then(LeftOuts::default);
            let told = sender.clone();
            let hooks = HookWatch::new(move |hook| drop(told.send(News::Hook(hook))));
            let env = TerminalEnv {
                asker,
                lfs_progress,
                left_out: left_out.clone(),
                hooks: Some(hooks.clone()),
                ..env
            };
            let run = || {
                work(env.clone(), &|progress| {
                    let _ = sender.send(News::Progress(progress));
                })
            };
            let result = match &line {
                Some((_, line)) => until_known(line, run),
                None => run(),
            };
            drop(line);
            drop(follower);
            if let Some(problem) = left_out.and_then(|left_out| left_out.take()) {
                let _ = sender.send(News::LeftOut(problem));
            }
            let runs = hooks.runs();
            if !runs.is_empty() {
                let _ = sender.send(News::HooksRan(runs));
            }
            if result.is_ok()
                && let Some(hook) = hooks.late_failure()
            {
                let _ = sender.send(News::HookFailed(Box::new(hook)));
            }
            let _ = sender.send(News::Ended(result));
        });
        Self { news }
    }

    /// Waits for what comes next; nothing does after the end.
    pub fn next(&self) -> Option<News<T, P>> {
        self.news.recv().ok()
    }
}

/// Runs `work` until the servers know who asks, or until the user gives up.
fn until_known<T>(line: &Line, work: impl Fn() -> Result<T, GitFailure>) -> Result<T, GitFailure> {
    // Git drops the login it kept once it is refused: it then asks for another one.
    let mut may_have_dropped = true;
    loop {
        let learned = line.memory().learned();
        let mut result = work();
        let Err(failure) = &mut result else {
            return result;
        };
        match &mut failure.problem {
            Some(GitProblem::LoginRefused(server))
                if !failure.done
                    && (line.memory().refuse_login(&server.address)
                        || std::mem::take(&mut may_have_dropped)) =>
            {
                continue;
            }
            Some(
                GitProblem::LoginRefused(server)
                | GitProblem::NotAllowed { server, .. }
                | GitProblem::NotOnServer(server),
            ) if server.user.is_none() => server.user = line.memory().user_at(&server.address),
            // A server waits a minute or two, not for the time a user needs.
            None if !failure.done
                && server::was_cut(&failure.message)
                && line.memory().learned() > learned =>
            {
                continue;
            }
            _ => {}
        }
        return result;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::super::relay::ask;
    use super::super::{Answer, Question};
    use super::*;
    use crate::server::Server;

    const ADDRESS: &str = "https://a/team/x.git";

    fn git() -> &'static Path {
        Path::new("git")
    }

    fn server(user: Option<&str>) -> Server {
        Server {
            address: ADDRESS.into(),
            user: user.map(str::to_owned),
        }
    }

    /// Asks for a login as git does; nothing once the user gave up.
    fn ask_login(env: &TerminalEnv) -> Option<String> {
        let line = &env.asker.as_ref()?.line;
        let user = ask(line, None, "", "Username for 'https://a': ").ok()?;
        let question = format!("Password for 'https://{user}@a': ");
        ask(line, None, "", &question).ok()
    }

    fn asked<T, P>(work: &Work<T, P>) -> Asked
    where
        T: std::fmt::Debug + Send + 'static,
        P: std::fmt::Debug + Send + 'static,
    {
        match work.next() {
            Some(News::Asked(asked)) => asked,
            news => panic!("no question but {news:?}"),
        }
    }

    fn login(secret: &str) -> Answer {
        Answer::Login {
            user: "me".into(),
            secret: secret.into(),
        }
    }

    #[test]
    fn a_refused_login_is_asked_again_from_its_name() {
        let program = Some("fluxio".into());
        let work =
            Work::<_>::start(
                program,
                git(),
                TerminalEnv::default(),
                |env, _| match ask_login(&env).as_deref() {
                    Some("right") => Ok(()),
                    Some(_) => Err(GitProblem::LoginRefused(server(None)).into()),
                    None => Err(GitFailure::default()),
                },
            );
        let first = asked(&work);
        assert!(!first.refused && first.user.is_none());
        first.answer(login("wrong"));
        for secret in ["wrong again", "right"] {
            let again = asked(&work);
            assert!(again.refused && again.user.as_deref() == Some("me"));
            again.answer(login(secret));
        }
        assert!(matches!(work.next(), Some(News::Ended(Ok(())))));
    }

    #[test]
    fn a_login_git_had_kept_is_tried_only_once_more() {
        for (program, tries) in [(Some("fluxio".into()), 2), (None, 1)] {
            let count = Arc::new(AtomicUsize::new(0));
            let counted = count.clone();
            let work = Work::<()>::start(program, git(), TerminalEnv::default(), move |_, _| {
                counted.fetch_add(1, Ordering::Relaxed);
                Err(GitProblem::LoginRefused(server(None)).into())
            });
            assert!(matches!(work.next(), Some(News::Ended(Err(_)))));
            assert_eq!(count.load(Ordering::Relaxed), tries);
        }
    }

    #[test]
    fn a_failure_names_who_was_refused() {
        let program = Some("fluxio".into());
        let work = Work::<()>::start(program, git(), TerminalEnv::default(), |env, _| {
            ask_login(&env);
            Err(GitProblem::NotOnServer(server(None)).into())
        });
        asked(&work).answer(login("a"));
        let Some(News::Ended(Err(failure))) = work.next() else {
            panic!("no failure");
        };
        let expected = GitProblem::NotOnServer(server(Some("me")));
        assert_eq!(failure.problem, Some(expected));
    }

    #[test]
    fn work_tells_how_far_it_is_then_asks_then_ends() {
        let work = Work::start(
            Some("fluxio".into()),
            git(),
            TerminalEnv::default(),
            |env, tell| {
                tell(50);
                let asker = env.asker.unwrap();
                assert_eq!(asker.path, PathBuf::from("fluxio"));
                Ok(ask(&asker.line, None, "", "Code: ").unwrap())
            },
        );
        assert!(matches!(work.next(), Some(News::Progress(50))));
        let question = asked(&work);
        let text = "Code:".to_owned();
        assert_eq!(question.question, Question::Other { text });
        question.answer(Answer::Text("123".into()));
        let Some(News::Ended(Ok(said))) = work.next() else {
            panic!("no end");
        };
        assert_eq!(said, "123");
        assert!(work.next().is_none());
    }

    #[test]
    fn a_server_that_has_not_waited_is_called_again() {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let program = Some("fluxio".into());
        let work = Work::<()>::start(program, git(), TerminalEnv::default(), move |env, _| {
            let line = env.asker.unwrap().line;
            let said = ask(&line, None, "", "me@a's password: ").unwrap();
            assert_eq!(said, "secret");
            counted.fetch_add(1, Ordering::Relaxed);
            Err(GitFailure {
                message: "Connection closed by 192.0.2.1 port 22".into(),
                ..Default::default()
            })
        });
        asked(&work).answer(Answer::Text("secret".into()));
        // Not for ever: the second time, nothing kept it waiting.
        assert!(matches!(work.next(), Some(News::Ended(Err(_)))));
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn work_that_nobody_follows_is_refused_an_answer() {
        let (sender, said) = mpsc::channel();
        let work = Work::<(), ()>::start(
            Some("a".into()),
            git(),
            TerminalEnv::default(),
            move |env, _| {
                let line = env.asker.unwrap().line;
                sender.send(ask(&line, None, "", "Code: ").ok()).unwrap();
                Ok(())
            },
        );
        drop(work);
        assert_eq!(said.recv().unwrap(), None);
    }

    #[test]
    fn without_a_program_nothing_can_be_asked() {
        let env = TerminalEnv {
            path: Some("a".into()),
            ..Default::default()
        };
        let expected = env.clone();
        let work = Work::<_>::start(None, git(), env, |env, _| Ok(env));
        let Some(News::Ended(Ok(env))) = work.next() else {
            panic!("no end");
        };
        assert_eq!(env.asker, None);
        assert_eq!(env.path, expected.path);
    }
}
