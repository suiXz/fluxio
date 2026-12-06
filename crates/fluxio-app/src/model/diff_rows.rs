//! Rows of a side-by-side diff and the words that changed between two lines.

use std::ops::Range;

use fluxio_core::{DiffLine, LineKind};

/// Lines with more words than this are not compared word by word.
const MAX_TOKENS: usize = 300;

/// Byte ranges of the changed words on the old line and on the new line.
pub type ChangedWords = (Vec<Range<usize>>, Vec<Range<usize>>);

/// Side-by-side rows of a hunk: the old and the new line index shown on each row.
pub fn pair_lines(lines: &[DiffLine]) -> Vec<(Option<usize>, Option<usize>)> {
    let mut rows = Vec::new();
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    for (i, line) in lines.iter().enumerate() {
        match line.kind {
            LineKind::Removed => removed.push(i),
            LineKind::Added => added.push(i),
            LineKind::Context => {
                flush_block(&mut rows, &mut removed, &mut added);
                rows.push((Some(i), Some(i)));
            }
        }
    }
    flush_block(&mut rows, &mut removed, &mut added);
    rows
}

fn flush_block(
    rows: &mut Vec<(Option<usize>, Option<usize>)>,
    removed: &mut Vec<usize>,
    added: &mut Vec<usize>,
) {
    for k in 0..removed.len().max(added.len()) {
        rows.push((removed.get(k).copied(), added.get(k).copied()));
    }
    removed.clear();
    added.clear();
}

/// Words that differ between a removed line and the added line facing it.
pub fn changed_words(old: &str, new: &str) -> ChangedWords {
    let (a, b) = (words(old), words(new));
    if a.len() > MAX_TOKENS || b.len() > MAX_TOKENS {
        return (Vec::new(), Vec::new());
    }
    let pairs = common_tokens(old, &a, new, &b);
    let shares_a_word = pairs
        .iter()
        .any(|&(i, _)| !old[a[i].clone()].trim().is_empty());
    if !shares_a_word {
        return (Vec::new(), Vec::new());
    }
    let (mut old_ranges, mut new_ranges) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    for (ki, kj) in pairs.into_iter().chain([(a.len(), b.len())]) {
        let (gap_a, gap_b) = (&a[i..ki], &b[j..kj]);
        if let ([one_a], [one_b]) = (gap_a, gap_b) {
            let (ra, rb) = trim_common(old, one_a.clone(), new, one_b.clone());
            push_merged(&mut old_ranges, ra);
            push_merged(&mut new_ranges, rb);
        } else {
            if let (Some(first), Some(last)) = (gap_a.first(), gap_a.last()) {
                push_merged(&mut old_ranges, first.start..last.end);
            }
            if let (Some(first), Some(last)) = (gap_b.first(), gap_b.last()) {
                push_merged(&mut new_ranges, first.start..last.end);
            }
        }
        (i, j) = (ki + 1, kj + 1);
    }
    (old_ranges, new_ranges)
}

/// Whitespace runs and the words between them, as `git diff --word-diff` splits a line.
fn words(text: &str) -> Vec<Range<usize>> {
    split(text, |a, b| a.is_whitespace() == b.is_whitespace())
}

/// Identifiers, and every other character on its own.
fn fine_tokens(text: &str) -> Vec<Range<usize>> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    split(text, |a, b| is_word(a) && is_word(b))
}

fn split(text: &str, same_token: impl Fn(char, char) -> bool) -> Vec<Range<usize>> {
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut previous: Option<char> = None;
    for (at, c) in text.char_indices() {
        match (previous, tokens.last_mut()) {
            (Some(p), Some(last)) if same_token(p, c) => last.end = at + c.len_utf8(),
            _ => tokens.push(at..at + c.len_utf8()),
        }
        previous = Some(c);
    }
    tokens
}

/// Indices of the tokens kept by a longest common subsequence, in order.
fn common_tokens(
    old: &str,
    a: &[Range<usize>],
    new: &str,
    b: &[Range<usize>],
) -> Vec<(usize, usize)> {
    let width = b.len() + 1;
    let mut lengths = vec![0u16; (a.len() + 1) * width];
    let same = |i: usize, j: usize| old[a[i].clone()] == new[b[j].clone()];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lengths[i * width + j] = if same(i, j) {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if same(i, j) {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// One word replaced by another: only the middle part that differs is marked.
fn trim_common(
    old: &str,
    ra: Range<usize>,
    new: &str,
    rb: Range<usize>,
) -> (Range<usize>, Range<usize>) {
    let (fa, fb) = (fine_tokens(&old[ra.clone()]), fine_tokens(&new[rb.clone()]));
    let same = |x: &Range<usize>, y: &Range<usize>| {
        old[ra.start + x.start..ra.start + x.end] == new[rb.start + y.start..rb.start + y.end]
    };
    let prefix = fa.iter().zip(&fb).take_while(|(x, y)| same(x, y)).count();
    let rest = fa.len().min(fb.len()) - prefix;
    let suffix = fa
        .iter()
        .rev()
        .zip(fb.iter().rev())
        .take(rest)
        .take_while(|(x, y)| same(x, y))
        .count();
    let middle = |base: usize, tokens: &[Range<usize>]| {
        let start = tokens
            .get(prefix)
            .map_or(tokens.last().map_or(0, |t| t.end), |t| t.start);
        let end = tokens[..tokens.len() - suffix]
            .last()
            .map_or(start, |t| t.end)
            .max(start);
        base + start..base + end
    };
    (middle(ra.start, &fa), middle(rb.start, &fb))
}

fn push_merged(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    match ranges.last_mut() {
        Some(last) if last.end == range.start => last.end = range.end,
        _ => ranges.push(range),
    }
}
