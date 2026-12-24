//! What is searched in the history, and the commits found, whatever finds them.

use std::collections::{HashMap, HashSet};

use fluxio_core::{Commit, CommitId, FileChange};
use fluxio_git::search::{Found, HistorySearch};

use super::format::day_of;
use super::snapshot::RepoSnapshot;

const MIN_HASH_PREFIX: usize = 4;

/// Where the text is searched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchMode {
    /// Message, author and SHA of the commits.
    #[default]
    Message,
    /// Texts the commits add or remove.
    Content,
    /// Files the commits change.
    File,
}

/// A calendar day, as (year, month, day).
pub type Day = (i64, i64, i64);

/// Conditions added to the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    pub author: Option<String>,
    pub since: Option<Day>,
    pub until: Option<Day>,
    /// File or folder the commits change; not used to search a file.
    pub path: String,
    /// Only the commits of the current branch.
    pub current_branch: bool,
}

impl Filters {
    fn accepts(&self, commit: &Commit, snapshot: &RepoSnapshot) -> bool {
        let day = day_of(commit.author.time);
        self.author
            .as_ref()
            .is_none_or(|a| *a == commit.author.name)
            && self.since.is_none_or(|since| day >= since)
            && self.until.is_none_or(|until| day <= until)
            && (!self.current_branch || snapshot.is_in_head(&commit.id))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub mode: SearchMode,
    pub text: String,
    /// Only for `SearchMode::Content`; case never counts elsewhere.
    pub ignore_case: bool,
    pub filters: Filters,
}

impl SearchQuery {
    /// The path the commits must change, if any.
    fn path(&self) -> Option<&str> {
        let path = match self.mode {
            SearchMode::File => &self.text,
            _ => &self.filters.path,
        };
        let path = path.trim();
        (!path.trim_matches('/').is_empty()).then_some(path)
    }

    /// The text searched in the changes, spaces included.
    fn content(&self) -> Option<&str> {
        (self.mode == SearchMode::Content && !self.text.trim().is_empty()).then_some(&self.text)
    }

    /// The text searched in the commits themselves, in lower case.
    fn message(&self) -> Option<String> {
        let text = self.text.trim().to_lowercase();
        (self.mode == SearchMode::Message && !text.is_empty()).then_some(text)
    }

