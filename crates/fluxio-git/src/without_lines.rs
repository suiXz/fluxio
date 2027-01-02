//! Takes lines of a diff out of a file, on its own bytes: its line endings stay as they are.

use fluxio_core::{DiffLine, Hunk, LineEnding, LineKind};

/// The file without the `selected` changes: added lines go away, removed ones come back.
///
/// `text` is the file as git reads it, which the hunks are about. `None` when `raw` is more than
/// that with other line endings, or when a last line without newline would end up in the middle.
pub(crate) fn without_lines(
    raw: &[u8],
    text: &str,
    hunks: &[Hunk],
    selected: &[&DiffLine],
) -> Option<Vec<u8>> {
    let (raw, converted) = pair_lines(raw, text)?;
    let mut result: Vec<Vec<u8>> = Vec::new();
    let mut next = 0;
    for hunk in hunks {
        let start = hunk.new_start as usize - usize::from(hunk.new_lines > 0);
        result.extend(raw.get(next..start)?.iter().map(|line| line.to_vec()));
        next = start;
        for line in &hunk.lines {
            let taken = selected.contains(&line);
            if line.kind == LineKind::Removed {
                if taken {
                    result.push(back(line, converted));
                }
                continue;
            }
            if line.kind == LineKind::Context || !taken {
                result.push(raw.get(next)?.to_vec());
            }
            next += 1;
        }
    }
    result.extend(raw.get(next..)?.iter().map(|line| line.to_vec()));
    result.pop_if(|line| line.is_empty());
    is_whole(&result).then(|| result.concat())
}

/// The lines of `raw`, and whether git reads its CRLF endings as LF ones; `None` when `raw` is more
/// than `text` with other line endings.
pub(crate) fn pair_lines<'r>(raw: &'r [u8], text: &str) -> Option<(Vec<&'r [u8]>, bool)> {
    let raw: Vec<&[u8]> = raw.split_inclusive(|byte| *byte == b'\n').collect();
    let text: Vec<&[u8]> = text.as_bytes().split_inclusive(|b| *b == b'\n').collect();
    let same = |(raw, text): (&&[u8], &&[u8])| bare(raw) == bare(text);
    if raw.len() != text.len() || !raw.iter().zip(&text).all(same) {
        return None;
    }
    // The user asked git for these endings on disk: lines that come back have them too.
    let converted = raw.iter().zip(&text).any(|(raw, text)| {
        raw.ends_with(b"\r\n") && !text.ends_with(b"\r\n") && text.ends_with(b"\n")
    });
    Some((raw, converted))
}

/// A line as git reads it, with the ending it has on disk.
pub(crate) fn on_disk(line: &str, converted: bool) -> Vec<u8> {
    match line.strip_suffix('\n') {
        Some(text) if converted && !text.ends_with('\r') => format!("{text}\r\n").into_bytes(),
        _ => line.as_bytes().to_vec(),
    }
}

/// Whether only the last of these lines may lack its newline.
pub(crate) fn is_whole(lines: &[Vec<u8>]) -> bool {
    let others = lines.split_last().map_or(&[][..], |(_, others)| others);
    others.iter().all(|line| line.ends_with(b"\n"))
}

/// A line without its ending.
fn bare(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// The bytes of a removed line that comes back.
fn back(line: &DiffLine, converted: bool) -> Vec<u8> {
    let ending = match line.ending {
        LineEnding::Lf if converted => "\r\n",
        LineEnding::Lf => "\n",
        LineEnding::CrLf => "\r\n",
        LineEnding::None => "",
    };
    [line.content.as_bytes(), ending.as_bytes()].concat()
}
