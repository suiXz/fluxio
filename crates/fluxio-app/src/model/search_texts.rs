//! What the commits say, packed to be searched: kept only while the search is open.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use fluxio_core::{Commit, CommitId, History, Signature};

use super::commits::Commits;
use super::format::day_of;
use super::search::Day;

/// Commits read together.
const CHUNK: usize = 1_000;
/// Threads that read, at most.
const THREADS: usize = 8;

/// The title, the author and the day of every commit of a history.
#[derive(Default)]
pub struct SearchTexts {
    history: Arc<History>,
    /// Name and email, each pair once.
    authors: Vec<(String, String)>,
    /// The titles, one after the other.
    titles: String,
    lines: Vec<Line>,
}

#[derive(Clone, Copy)]
struct Line {
    author: u32,
    /// Where the title ends; it starts at the end of the one before.
    end: u32,
    day: u32,
}

/// A day as one number that keeps the order.
fn packed((year, month, day): Day) -> u32 {
    let day = year.clamp(0, 99_999) * 10_000 + month * 100 + day;
    day as u32
}

/// Adds the authors of commits, each once.
#[derive(Default)]
struct Writer {
    texts: SearchTexts,
    numbers: HashMap<(String, String), u32>,
}

impl Writer {
    fn add(&mut self, name: &str, email: &str, title: &str, day: u32) {
        let texts = &mut self.texts;
        let author = (name.to_owned(), email.to_owned());
        let author = *self.numbers.entry(author).or_insert_with_key(|author| {
            texts.authors.push(author.clone());
            texts.authors.len() as u32 - 1
        });
        texts.titles.push_str(title);
        texts.lines.push(Line {
            author,
            end: texts.titles.len() as u32,
            day,
        });
    }

    fn add_commit(&mut self, commit: &Commit) {
        let Signature { name, email, time } = &commit.author;
        self.add(name, email, &commit.summary, packed(day_of(*time)));
    }

    fn add_line(&mut self, from: &SearchTexts, place: usize) {
        let (name, email) = from.author(place);
        self.add(name, email, from.title(place), from.lines[place].day);
    }
}

impl SearchTexts {
    /// Reads every commit but those of `old`, in several threads: for the background.
    pub fn read(commits: &Commits, old: Option<&SearchTexts>) -> Self {
        let count = commits.len();
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = threads.min(THREADS).min(count.div_ceil(CHUNK)).max(1);
        let part = count.div_ceil(threads).max(1);
        let parts: Vec<SearchTexts> = std::thread::scope(|scope| {
            let starts = (0..count).step_by(part);
            let threads = starts.map(|start| {
                let rows = start..(start + part).min(count);
                scope.spawn(move || Self::read_rows(commits, rows, old))
            });
            let threads: Vec<_> = threads.collect();
            let parts = threads.into_iter().map(|thread| thread.join());
            parts
                .map(|part| part.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });
        let mut all = Writer::default();
        all.texts.lines.reserve_exact(count);
        all.texts
            .titles
            .reserve_exact(parts.iter().map(|part| part.titles.len()).sum());
        for part in parts {
            for place in 0..part.lines.len() {
                all.add_line(&part, place);
            }
        }
        all.texts.history = commits.history().clone();
        all.texts
    }

    fn read_rows(commits: &Commits, rows: Range<usize>, old: Option<&SearchTexts>) -> Self {
        let mut writer = Writer::default();
        for start in rows.clone().step_by(CHUNK) {
            let ids: Vec<CommitId> = (start..(start + CHUNK).min(rows.end))
                .map(|row| commits.id(row))
                .collect();
            let known: Vec<Option<usize>> = ids
                .iter()
                .map(|id| old.and_then(|old| old.history.row_of(id)))
                .collect();
            let new = ids.iter().zip(&known).filter(|(_, known)| known.is_none());
            let new: Vec<CommitId> = new.map(|(id, _)| id.clone()).collect();
            let mut read = commits.texts().read(&new).into_iter();
            for known in known {
                match (known, old) {
                    (Some(place), Some(old)) => writer.add_line(old, place),
                    _ => match read.next() {
                        Some(Ok(commit)) => writer.add_commit(&commit),
                        // Removed by git since: it is found by its hash only.
                        _ => writer.add("", "", "", 0),
                    },
                }
            }
        }
        writer.texts
    }

    /// Whether these are the texts of this history.
    pub fn is_of(&self, commits: &Commits) -> bool {
        Arc::ptr_eq(&self.history, commits.history())
    }

    /// Name and email of the author of a commit.
    pub fn author(&self, row: usize) -> (&str, &str) {
        let (name, email) = &self.authors[self.lines[row].author as usize];
        (name, email)
    }

    pub fn title(&self, row: usize) -> &str {
        let start = row.checked_sub(1).map_or(0, |last| self.lines[last].end);
        &self.titles[start as usize..self.lines[row].end as usize]
    }

    /// Whether the author made the commit on this day or after it.
    pub fn is_since(&self, row: usize, day: Day) -> bool {
        self.lines[row].day >= packed(day)
    }

    /// Whether the author made the commit on this day or before it.
    pub fn is_until(&self, row: usize, day: Day) -> bool {
        self.lines[row].day <= packed(day)
    }

    /// For each row, whether its title or its author has `lowercase`.
    pub fn written(&self, lowercase: &str) -> Vec<bool> {
        let has = |text: &str| text.to_lowercase().contains(lowercase);
        let authors = self.authors.iter();
        let authors: Vec<bool> = authors
            .map(|(name, email)| has(name) || has(email))
            .collect();
        let rows = self.lines.iter().enumerate();
        rows.map(|(row, line)| authors[line.author as usize] || has(self.title(row)))
            .collect()
    }

    /// Names of the authors, the most active first.
    pub fn authors(&self) -> Vec<String> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for row in 0..self.lines.len() {
            *counts.entry(self.author(row).0).or_default() += 1;
        }
        let mut names: Vec<(&str, usize)> = counts.into_iter().collect();
        names.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        names.into_iter().map(|(name, _)| name.to_owned()).collect()
    }
}