    /// How many filters are set; the path of a file search is its text.
    pub fn filter_count(&self) -> usize {
        let filters = &self.filters;
        let path = self.mode != SearchMode::File && self.path().is_some();
        [
            filters.author.is_some(),
            filters.since.is_some(),
            filters.until.is_some(),
            path,
            filters.current_branch,
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
    }

    /// Nothing to look for: neither text nor filter.
    pub fn is_empty(&self) -> bool {
        let text = self.message().is_some() || self.content().is_some() || self.path().is_some();
        !text && self.filter_count() == 0
    }

    /// Whether git has to read the changes: such a search waits for the enter key.
    pub fn reads_changes(&self) -> bool {
        self.content().is_some() || self.path().is_some()
    }

    /// Whether git has to read the files themselves, which a partial clone lacks.
    pub fn reads_files(&self) -> bool {
        self.content().is_some()
    }

    fn changes(&self) -> Option<HistorySearch> {
        self.reads_changes().then(|| HistorySearch {
            text: self.content().map(str::to_owned),
            ignore_case: self.ignore_case,
            path: self.path().map(str::to_owned),
        })
    }

    /// Sorts the commits `searched` does not hold yet: found at once, or still to be read.
    pub fn plan(&self, snapshot: &RepoSnapshot, searched: &HashSet<&CommitId>) -> SearchPlan {
        let mut plan = SearchPlan {
            message: self.message(),
            changes: self.changes(),
            ..Default::default()
        };
        if self.is_empty() {
            return plan;
        }
        for commit in snapshot.all_commits() {
            if searched.contains(&commit.id) || !self.filters.accepts(commit, snapshot) {
                continue;
            }
            let written = plan
                .message
                .as_ref()
                .is_some_and(|text| is_written(commit, text));
            let known = plan.message.is_none() || written;
            match (known, &plan.changes) {
                (true, None) => plan.found.push(commit.id.clone()),
                (true, Some(_)) => {
                    plan.written.insert(commit.id.clone());
                    plan.to_read.push(commit.id.clone());
                }
                (false, _) => plan.to_read.push(commit.id.clone()),
            }
        }
        plan
    }
}

/// The work of a search: what is known at once, then what must be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchPlan {
    pub found: Vec<CommitId>,
    /// In the order of the graph.
    pub to_read: Vec<CommitId>,
    /// Commits to read whose title or author has the text already.
    pub written: HashSet<CommitId>,
    /// Text to find in the whole message of the other commits.
    pub message: Option<String>,
    pub changes: Option<HistorySearch>,
}

/// Whether the title, the author or the SHA has `lowercase`.
fn is_written(commit: &Commit, lowercase: &str) -> bool {
    let is_hash = lowercase.len() >= MIN_HASH_PREFIX
        && lowercase.chars().all(|c| c.is_ascii_hexdigit())
        && commit.id.as_str().starts_with(lowercase);
    is_hash
        || commit.summary.to_lowercase().contains(lowercase)
        || commit.author.name.to_lowercase().contains(lowercase)
        || commit.author.email.to_lowercase().contains(lowercase)
}

/// The commits found so far and the one shown; `current` indexes `matches`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchState {
    pub query: SearchQuery,
    /// Rows of the graph, in order.
    pub matches: Vec<usize>,
    pub current: Option<usize>,
    /// How many commits were found in hidden branches.
    pub hidden: usize,
    /// Files that match, by commit; none when the commit itself does.
    found: HashMap<CommitId, Vec<String>>,
}

impl SearchState {
    pub fn new(query: SearchQuery) -> Self {
        Self {
            query,
            ..Default::default()
        }
    }

    /// Whether something was searched: the other commits are then dimmed.
    pub fn is_active(&self) -> bool {
        !self.query.is_empty()
    }

    /// How many commits were found, in hidden branches too.
    pub fn total(&self) -> usize {
        self.matches.len() + self.hidden
    }

    /// Files of the commit that match.
    pub fn files_of(&self, id: &CommitId) -> &[String] {
        self.found.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn is_match(&self, row: usize) -> bool {
        self.matches.binary_search(&row).is_ok()
    }

    /// Adds commits; returns whether the first one has just come.
    pub fn add(&mut self, found: impl IntoIterator<Item = Found>, snapshot: &RepoSnapshot) -> bool {
        let before = self.current;
        self.found
            .extend(found.into_iter().map(|found| (found.commit, found.files)));
        self.place(snapshot);
        before.is_none() && self.current.is_some()
    }

    /// Finds the commits again in a graph that changed; the current one stays current.
    pub fn place(&mut self, snapshot: &RepoSnapshot) {
        let current = self.current_row();
        let shown = |row: &usize| {
            let commit = snapshot.commits.get(*row);
            commit.is_some_and(|commit| self.found.contains_key(&commit.id))
        };
        self.matches = (0..snapshot.commits.len()).filter(shown).collect();
        let all = snapshot.all_commits().iter();
        let known = match snapshot.all_commits().len() == snapshot.commits.len() {
            true => self.matches.len(),
            false => all.filter(|c| self.found.contains_key(&c.id)).count(),
        };
        self.hidden = known.saturating_sub(self.matches.len());
        let kept = current.and_then(|row| self.matches.binary_search(&row).ok());
        self.current = kept.or((!self.matches.is_empty()).then_some(0));
    }

    /// Like `place`, when the rows themselves moved: `current` is the commit shown until then.
    pub fn place_again(&mut self, snapshot: &RepoSnapshot, current: Option<&CommitId>) {
        self.current = None;
        self.place(snapshot);
        let row = current.and_then(|id| snapshot.row_of(id));
        if let Some(index) = row.and_then(|row| self.matches.binary_search(&row).ok()) {
            self.current = Some(index);
        }
    }

    pub fn next(&mut self) {
        if let Some(current) = self.current {
            self.current = Some((current + 1) % self.matches.len());
        }
    }

    pub fn previous(&mut self) {
        if let Some(current) = self.current {
            self.current = Some((current + self.matches.len() - 1) % self.matches.len());
        }
    }

    pub fn current_row(&self) -> Option<usize> {
        self.current.and_then(|i| self.matches.get(i).copied())
    }
}

/// Order that puts the files found before the others.
pub fn found_first(changes: &[FileChange], found: &[String]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..changes.len()).collect();
    if !found.is_empty() {
        order.sort_by_key(|&i| !is_found(&changes[i], found));
    }
    order
}

