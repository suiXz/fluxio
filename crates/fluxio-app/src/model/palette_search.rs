//! Search of the command palette: which lines fit what is typed, and in which order.

use std::ops::Range;

/// Lines of a group before "N more".
pub const SHOWN: usize = 5;
/// Lines kept for a group once unfolded; the rest is only counted.
const KEPT: usize = 200;

/// How well a line fits, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// Start of the name, after the last `/`, or of the path when folders are typed too.
    Start,
    /// Start of a word.
    Word,
    Inside,
    /// Only the letters, in order.
    Scattered,
}

/// Lowercase text without accents, with the place of each byte in the original.
struct Plain {
    text: String,
    /// `None` when every byte is at the same place in both.
    places: Option<Vec<usize>>,
    /// Start of the name in `text`, after the last `/`.
    name: usize,
}

impl Plain {
    fn new(original: &str) -> Self {
        let (text, places) = if original.is_ascii() {
            (original.to_ascii_lowercase(), None)
        } else {
            let (mut text, mut places) = (String::new(), Vec::new());
            for (place, letter) in original.char_indices() {
                fold(letter, &mut text);
                places.resize(text.len(), place);
            }
            (text, Some(places))
        };
        let name = text.rfind('/').map_or(0, |slash| slash + 1);
        Self { text, places, name }
    }

    fn rank_at(&self, at: usize, word: &str) -> Rank {
        let before = self.text[..at].chars().next_back();
        match before {
            _ if at == self.name || (at == 0 && word.contains('/')) => Rank::Start,
            Some(letter) if letter.is_alphanumeric() => Rank::Inside,
            _ => Rank::Word,
        }
    }

    /// Best place of a word, the first one when several are equal.
    fn find_word(&self, word: &str) -> Option<(Rank, usize)> {
        let places = self.text.match_indices(word);
        places.map(|(at, _)| (self.rank_at(at, word), at)).min()
    }

    /// Bytes of the letters in order, looked for in the name first.
    fn find_letters(&self, letters: &str) -> Option<Vec<Range<usize>>> {
        let from = |start: usize| {
            let mut at = start;
            let mut found = Vec::new();
            for letter in letters.chars() {
                let place = at + self.text[at..].find(letter)?;
                at = place + letter.len_utf8();
                found.push(place..at);
            }
            Some(found)
        };
        from(self.name).or_else(|| from(0))
    }

    /// The same bytes in `original`, whole letters only, joined when they touch.
    fn in_original(&self, mut found: Vec<Range<usize>>, original: &str) -> Vec<Range<usize>> {
        found.sort_by_key(|range| range.start);
        let place = |at: usize| match &self.places {
            Some(places) => places.get(at).copied().unwrap_or(original.len()),
            None => at,
        };
        let mut joined: Vec<Range<usize>> = Vec::new();
        for range in found {
            let range = place(range.start)..place(range.end);
            match joined.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => joined.push(range),
            }
        }
        joined
    }
}

/// Adds a letter in lowercase, without its accent.
fn fold(letter: char, text: &mut String) {
    for lower in letter.to_lowercase() {
        match lower {
            // Accents written as letters of their own, as macOS does in file names.
            '\u{300}'..='\u{36f}' => {}
            'à'..='å' | 'ā' | 'ă' | 'ą' => text.push('a'),
            'ç' | 'ć' | 'č' => text.push('c'),
            'ď' | 'đ' => text.push('d'),
            'è'..='ë' | 'ē' | 'ę' | 'ě' => text.push('e'),
            'ğ' => text.push('g'),
            'ì'..='ï' | 'ī' | 'ı' => text.push('i'),
            'ł' => text.push('l'),
            'ñ' | 'ń' | 'ň' => text.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => text.push('o'),
            'ř' => text.push('r'),
            'ś' | 'š' | 'ş' => text.push('s'),
            'ť' => text.push('t'),
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => text.push('u'),
            'ý' | 'ÿ' => text.push('y'),
            'ź' | 'ż' | 'ž' => text.push('z'),
            'æ' => text.push_str("ae"),
            'œ' => text.push_str("oe"),
            _ => text.push(lower),
        }
    }
}

/// A line that can be searched.
pub struct Target {
    label: String,
    plain: Plain,
    /// Another name it answers to, never shown.
    other: Option<Plain>,
    disabled: bool,
}

