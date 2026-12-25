//! Fluxio as the program that git and SSH start to ask something.

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use super::wire;
use crate::host;

/// Where the open app listens: a port, then the code of the action.
pub(crate) const VARIABLE: &str = "FLUXIO_ASK";
/// The app is on the same computer.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);

/// Passes the question of git or SSH on to the open app, and writes the answer for them.
///
/// `None` when Fluxio was not started for that: to call before anything else.
pub fn relay() -> Option<ExitCode> {
    let line = std::env::var(VARIABLE).ok()?;
    let question = std::env::args_os().nth(1).unwrap_or_default();
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    let said = ask(&line, host::caller(), &hint, &question.to_string_lossy());
    let written = said.and_then(|answer| {
        let mut output = io::stdout().lock();
        output.write_all(format!("{answer}\n").as_bytes())?;
        output.flush()
    });
    Some(match written {
        Ok(()) => ExitCode::SUCCESS,
        // Git and SSH go on without an answer.
        Err(_) => ExitCode::FAILURE,
    })
}

/// Asks the app at the other end of `line`, and waits as long as the user takes.
pub(super) fn ask(
    line: &str,
    caller: Option<u64>,
    hint: &str,
    question: &str,
) -> io::Result<String> {
    let (port, code) = line.split_once(':').ok_or(io::ErrorKind::InvalidInput)?;
    let port = port.parse().map_err(io::Error::other)?;
    let app = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&app, ANSWERS_WITHIN)?;
    let caller = caller.map(|number| number.to_string()).unwrap_or_default();
    for text in [code, &caller, hint, question] {
        wire::send(&mut stream, text)?;
    }
    // A question refused has no answer: the line is cut.
    wire::receive(&mut stream)
}
