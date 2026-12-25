//! The line between an action and the programs it starts, open as long as the action runs.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::memory::{Answer, Caller, Memory, Recall};
use super::question::{self, Question};
use super::wire;

const CHECK_EVERY: Duration = Duration::from_millis(20);
/// A program that calls says at once what it wants.
const SPEAKS_WITHIN: Duration = Duration::from_secs(5);

/// A question that waits for the user. Dropped without an answer, it is refused, and so is
/// everything the action asks after it.
#[derive(Debug)]
pub struct Asked {
    pub question: Question,
    /// The answer given before was not the right one.
    pub refused: bool,
    /// The name that went with a refused login.
    pub user: Option<String>,
    answer: mpsc::Sender<Answer>,
    over: Arc<AtomicBool>,
}

impl Asked {
    pub fn answer(self, answer: Answer) {
        let _ = self.answer.send(answer);
    }

    /// Whether nobody waits for the answer any more: the server gave up, or the key was touched.
    pub fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

pub(super) struct Line {
    port: u16,
    desk: Arc<Desk>,
}

/// Where the calls arrive.
struct Desk {
    /// Told only to the programs of this action.
    code: String,
    closed: AtomicBool,
    memory: Mutex<Memory>,
    show: Box<dyn Fn(Asked) + Send + Sync>,
    is_right: Box<IsRight>,
}

/// Whether an answer can be the right one: what is known to be wrong is asked again at once.
type IsRight = dyn Fn(&Question, &Answer) -> bool + Send + Sync;

impl Line {
    /// Opens a line that only this computer can reach; `show` gets what only the user can answer.
    pub fn open(
        show: impl Fn(Asked) + Send + Sync + 'static,
        is_right: impl Fn(&Question, &Answer) -> bool + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let desk = Arc::new(Desk {
            code: new_code()?,
            closed: AtomicBool::new(false),
            memory: Mutex::default(),
            show: Box::new(show),
            is_right: Box::new(is_right),
        });
        let open = desk.clone();
        std::thread::spawn(move || {
            while !open.is_closed() {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(CHECK_EVERY);
                    continue;
                };
                let desk = open.clone();
                std::thread::spawn(move || desk.serve(stream));
            }
        });
        Ok(Self { port, desk })
    }

    /// What the programs of the action need to call.
    pub fn address(&self) -> String {
        format!("{}:{}", self.port, self.desk.code)
    }

    /// What the user answered so far.
    pub fn memory(&self) -> MutexGuard<'_, Memory> {
        self.desk.memory()
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.desk.closed.store(true, Ordering::Relaxed);
    }
}

impl Desk {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answers one call; the line is cut when there is nothing to say.
    fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        // macOS hands it over as the listener is: never waiting.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(SPEAKS_WITHIN))?;
        if !is_same(&wire::receive(&mut stream)?, &self.code) {
            return Ok(());
        }
        let caller = wire::receive(&mut stream)?.parse().ok();
        let hint = wire::receive(&mut stream)?;
        let question = question::read(&wire::receive(&mut stream)?, &hint);
        stream.set_nonblocking(true)?;
        let Some(answer) = self.answer(caller, question, &stream) else {
            return Ok(());
        };
        stream.set_nonblocking(false)?;
        wire::send(&mut stream, &answer)
    }

    /// The answer to a question: known already, or asked to the user. One question at a time: the
    /// others wait here for their turn.
    fn answer(&self, caller: Caller, question: Question, stream: &TcpStream) -> Option<String> {
        let mut memory = self.memory();
        if self.is_closed() || is_gone(stream) {
            return None;
        }
        let (mut refused, user) = match memory.recall(caller, &question) {
            Recall::Known(answer) => return Some(answer),
            Recall::Refuse => return None,
            Recall::Ask { refused, user } => (refused, user),
        };
        loop {
            let (sender, answers) = mpsc::channel();
            let over = Arc::new(AtomicBool::new(false));
            (self.show)(Asked {
                question: question.clone(),
                refused,
                user: user.clone(),
                answer: sender,
                over: over.clone(),
            });
            let answer = loop {
                match answers.recv_timeout(CHECK_EVERY) {
                    Ok(answer) => break Some(answer),
                    Err(RecvTimeoutError::Timeout) if self.is_closed() || is_gone(stream) => {
                        break None;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        memory.stop();
                        break None;
                    }
                }
            };
            over.store(true, Ordering::Relaxed);
            let answer = answer?;
            if (self.is_right)(&question, &answer) {
                return memory.learn(caller, &question, answer);
            }
            refused = true;
        }
    }
}

/// Whether the program that called has ended.
fn is_gone(stream: &TcpStream) -> bool {
    match stream.peek(&mut [0]) {
        Ok(size) => size == 0,
        Err(err) => !matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        ),
    }
}

