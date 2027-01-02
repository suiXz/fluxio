//! A web server that gives answers written in advance, and keeps what it was asked.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::request::Request;

/// Stands for a service on the web, until the end of the test.
pub struct ApiServer {
    port: u16,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    answers: Vec<Answer>,
    asked: Vec<Request>,
}

#[derive(Clone)]
struct Answer {
    /// What the method, the target and the body have to hold, in this order.
    wanted: [String; 3],
    status: u16,
    headers: String,
    body: String,
}

impl ApiServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("the port").port();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let kept = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A client may hang up before the end.
                let _ = answer(stream, &kept);
            }
        });
        Self { port, shared }
    }

    /// `http://127.0.0.1:…`, with no slash at the end.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Answers `body` to a GET whose target starts with `target`. The last one given wins.
    pub fn get(&self, target: &str, body: &str) {
        self.say("GET", target, "", 200, "", body);
    }

    /// Answers `body` to a POST whose target starts with `target`, and whose body holds `words`.
    pub fn post(&self, target: &str, words: &str, body: &str) {
        self.say("POST", target, words, 200, "", body);
    }

    /// Answers everything with `status`; `headers` has one `Name: value` a line.
    pub fn refuse(&self, status: u16, headers: &str) {
        self.say("", "", "", status, headers, "");
    }

    /// The general form of the others. Each line of `headers` is `Name: value`.
    pub fn say(
        &self,
        method: &str,
        target: &str,
        words: &str,
        status: u16,
        headers: &str,
        body: &str,
    ) {
        self.shared().answers.push(Answer {
            wanted: [method, target, words].map(str::to_owned),
            status,
            headers: headers.lines().map(|line| format!("{line}\r\n")).collect(),
            body: body.to_owned(),
        });
    }

    /// All that was asked, in order.
    pub fn asked(&self) -> Vec<Request> {
        self.shared().asked.clone()
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Answers one request, then hangs up.
fn answer(mut stream: TcpStream, shared: &Mutex<Shared>) -> std::io::Result<()> {
    let request = Request::read(&stream)?;
    let text = String::from_utf8_lossy(&request.body).into_owned();
    let found = {
        let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let found = shared.answers.iter().rev().find(|answer| {
            let [method, target, words] = &answer.wanted;
            request.method.starts_with(method)
                && request.target.starts_with(target)
                && text.contains(words)
        });
        let found = found.cloned();
        shared.asked.push(request);
        found
    };
    let (status, headers, body) = match found {
        Some(answer) => (answer.status, answer.headers, answer.body),
        None => (404, String::new(), String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status} -\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
