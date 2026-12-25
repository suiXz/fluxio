//! What the user answered since an action started: one answer serves for the whole of it.

use std::fmt;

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
    /// The user must be asked, again when the answer given before was `refused`.
    Ask { refused: bool },
    /// The user wants to hear nothing more.
    Refuse,
}

/// The program that asks, by its number; the system may not tell.
pub(super) type Caller = Option<u64>;

#[derive(Default)]
pub(super) struct Memory {
    answers: Vec<(Question, Answer)>,
    given: Vec<(u64, Question)>,
    stopped: bool,
}

impl Memory {
    /// What to do with `question`, asked by `caller`.
    pub fn recall(&mut self, caller: Caller, question: &Question) -> Recall {
        if self.stopped {
            return Recall::Refuse;
        }
        // SSH and Git LFS ask again when an answer was refused; another program only needs the same.
        let mut given = self.given.iter();
        if given.any(|(who, what)| Some(*who) == caller && what == question) {
            self.forget(question);
            return Recall::Ask { refused: true };
        }
        let mut answers = self.answers.iter();
        let Some(said) = answers.find_map(|(asked, answer)| said(question, asked, answer)) else {
            return Recall::Ask { refused: false };
        };
        self.give(caller, question);
        Recall::Known(said)
    }

    /// Keeps what the user answered to `question`, and gives what `caller` waits for.
    pub fn learn(&mut self, caller: Caller, question: &Question, answer: Answer) -> Option<String> {
        let said = said(question, question, &answer)?;
        // A code changes each time; a touch has no answer.
        if !matches!(question, Question::Other { .. } | Question::Touch { .. }) {
            self.forget(question);
            self.answers.push((question.clone(), answer));
            self.give(caller, question);
        }
        Some(said)
    }

    /// The user gave up: nothing more is asked.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    fn give(&mut self, caller: Caller, question: &Question) {
        self.given.extend(caller.map(|who| (who, question.clone())));
    }

    /// Drops an answer, and who got it: they may ask for the next one.
    fn forget(&mut self, question: &Question) {
        self.answers.retain(|(asked, _)| !is_same(asked, question));
        self.given.retain(|(_, asked)| !is_same(asked, question));
    }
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
        assert_eq!(memory.recall(GIT, &name), Recall::Ask { refused: false });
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
            assert_eq!(
                memory.recall(GIT, &question),
                Recall::Ask { refused: false }
            );
        }
    }

    #[test]
    fn the_same_program_asks_again_when_it_was_refused() {
        let mut memory = Memory::default();
        let text = |text: &str| Answer::Text(text.to_owned());
        memory.learn(SSH, &passphrase(), text("wrong"));
        assert_eq!(memory.recall(GIT, &passphrase()), known("wrong"));
        let refused = Recall::Ask { refused: true };
        assert_eq!(memory.recall(SSH, &passphrase()), refused);
        // Forgotten for everyone.
        assert_eq!(
            memory.recall(Some(9), &passphrase()),
            Recall::Ask { refused: false }
        );
        memory.learn(SSH, &passphrase(), text("right"));
        assert_eq!(memory.recall(Some(9), &passphrase()), known("right"));
    }

    #[test]
    fn a_refused_name_forgets_its_secret() {
        let mut memory = Memory::default();
        let (name, secret) = (login("https://a", None), login("https://a", Some("me")));
        memory.learn(GIT, &name, me());
        memory.recall(GIT, &secret);
        assert_eq!(memory.recall(GIT, &name), Recall::Ask { refused: true });
        let other = Answer::Login {
            user: "me".into(),
            secret: "new".into(),
        };
        memory.learn(GIT, &name, other);
        // The secret is not the one refused before.
        assert_eq!(memory.recall(GIT, &secret), known("new"));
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
            assert_eq!(memory.recall(caller, &code), Recall::Ask { refused: false });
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
