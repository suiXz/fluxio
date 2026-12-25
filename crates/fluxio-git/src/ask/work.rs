//! Work that may ask the user something before it ends.

use std::path::PathBuf;
use std::sync::mpsc;

use super::line::{Asked, Line};
use crate::programs::{AskProgram, TerminalEnv};

/// What is heard from work under way: `Ended` comes last.
#[derive(Debug)]
pub enum News<T, P = ()> {
    /// How far it is.
    Progress(P),
    /// It waits for the user.
    Asked(Asked),
    Ended(T),
}

/// Work under way in a thread of its own. Dropped, it goes on, but what it asks is refused.
pub struct Work<T, P = ()> {
    news: mpsc::Receiver<News<T, P>>,
}

impl<T: Send + 'static, P: Send + 'static> Work<T, P> {
    /// Starts `work`, which gets the environment to give to git and a way to tell how far it is.
    ///
    /// Git starts `asker` to ask something; without it, what needs an answer fails.
    pub fn start(
        asker: Option<PathBuf>,
        env: TerminalEnv,
        work: impl FnOnce(TerminalEnv, &dyn Fn(P)) -> T + Send + 'static,
    ) -> Self {
        let (sender, news) = mpsc::channel();
        std::thread::spawn(move || {
            let told = sender.clone();
            let line = asker.and_then(|program| {
                let show = move |asked| drop(told.send(News::Asked(asked)));
                Some((program, Line::open(show).ok()?))
            });
            let asker = line.as_ref().map(|(program, line)| AskProgram {
                path: program.clone(),
                line: line.address(),
            });
            let result = work(TerminalEnv { asker, ..env }, &|progress| {
                let _ = sender.send(News::Progress(progress));
            });
            drop(line);
            let _ = sender.send(News::Ended(result));
        });
        Self { news }
    }

    /// Waits for what comes next; nothing does after the end.
    pub fn next(&self) -> Option<News<T, P>> {
        self.news.recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::relay::ask;
    use super::super::{Answer, Question};
    use super::*;

    #[test]
    fn work_tells_how_far_it_is_then_asks_then_ends() {
        let work = Work::start(
            Some("fluxio".into()),
            TerminalEnv::default(),
            |env, tell| {
                tell(50);
                let asker = env.asker.unwrap();
                assert_eq!(asker.path, PathBuf::from("fluxio"));
                ask(&asker.line, None, "", "Code: ").ok()
            },
        );
        assert!(matches!(work.next(), Some(News::Progress(50))));
        let Some(News::Asked(asked)) = work.next() else {
            panic!("no question");
        };
        let text = "Code:".to_owned();
        assert_eq!(asked.question, Question::Other { text });
        asked.answer(Answer::Text("123".into()));
        let Some(News::Ended(Some(said))) = work.next() else {
            panic!("no end");
        };
        assert_eq!(said, "123");
        assert!(work.next().is_none());
    }

    #[test]
    fn work_that_nobody_follows_is_refused_an_answer() {
        let (sender, said) = mpsc::channel();
        let work =
            Work::<(), ()>::start(Some("a".into()), TerminalEnv::default(), move |env, _| {
                let line = env.asker.unwrap().line;
                sender.send(ask(&line, None, "", "Code: ").ok()).unwrap();
            });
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
        let work = Work::<_>::start(None, env, |env, _| env);
        let Some(News::Ended(env)) = work.next() else {
            panic!("no end");
        };
        assert_eq!(env, expected);
    }
}
