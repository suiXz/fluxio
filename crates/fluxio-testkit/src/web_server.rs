//! A web server that git clones from and pushes to, for whoever gives the right name and password.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

/// The repositories of a folder, behind a name and a password.
pub struct WebServer {
    port: u16,
    rules: Arc<Mutex<Rules>>,
}

struct Rules {
    /// As a browser sends them: `Basic …`.
    login: String,
    /// What the server says to whoever is known, instead of answering.
    refusal: Option<u16>,
    /// The logins that were tried, right or not.
    tried: Vec<String>,
}

impl WebServer {
    /// Serves the repositories of `folder` until the end of the test.
    pub fn start(folder: &Path, user: &str, password: &str) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("the port").port();
        let rules = Arc::new(Mutex::new(Rules {
            login: basic(user, password),
            refusal: None,
            tried: Vec::new(),
        }));
        let (folder, shared) = (folder.to_path_buf(), rules.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // Git hangs up when it is stopped.
                let _ = answer(stream, &folder, &shared);
            }
        });
        Self { port, rules }
    }

    /// The address of a repository of the folder.
    pub fn address(&self, name: &str) -> String {
        format!("http://127.0.0.1:{}/{name}", self.port)
    }

    /// The server as git names it.
    pub fn name(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Wants another name and password from now on.
    pub fn change_login(&self, user: &str, password: &str) {
        self.rules().login = basic(user, password);
    }

    /// Answers with this status to whoever is known, as `403` to who may not write.
    pub fn refuse(&self, status: Option<u16>) {
        self.rules().refusal = status;
    }

    /// How many different logins were tried.
    pub fn logins_tried(&self) -> usize {
        let mut tried = self.rules().tried.clone();
        tried.dedup();
        tried.len()
    }

    fn rules(&self) -> std::sync::MutexGuard<'_, Rules> {
        self.rules.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Answers one request, then hangs up.
fn answer(mut stream: TcpStream, folder: &Path, rules: &Mutex<Rules>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let (mut login, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "authorization" => login = value.trim().to_owned(),
            "content-length" => length = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let (is_known, refusal) = {
        let mut rules = rules.lock().unwrap_or_else(PoisonError::into_inner);
        if !login.is_empty() {
            rules.tried.push(login.clone());
        }
        (login == rules.login, rules.refusal)
    };
    let target = first.split(' ').nth(1).unwrap_or_default();
    let (status, kind, body) = match refusal {
        _ if !is_known => (401, String::new(), Vec::new()),
        Some(status) => (status, String::new(), Vec::new()),
        None => match serve(folder, target, &body) {
            Some((kind, body)) => (200, kind, body),
            None => (404, String::new(), Vec::new()),
        },
    };
    write!(
        stream,
        "HTTP/1.1 {status} -\r\nWWW-Authenticate: Basic realm=\"test\"\r\nContent-Type: {kind}\r\n\
         Cache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

/// The type and the content of an answer: what `git http-backend` does, which is not everywhere.
fn serve(folder: &Path, target: &str, body: &[u8]) -> Option<(String, Vec<u8>)> {
    if let Some((path, service)) = target.split_once("/info/refs?service=git-") {
        let mut said = format!("{:04x}# service=git-{service}\n", service.len() + 19).into_bytes();
        said.extend(b"0000");
        said.extend(run(
            &repository(folder, path)?,
            service,
            &["--advertise-refs"],
            &[],
        )?);
        return Some((format!("application/x-git-{service}-advertisement"), said));
    }
    let (path, service) = target.rsplit_once("/git-")?;
    let said = run(&repository(folder, path)?, service, &[], body)?;
    Some((format!("application/x-git-{service}-result"), said))
}

fn repository(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = folder.join(path.trim_start_matches('/'));
    path.is_dir().then_some(path)
}

/// Runs `git upload-pack` or `git receive-pack` for one request.
fn run(repository: &Path, service: &str, options: &[&str], input: &[u8]) -> Option<Vec<u8>> {
    let service = ["upload-pack", "receive-pack"]
        .into_iter()
        .find(|known| *known == service)?;
    let mut git = Command::new("git")
        .args([service, "--stateless-rpc"])
        .args(options)
        .arg(repository)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run git");
    let mut stdin = git.stdin.take().expect("the input of git");
    let input = input.to_vec();
    let writes = std::thread::spawn(move || stdin.write_all(&input));
    let output = git.wait_with_output().expect("the output of git");
    let _ = writes.join();
    Some(output.stdout)
}

/// A name and a password as they travel, in base 64.
fn basic(user: &str, password: &str) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = "Basic ".to_owned();
    for part in format!("{user}:{password}").into_bytes().chunks(3) {
        let bytes = [0, 1, 2].map(|index| part.get(index).copied().unwrap_or(0));
        let number = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
        for index in 0..4 {
            let letter = LETTERS[(number >> (18 - 6 * index) & 63) as usize];
            text.push(if index <= part.len() {
                letter.into()
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_login_is_written_as_the_web_does() {
        assert_eq!(super::basic("me", "a"), "Basic bWU6YQ==");
        assert_eq!(super::basic("me", "ab"), "Basic bWU6YWI=");
        assert_eq!(super::basic("me", "é"), "Basic bWU6w6k=");
        assert_eq!(super::basic("me", "abc"), "Basic bWU6YWJj");
    }
}