/// A code nobody can guess.
fn new_code() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Compares two codes in the same time, however close they are.
fn is_same(a: &str, b: &str) -> bool {
    let bytes = a.bytes().zip(b.bytes());
    a.len() == b.len() && bytes.fold(0, |other, (a, b)| other | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::time::Instant;

    use super::super::relay::ask;
    use super::*;

    const KEY: &str = "Enter passphrase for key '/home/me/.ssh/id': ";
    const CODE: &str = "(git@example.test) Code:";
    const LIMIT: Duration = Duration::from_secs(20);

    fn open() -> (Line, Receiver<Asked>) {
        let (sender, asked) = mpsc::channel();
        let show = move |question| drop(sender.send(question));
        let line = Line::open(show, |_, answer| *answer != text("never")).unwrap();
        (line, asked)
    }

    fn text(text: &str) -> Answer {
        Answer::Text(text.to_owned())
    }

    /// Asks as a program started by `caller` does.
    fn call(line: &Line, caller: u64, question: &str) -> Receiver<Option<String>> {
        let (address, question) = (line.address(), question.to_owned());
        let (sender, said) = mpsc::channel();
        std::thread::spawn(move || {
            let answer = ask(&address, Some(caller), "", &question);
            sender.send(answer.ok())
        });
        said
    }

    fn wait_until(is_true: impl Fn() -> bool) {
        let end = Instant::now() + LIMIT;
        while !is_true() {
            assert!(Instant::now() < end, "it never came");
            std::thread::sleep(CHECK_EVERY);
        }
    }

    #[test]
    fn a_question_goes_to_the_user_and_the_answer_comes_back() {
        let (line, asked) = open();
        let said = call(&line, 1, KEY);
        let question = asked.recv_timeout(LIMIT).unwrap();
        let key = Some("/home/me/.ssh/id".to_owned());
        assert_eq!(question.question, Question::Passphrase { key });
        assert!(!question.refused && !question.is_over());
        question.answer(text("sésame"));
        assert_eq!(said.recv_timeout(LIMIT).unwrap().unwrap(), "sésame");
        // Another program of the action needs nobody.
        let again = call(&line, 2, KEY).recv_timeout(LIMIT).unwrap();
        assert_eq!(again.unwrap(), "sésame");
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn a_refused_answer_is_asked_again() {
        let (line, asked) = open();
        for (wrong_before, answer) in [(false, "wrong"), (true, "right")] {
            let said = call(&line, 1, KEY);
            let question = asked.recv_timeout(LIMIT).unwrap();
            assert_eq!(question.refused, wrong_before);
            question.answer(text(answer));
            assert_eq!(said.recv_timeout(LIMIT).unwrap().unwrap(), answer);
        }
    }

    #[test]
    fn an_answer_known_to_be_wrong_goes_no_further() {
        let (line, asked) = open();
        let said = call(&line, 1, KEY);
        for (refused, answer) in [(false, "never"), (true, "never"), (true, "right")] {
            let question = asked.recv_timeout(LIMIT).unwrap();
            assert_eq!(question.refused, refused);
            question.answer(text(answer));
        }
        assert_eq!(said.recv_timeout(LIMIT).unwrap().unwrap(), "right");
    }

    #[test]
    fn programs_that_ask_together_wait_for_one_answer() {
        let (line, asked) = open();
        let calls: Vec<_> = (0..3).map(|caller| call(&line, caller, KEY)).collect();
        asked.recv_timeout(LIMIT).unwrap().answer(text("a"));
        for said in calls {
            assert_eq!(said.recv_timeout(LIMIT).unwrap().unwrap(), "a");
        }
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn after_a_refusal_nothing_more_is_asked() {
        let (line, asked) = open();
        let said = call(&line, 1, KEY);
        drop(asked.recv_timeout(LIMIT).unwrap());
        assert_eq!(said.recv_timeout(LIMIT).unwrap(), None);
        assert_eq!(call(&line, 1, CODE).recv_timeout(LIMIT).unwrap(), None);
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn a_program_that_ends_waits_for_nothing() {
        let (line, asked) = open();
        // SSH stops the program once the security key is touched.
        let (port, code) = line.address().split_once(':').map(own).unwrap();
        let port: u16 = port.parse().unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        for text in [&code, "1", "none", "Confirm user presence for key K"] {
            wire::send(&mut stream, text).unwrap();
        }
        let question = asked.recv_timeout(LIMIT).unwrap();
        assert_eq!(question.question, Question::Touch { key: "K".into() });
        assert!(!question.is_over());
        drop(stream);
        wait_until(|| question.is_over());
        // The user did not give up: the next question is asked.
        drop(question);
        let said = call(&line, 1, CODE);
        asked.recv_timeout(LIMIT).unwrap().answer(text("123"));
        assert_eq!(said.recv_timeout(LIMIT).unwrap().unwrap(), "123");
    }

    #[test]
    fn a_closed_line_answers_nobody() {
        let (line, asked) = open();
        let (address, said) = (line.address(), call(&line, 1, KEY));
        let question = asked.recv_timeout(LIMIT).unwrap();
        drop(line);
        assert_eq!(said.recv_timeout(LIMIT).unwrap(), None);
        wait_until(|| question.is_over());
        wait_until(|| ask(&address, None, "", KEY).is_err());
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn only_the_programs_of_the_action_are_heard() {
        let (line, asked) = open();
        let (port, code) = line.address().split_once(':').map(own).unwrap();
        assert_eq!(code.len(), 32);
        assert_ne!(open().0.desk.code, code);
        for wrong in ["", &code[1..], &"0".repeat(32)] {
            assert!(ask(&format!("{port}:{wrong}"), None, "", KEY).is_err());
        }
        for nowhere in ["", "a:b", "1"] {
            assert!(ask(nowhere, None, "", KEY).is_err());
        }
        assert!(asked.try_recv().is_err());
    }

    fn own((a, b): (&str, &str)) -> (String, String) {
        (a.to_owned(), b.to_owned())
    }
}
