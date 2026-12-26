//! What the user answered since an action started: one answer serves for the whole of it.

use std::fmt;

use fluxio_core::is_token;

use super::question::Question;

/// What the user answers.
#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Login {
        user: String,
        secret: String,
    },
    /// A passphrase, a password or a code.
    Text(String),
    /// The new server is the right one.
    Trust,
}

impl fmt::Debug for Answer {
    /// Never what is secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Answer::Login { .. } => "Login",
            Answer::Text(_) => "Text",
            Answer::Trust => "Trust",
        })
    }
}

/// What to do with a question.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Recall {
    /// The user gave the answer already.
    Known(String),
    /// The user must be asked, again when the answer given before was `refused`; `user` is the
    /// name it had.
    Ask { refused: bool, user: Option<String> },
    /// The user wants to hear nothing more.
    Refuse,
}

/// The program that asks, by its number; the system may not tell.
pub(super) type Caller = Option<u64>;

#[derive(Default)]
pub(super) struct Memory {
    answers: Vec<(Question, Answer)>,
    given: Vec<(u64, Question)>,
    /// The servers that refused a login, and the name it had, until there is another one.
    refused: Vec<(String, String)>,
    /// How many answers the user gave.
    learned: usize,
    stopped: bool,
}

impl Memory {
    /// What to do with `question`, asked by `caller`.
    pub fn recall(&mut self, caller: Caller, question: &Question) -> Recall {
        if self.stopped {
            return Recall::Refuse;
        }
        // SSH asks again when an answer was refused; another program only needs the same.
        let mut given = self.given.iter();
        if given.any(|(who, what)| Some(*who) == caller && what == question) {
            self.forget(question);
            return Recall::Ask {
                refused: true,
                user: None,
            };
        }
        let mut answers = self.answers.iter();
        let Some(said) = answers.find_map(|(asked, answer)| said(question, asked, answer)) else {
            let mut refused = self.refused.iter();
            let user = match question {
                Question::Login { server, .. } => refused.find(|(place, _)| place == server),
                _ => None,
            };
            return Recall::Ask {
                refused: user.is_some(),
                user: user.map(|(_, name)| name.clone()),
            };
        };
        self.give(caller, question);
        Recall::Known(said)
    }

    /// Keeps what the user answered to `question`, and gives what `caller` waits for.
    pub fn learn(&mut self, caller: Caller, question: &Question, answer: Answer) -> Option<String> {
        let said = said(question, question, &answer)?;
        self.learned += 1;
        // A code changes each time; a touch has no answer.
        if !matches!(question, Question::Other { .. } | Question::Touch { .. }) {
            self.forget(question);
            self.answers.push((question.clone(), answer));
            self.give(caller, question);
        }
        Some(said)
    }

    pub fn learned(&self) -> usize {
        self.learned
    }

    /// Forgets the login refused at `address`, or all of them when nobody said where: it is to be
    /// asked again. Says whether the user had given one.
    pub fn refuse_login(&mut self, address: &str) -> bool {
        let before = self.answers.len();
        self.answers
            .retain(|(asked, answer)| match (asked, answer) {
                (Question::Login { server, .. }, Answer::Login { user, .. })
                    if address.is_empty() || is_at(address, server) =>
                {
                    self.refused.push((server.clone(), user.clone()));
                    false
                }
                _ => true,
            });
        self.answers.len() < before
    }

    /// The name the user gave at `address`, unless it is a secret too.
    pub fn user_at(&self, address: &str) -> Option<String> {
        let mut answers = self.answers.iter();
        answers.find_map(|(asked, answer)| match (asked, answer) {
            (Question::Login { server, .. }, Answer::Login { user, .. })
                if is_at(address, server) && !is_token(user) =>
            {
                Some(user.clone())
            }
            _ => None,
        })
    }