impl Target {
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        let plain = Plain::new(&label);
        Self {
            label,
            plain,
            other: None,
            disabled: false,
        }
    }

    pub fn or(mut self, other: &str) -> Self {
        self.other = Some(Plain::new(other));
        self
    }

    /// A sentence rather than a path: a `/` in it starts no name.
    pub fn sentence(mut self) -> Self {
        self.plain.name = 0;
        if let Some(other) = &mut self.other {
            other.name = 0;
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

/// What is typed, ready to be looked for.
struct Query {
    words: Vec<String>,
    letters: String,
}

impl Query {
    fn new(typed: &str) -> Self {
        let words = Plain::new(typed).text;
        let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
        let letters = words.concat();
        Self { words, letters }
    }

    /// The rank of the word that fits the least, when they all fit.
    fn words_in(&self, plain: &Plain) -> Option<Rank> {
        let ranks = self.words.iter().map(|w| Some(plain.find_word(w)?.0));
        ranks.reduce(|a, b| Some(a?.max(b?))).flatten()
    }

    fn letters_in(&self, plain: &Plain) -> bool {
        let mut left = plain.text.chars();
        self.letters.chars().all(|letter| left.any(|l| l == letter))
    }

    fn marks(&self, target: &Target, rank: Rank) -> Vec<Range<usize>> {
        let plain = &target.plain;
        let found = match rank {
            Rank::Scattered => plain.find_letters(&self.letters),
            _ => {
                let place = |w: &String| plain.find_word(w).map(|(_, at)| at..at + w.len());
                self.words.iter().map(place).collect()
            }
        };
        plain.in_original(found.unwrap_or_default(), &target.label)
    }
}

/// A line that fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its place in the lines searched.
    pub index: usize,
    pub rank: Rank,
    pub disabled: bool,
    /// Bytes of its label to mark.
    pub letters: Vec<Range<usize>>,
}

/// The lines of a group that fit, best first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub found: Vec<Found>,
    /// With the ones not kept in `found`.
    pub total: usize,
}

/// Lines with every word typed, or else with its letters in order; all of them when nothing is.
pub fn search(targets: &[Target], typed: &str) -> Results {
    let query = Query::new(typed);
    if query.words.is_empty() {
        let all = targets.iter().enumerate().map(|(index, target)| Found {
            index,
            rank: Rank::Start,
            disabled: target.disabled,
            letters: Vec::new(),
        });
        return Results {
            found: all.collect(),
            total: targets.len(),
        };
    }
    let by_words = |target: &Target| {
        let other = target.other.as_ref().and_then(|o| query.words_in(o));
        query.words_in(&target.plain).into_iter().chain(other).min()
    };
    let by_letters = |target: &Target| query.letters_in(&target.plain).then_some(Rank::Scattered);
    let mut found = rank(targets, by_words);
    if found.is_empty() {
        found = rank(targets, by_letters);
    }
    let total = found.len();
    let key = |&(index, rank): &(usize, Rank)| {
        let target = &targets[index];
        (target.disabled, rank, target.label.len(), index)
    };
    if found.len() > KEPT {
        found.select_nth_unstable_by_key(KEPT, key);
        found.truncate(KEPT);
    }
    found.sort_unstable_by_key(key);
    let found = found.into_iter().map(|(index, rank)| Found {
        index,
        rank,
        disabled: targets[index].disabled,
        letters: query.marks(&targets[index], rank),
    });
    Results {
        found: found.collect(),
        total,
    }
}

fn rank(targets: &[Target], fits: impl Fn(&Target) -> Option<Rank>) -> Vec<(usize, Rank)> {
    let ranked = targets.iter().enumerate();
    ranked.filter_map(|(i, t)| Some((i, fits(t)?))).collect()
}

/// Order of the groups to show, the best line first; empty ones are left out.
pub fn arrange(groups: &[Results]) -> Vec<usize> {
    let exact = |results: &Results| {
        results
            .found
            .first()
            .is_some_and(|f| f.rank != Rank::Scattered)
    };
    let any_exact = groups.iter().any(exact);
    let mut order: Vec<usize> = (0..groups.len())
        .filter(|&i| !groups[i].found.is_empty() && (!any_exact || exact(&groups[i])))
        .collect();
    // Stable: equal groups keep the order they came in.
    order.sort_by_key(|&i| groups[i].found.first().map(|f| (f.disabled, f.rank)));
    order
}

/// Lines of a group to show, then how many are left for its last line.
pub fn shown(total: usize, unfolded: bool) -> (usize, usize) {
    match unfolded {
        true => (total, 0),
        false => (total.min(SHOWN), total.saturating_sub(SHOWN)),
    }
}
