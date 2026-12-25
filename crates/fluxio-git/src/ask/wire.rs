//! How the two ends of a line write to each other: a text comes after its length.

use std::io::{self, Read, Write};

/// No question is longer.
const MAX: u32 = 64 * 1024;

pub(super) fn send(to: &mut impl Write, text: &str) -> io::Result<()> {
    let length = u32::try_from(text.len()).map_err(io::Error::other)?;
    // Whole at once: the other end may wait for the text.
    to.write_all(&[&length.to_be_bytes()[..], text.as_bytes()].concat())
}

pub(super) fn receive(from: &mut impl Read) -> io::Result<String> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length);
    if length > MAX {
        return Err(io::Error::other("too long"));
    }
    let mut text = vec![0; length as usize];
    from.read_exact(&mut text)?;
    String::from_utf8(text).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_come_as_they_were_sent() {
        let mut line = Vec::new();
        for text in ["code", "", "é\nb"] {
            send(&mut line, text).unwrap();
        }
        let mut line = line.as_slice();
        let mut next = || receive(&mut line).unwrap();
        assert_eq!([next(), next(), next()], ["code", "", "é\nb"]);
        assert!(receive(&mut line).is_err());
    }

    #[test]
    fn a_length_is_never_trusted() {
        let mut line = &u32::MAX.to_be_bytes()[..];
        assert!(receive(&mut line).is_err());
    }
}
