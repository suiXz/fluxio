//! A conflict merged word by word, when the two sides change different words of the original.

use std::collections::HashSet;
use std::ops::Range;

/// Two conflicts merged as words can be wrong as code: the added words are shown to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordMerge {
    pub text: String,
    /// The bytes of `text` that come from a side and not from the original.
    pub added: Vec<Range<usize>>,
}

/// Past this many pairs of words to compare, a conflict is not a simple one.
const MOST_PAIRS: usize = 500_000;

/// The words of the original from `base` on, replaced by those of a side.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    base: Range<usize>,
    side: Range<usize>,
}

/// Both changes together; none when they meet, touch, or may say the same thing twice.
pub fn merge_words(base: &str, left: &str, right: &str) -> Option<WordMerge> {
    if base.trim().is_empty() {
        return None;
    }
    let [base, left, right] = [base, left, right].map(words);
    let (by_left, mut by_right) = (changes(&base, &left)?, changes(&base, &right)?);
    // The same change on both sides is made once.
    by_right.retain(|change| {
        !by_left.iter().any(|other| {
            other.base == change.base && left[other.side.clone()] == right[change.side.clone()]
        })
    });
    let from_left = added_names(&left, &by_left);
    if !from_left.is_disjoint(&added_names(&right, &by_right)) {
        return None;
    }
    let lefts = by_left.iter().map(|change| (change, &left));
    let rights = by_right.iter().map(|change| (change, &right));
    let mut all: Vec<_> = lefts.chain(rights).collect();
    all.sort_by_key(|(change, _)| (change.base.start, change.base.end));
    let mut merge = WordMerge {
        text: String::new(),
        added: Vec::new(),
    };
    let mut at = 0;
    for (index, (change, side)) in all.into_iter().enumerate() {
        // Within a side, a word always stays between two changes: only the other side can touch.
        if index > 0 && change.base.start <= at {
            return None;
        }
        merge.text.push_str(&base[at..change.base.start].concat());
        let start = merge.text.len();
        merge.text.push_str(&side[change.side.clone()].concat());
        if merge.text.len() > start {
            merge.added.push(start..merge.text.len());
        }
        at = change.base.end;
    }
    merge.text.push_str(&base[at..].concat());
    Some(merge)
}

/// The bytes of a side that are not in the original; none when there is too much to compare.
pub fn changed_words(base: &str, side: &str) -> Vec<Range<usize>> {
    let (base, side) = (words(base), words(side));
    let changes = changes(&base, &side).unwrap_or_default();
    let length = |words: &[&str]| words.iter().map(|word| word.len()).sum::<usize>();
    let ranges = changes.iter().map(|change| {
        let start = length(&side[..change.side.start]);
        start..start + length(&side[change.side.clone()])
    });
    ranges.filter(|range| !range.is_empty()).collect()
}

/// Words, numbers with their dots, blanks, and every other character on its own.
fn words(text: &str) -> Vec<&str> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut words = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = match first {
            // A version is one word: 24.0 and 24.1 never make a third one.
            c if c.is_ascii_digit() => rest.find(|c| !is_word(c) && c != '.'),
            c if is_word(c) => rest.find(|c| !is_word(c)),
            c if c.is_whitespace() => rest.find(|c: char| !c.is_whitespace()),
            c => Some(c.len_utf8()),
        };
        let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
        words.push(word);
        rest = after;
    }
    words
}

/// The names a side adds, whatever their place: the same one on both sides would come twice.
fn added_names<'a>(side: &[&'a str], changes: &[Change]) -> HashSet<&'a str> {
    let added = changes.iter().flat_map(|c| &side[c.side.clone()]);
    let is_name = |word: &&str| {
        let mut chars = word.chars();
        chars
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
            && chars.next().is_some()
    };
    added.copied().filter(is_name).collect()
}

/// What turns the original into a side, in order; none when there is too much to compare.
fn changes(base: &[&str], side: &[&str]) -> Option<Vec<Change>> {
    let head = base.iter().zip(side).take_while(|(a, b)| a == b).count();
    let ends = base[head..].iter().rev().zip(side[head..].iter().rev());
    let tail = ends.take_while(|(a, b)| a == b).count();
    let (base_end, side_end) = (base.len() - tail, side.len() - tail);
    if (base_end - head).checked_mul(side_end - head)? > MOST_PAIRS {
        return None;
    }
    let mut changes = Vec::new();
    // Around the longest run of words in common, each part is compared on its own.
    let mut parts = vec![(head..base_end, head..side_end)];
    while let Some((old, new)) = parts.pop() {
        if old.is_empty() && new.is_empty() {
            continue;
        }
        match longest_run(&base[old.clone()], &side[new.clone()]) {
            None => changes.push(Change {
                base: old,
                side: new,
            }),
            Some((i, j, length)) => {
                let (i, j) = (old.start + i, new.start + j);
                parts.push((i + length..old.end, j + length..new.end));
                parts.push((old.start..i, new.start..j));
            }
        }
    }
    Some(changes)
}

/// Where the longest run of words both have starts in each, and its length; the first of equals.
fn longest_run(old: &[&str], new: &[&str]) -> Option<(usize, usize, usize)> {
    let mut longest = (0, 0, 0);
    let mut above = vec![0; new.len() + 1];
    for (i, word) in old.iter().enumerate() {
        let mut row = vec![0; new.len() + 1];
        for (j, _) in new.iter().enumerate().filter(|(_, other)| *other == word) {
            let length = above[j] + 1;
            row[j + 1] = length;
            if length > longest.2 {
                longest = (i + 1 - length, j + 1 - length, length);
            }
        }
        above = row;
    }
    (longest.2 > 0).then_some(longest)
}
