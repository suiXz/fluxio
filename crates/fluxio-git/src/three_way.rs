//! Splits a file in conflict into blocks, as git merges it, keeping where each block is in all three
//! versions.

use std::ops::Range;

use fluxio_core::{Chunk, ChunkKind, ThreeWay};
use gix::diff::blob::InternedInput;

use crate::diff::line_diff;

/// What one side changed: lines of the base, and the lines that replace them.
struct Change {
    base: Range<usize>,
    side: Range<usize>,
}

impl Change {
    /// How many lines the side has more than the base here.
    fn growth(&self) -> isize {
        self.side.len() as isize - self.base.len() as isize
    }
}

fn changes(base: &str, side: &str) -> Vec<Change> {
    let input = InternedInput::new(base, side);
    let diff = line_diff(&input);
    let range = |r: Range<u32>| r.start as usize..r.end as usize;
    diff.hunks()
        .map(|hunk| Change {
            base: range(hunk.before),
            side: range(hunk.after),
        })
        .collect()
}

fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_owned).collect()
}

pub fn three_way(base: &str, ours: &str, theirs: &str) -> ThreeWay {
    let (ours_changes, theirs_changes) = (changes(base, ours), changes(base, theirs));
    let mut three = ThreeWay {
        base: lines(base),
        ours: lines(ours),
        theirs: lines(theirs),
        chunks: Vec::new(),
    };
    let (mut o, mut t) = (0, 0);
    // Where the next chunk starts, in each version.
    let (mut at_base, mut at_ours, mut at_theirs) = (0usize, 0usize, 0usize);
    loop {
        let next_o = ours_changes.get(o).map(|c| c.base.start);
        let next_t = theirs_changes.get(t).map(|c| c.base.start);
        let Some(start) = next_o.into_iter().chain(next_t).min() else {
            break;
        };
        if start > at_base {
            let same = start - at_base;
            three.chunks.push(Chunk {
                kind: ChunkKind::Same,
                base: at_base..start,
                ours: at_ours..at_ours + same,
                theirs: at_theirs..at_theirs + same,
            });
            (at_base, at_ours, at_theirs) = (start, at_ours + same, at_theirs + same);
        }
        // Changes that overlap or touch make one block.
        let (mut end, mut grow_o, mut grow_t) = (start, 0isize, 0isize);
        let (first_o, first_t) = (o, t);
        loop {
            if let Some(c) = ours_changes.get(o).filter(|c| c.base.start <= end) {
                end = end.max(c.base.end);
                grow_o += c.growth();
                o += 1;
            } else if let Some(c) = theirs_changes.get(t).filter(|c| c.base.start <= end) {
                end = end.max(c.base.end);
                grow_t += c.growth();
                t += 1;
            } else {
                break;
            }
        }
        let span = (end - at_base) as isize;
        let ours_end = at_ours + (span + grow_o) as usize;
        let theirs_end = at_theirs + (span + grow_t) as usize;
        let (by_ours, by_theirs) = (o > first_o, t > first_t);
        let kind = match (by_ours, by_theirs) {
            (true, false) => ChunkKind::Ours,
            (false, true) => ChunkKind::Theirs,
            _ if three.ours[at_ours..ours_end] == three.theirs[at_theirs..theirs_end] => {
                ChunkKind::Both
            }
            _ => ChunkKind::Conflict,
        };
        let chunk = Chunk {
            kind,
            base: at_base..end,
            ours: at_ours..ours_end,
            theirs: at_theirs..theirs_end,
        };
        match kind {
            ChunkKind::Conflict => push_trimmed(&mut three, chunk),
            _ => three.chunks.push(chunk),
        }
        (at_base, at_ours, at_theirs) = (end, ours_end, theirs_end);
    }
    if at_base < three.base.len() {
        let same = three.base.len() - at_base;
        three.chunks.push(Chunk {
            kind: ChunkKind::Same,
            base: at_base..three.base.len(),
            ours: at_ours..at_ours + same,
            theirs: at_theirs..at_theirs + same,
        });
    }
    three
}

/// Pushes a conflict without the lines both sides share at its start and end, as git does.
fn push_trimmed(three: &mut ThreeWay, chunk: Chunk) {
    let (ours, theirs) = (chunk.ours.clone(), chunk.theirs.clone());
    let same = |a: usize, b: usize| three.ours[a] == three.theirs[b];
    let shorter = ours.len().min(theirs.len());
    let head = (0..shorter)
        .take_while(|&i| same(ours.start + i, theirs.start + i))
        .count();
    let tail = (0..shorter - head)
        .take_while(|&i| same(ours.end - 1 - i, theirs.end - 1 - i))
        .count();
    let both = |base: usize, ours: Range<usize>, theirs: Range<usize>| Chunk {
        kind: ChunkKind::Both,
        base: base..base,
        ours,
        theirs,
    };
    if head > 0 {
        let start = chunk.base.start;
        three.chunks.push(both(
            start,
            ours.start..ours.start + head,
            theirs.start..theirs.start + head,
        ));
    }
    three.chunks.push(Chunk {
        kind: ChunkKind::Conflict,
        base: chunk.base.clone(),
        ours: ours.start + head..ours.end - tail,
        theirs: theirs.start + head..theirs.end - tail,
    });
    if tail > 0 {
        let end = chunk.base.end;
        three.chunks.push(both(
            end,
            ours.end - tail..ours.end,
            theirs.end - tail..theirs.end,
        ));
    }
}