    /// The user gave up: nothing more is asked.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    fn give(&mut self, caller: Caller, question: &Question) {
        // Git fails when a login is refused, and Git LFS asks for it before each request.
        if !matches!(question, Question::Login { .. }) {
            self.given.extend(caller.map(|who| (who, question.clone())));
        }
    }

    /// Drops an answer, and who got it: they may ask for the next one.
    fn forget(&mut self, question: &Question) {
        if let Question::Login { server, .. } = question {
            self.refused.retain(|(place, _)| place != server);
        }
        self.answers.retain(|(asked, _)| !is_same(asked, question));
        self.given.retain(|(_, asked)| !is_same(asked, question));
    }
}

/// Whether the repository at `address` is on `server`.
fn is_at(address: &str, server: &str) -> bool {
    let rest = address.strip_prefix(server);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether an answer to one question goes for the other.
fn is_same(a: &Question, b: &Question) -> bool {
    match (a, b) {
        (Question::Login { server: a, .. }, Question::Login { server: b, .. }) => a == b,
        _ => a == b,
    }
}

/// What the program that asks `question` is told, when `answer` was given to `asked`.
fn said(question: &Question, asked: &Question, answer: &Answer) -> Option<String> {
    if !is_same(question, asked) {
        return None;
    }
    match (question, answer) {
        (Question::Login { user: None, .. }, Answer::Login { user, .. }) => Some(user.clone()),
        (
            Question::Login {
                user: Some(name), ..
            },
            Answer::Login { user, secret },
        ) => (name == user).then(|| secret.clone()),
        (Question::NewServer(_), Answer::Trust) => Some("yes".to_owned()),
        (
            Question::Passphrase { .. } | Question::Password { .. } | Question::Other { .. },
            Answer::Text(text),
        ) => Some(text.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIT: Caller = Some(7);
    const SSH: Caller = Some(8);
    const FIRST: Recall = Recall::Ask {
        refused: false,
        user: None,
    };
    const AGAIN: Recall = Recall::Ask {
        refused: true,
        user: None,
    };

    fn login(server: &str, user: Option<&str>) -> Question {
        Question::Login {
            server: server.to_owned(),
            user: user.map(str::to_owned),
        }
    }

    fn passphrase() -> Question {
        Question::Passphrase {
            key: Some("/home/me/.ssh/id".into()),
        }
    }

    fn me() -> Answer {
        Answer::Login {
            user: "me".into(),
            secret: "token".into(),
        }
    }

    fn known(text: &str) -> Recall {
        Recall::Known(text.to_owned())
    }

    #[test]
    fn a_name_and_its_secret_are_one_answer() {
        let mut memory = Memory::default();
        let (name, secret) = (login("https://a", None), login("https://a", Some("me")));
        assert_eq!(memory.recall(GIT, &name), FIRST);
        assert_eq!(memory.learn(GIT, &name, me()), Some("me".into()));
        assert_eq!(memory.recall(GIT, &secret), known("token"));
        // Another git of the same action.
        assert_eq!(memory.recall(SSH, &name), known("me"));
        assert_eq!(memory.recall(SSH, &secret), known("token"));
    }

    #[test]
    fn an_answer_is_only_for_its_server_and_its_user() {
        let mut memory = Memory::default();
        memory.learn(GIT, &login("https://a", None), me());
        for question in [
            login("https://b", None),
            login("http://a", None),
            login("https://a", Some("you")),
        ] {
            assert_eq!(memory.recall(GIT, &question), FIRST);
        }
    }

    #[test]
    fn the_same_program_asks_again_when_it_was_refused() {
        let mut memory = Memory::default();
        let text = |text: &str| Answer::Text(text.to_owned());
        memory.learn(SSH, &passphrase(), text("wrong"));
        assert_eq!(memory.recall(GIT, &passphrase()), known("wrong"));
        assert_eq!(memory.recall(SSH, &passphrase()), AGAIN);
        // Forgotten for everyone.
        assert_eq!(memory.recall(Some(9), &passphrase()), FIRST);
        memory.learn(SSH, &passphrase(), text("right"));
        assert_eq!(memory.recall(Some(9), &passphrase()), known("right"));
    }

    #[test]
    fn a_login_asked_again_was_not_refused() {
        let mut memory = Memory::default();
        let (name, secret) = (login("https://a", None), login("https://a", Some("me")));
        memory.learn(GIT, &name, me());
        for _ in 0..3 {
            assert_eq!(memory.recall(GIT, &name), known("me"));
            assert_eq!(memory.recall(GIT, &secret), known("token"));
        }
    }

    #[test]
    fn a_login_refused_by_its_server_is_asked_again_from_its_name() {
        let mut memory = Memory::default();
        let (name, other) = (login("https://a", None), login("https://a.b", None));
        memory.learn(GIT, &name, me());
        memory.learn(GIT, &other, me());
        assert_eq!(memory.user_at("https://a/team/x.git"), Some("me".into()));
        assert!(memory.refuse_login("https://a/team/x.git"));
        assert_eq!(memory.user_at("https://a/team/x.git"), None);
        // Nothing more to refuse there.
        assert!(!memory.refuse_login("https://a/team/x.git"));
        let again = Recall::Ask {
            refused: true,
            user: Some("me".into()),
        };
        assert_eq!(memory.recall(GIT, &name), again);
        assert_eq!(memory.recall(GIT, &other), known("me"));
        memory.learn(GIT, &name, me());
        assert_eq!(memory.recall(GIT, &name), known("me"));
        // Forgotten once there is another answer.
        assert!(memory.refuse_login("https://a.b"));
        assert_eq!(memory.recall(SSH, &name), known("me"));
    }

    #[test]
    fn every_login_is_refused_when_nobody_says_which() {
        let mut memory = Memory::default();
        memory.learn(GIT, &login("https://a", None), me());
        memory.learn(SSH, &passphrase(), Answer::Text("a".into()));
        assert!(memory.refuse_login(""));
        assert!(!memory.refuse_login(""));
        assert_eq!(memory.recall(GIT, &passphrase()), known("a"));
    }

    #[test]
    fn a_program_without_a_number_gets_what_is_known() {
        let mut memory = Memory::default();
        memory.learn(None, &passphrase(), Answer::Text("a".into()));
        assert_eq!(memory.recall(None, &passphrase()), known("a"));
        assert_eq!(memory.recall(None, &passphrase()), known("a"));
    }

    #[test]
    fn a_code_is_asked_each_time() {
        let mut memory = Memory::default();
        let code = Question::Other {
            text: "(git@a) Code:".into(),
        };
        let given = memory.learn(SSH, &code, Answer::Text("123".into()));
        assert_eq!(given, Some("123".into()));
        for caller in [SSH, GIT] {
            assert_eq!(memory.recall(caller, &code), FIRST);
        }
    }

    #[test]
    fn an_answer_of_another_kind_is_not_given() {
        let mut memory = Memory::default();
        assert_eq!(memory.learn(SSH, &passphrase(), Answer::Trust), None);
        assert_eq!(
            memory.learn(SSH, &login("https://a", None), Answer::Trust),
            None
        );
        let answer = Answer::Text("a".into());
        let key = Question::Touch { key: "a".into() };
        assert_eq!(memory.learn(SSH, &key, answer), None);
    }

    #[test]
    fn nothing_is_asked_once_the_user_gave_up() {
        let mut memory = Memory::default();
        memory.learn(SSH, &passphrase(), Answer::Text("a".into()));
        memory.stop();
        assert_eq!(memory.recall(GIT, &passphrase()), Recall::Refuse);
        assert_eq!(
            memory.recall(GIT, &login("https://a", None)),
            Recall::Refuse
        );
    }

    #[test]
    fn a_secret_is_never_written() {
        let written = format!("{:?} {:?}", me(), Answer::Text("token".into()));
        assert_eq!(written, "Login Text");
    }
}
