//! What a client asks a test server.

use std::io::{BufRead, BufReader, Read, Result};
use std::net::TcpStream;

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    /// The path, with what follows `?`.
    pub target: String,
    /// The `Authorization` header, empty without one.
    pub login: String,
    pub body: Vec<u8>,
}

impl Request {
    pub(crate) fn read(stream: &TcpStream) -> Result<Self> {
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
        let mut words = first.split(' ').map(str::to_owned);
        Ok(Self {
            method: words.next().unwrap_or_default(),
            target: words.next().unwrap_or_default(),
            login,
            body,
        })
    }
}