/// Whether a file, or its former name, is among the files found.
pub fn is_found(change: &FileChange, found: &[String]) -> bool {
    found
        .iter()
        .any(|path| *path == change.path || Some(path) == change.old_path.as_ref())
}

/// Names of the authors, the most active first.
pub fn authors(commits: &[Commit]) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for commit in commits {
        *counts.entry(&commit.author.name).or_default() += 1;
    }
    let mut names: Vec<(&str, usize)> = counts.into_iter().collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    names.into_iter().map(|(name, _)| name.to_owned()).collect()
}

/// Reads a day typed as `2026-12-24`, or `24/12/2026` when `day_first`; a year or a month alone
/// stands for its first day, or its last one with `end`.
pub fn parse_day(text: &str, day_first: bool, end: bool) -> Option<Day> {
    let text = text.trim();
    let number = |part: &str| {
        let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse::<i64>().ok()).flatten()
    };
    let parts =
        |separator: char| -> Option<Vec<i64>> { text.split(separator).map(number).collect() };
    let parts = match text.contains('/') {
        true if day_first => parts('/')?.into_iter().rev().collect(),
        true => return None,
        false => parts('-')?,
    };
    let (year, month, day) = match parts[..] {
        [year] => (year, None, None),
        [year, month] => (year, Some(month), None),
        [year, month, day] => (year, Some(month), Some(day)),
        _ => return None,
    };
    let month = month.unwrap_or(if end { 12 } else { 1 });
    let last = last_day(year, month)?;
    let day = day.unwrap_or(if end { last } else { 1 });
    ((1000..=9999).contains(&year) && (1..=last).contains(&day)).then_some((year, month, day))
}

fn last_day(year: i64, month: i64) -> Option<i64> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 => Some(if leap { 29 } else { 28 }),
        4 | 6 | 9 | 11 => Some(30),
        1..=12 => Some(31),
        _ => None,
    }
}

/// Byte ranges of `text` in `line`, in order and apart from each other.
pub fn find_ranges(line: &str, text: &str, ignore_case: bool) -> Vec<std::ops::Range<usize>> {
    if text.is_empty() {
        return Vec::new();
    }
    if !ignore_case {
        let found = line.match_indices(text);
        return found.map(|(at, text)| at..at + text.len()).collect();
    }
    let wanted: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    // A letter may become several ones in lower case: each keeps the place of the first.
    let letters: Vec<(char, std::ops::Range<usize>)> = line
        .char_indices()
        .flat_map(|(at, c)| {
            c.to_lowercase()
                .map(move |low| (low, at..at + c.len_utf8()))
        })
        .collect();
    let mut ranges = Vec::new();
    let mut at = 0;
    while at + wanted.len() <= letters.len() {
        let window = &letters[at..at + wanted.len()];
        if window.iter().map(|(c, _)| c).eq(wanted.iter()) {
            ranges.push(window[0].1.start..window[wanted.len() - 1].1.end);
            at += wanted.len();
        } else {
            at += 1;
        }
    }
    ranges
}
