//! The commits of a history, whose texts are read when they are shown.

use std::ops::{Index, Range};
use std::sync::{Arc, OnceLock};

use fluxio_core::{Commit, CommitId, CommitTexts, History, Signature, Timestamp};

/// The commits in display order. The texts of a commit are read once, the first time it is asked
/// for: going through all of them is for a short list, not for the whole history.
pub struct Commits {
    history: Arc<History>,
    texts: Arc<dyn CommitTexts>,
    read: Vec<OnceLock<Box<Commit>>>,
}

impl Commits {
    pub fn new(history: History, texts: Arc<dyn CommitTexts>) -> Self {
        let read = (0..history.len()).map(|_| OnceLock::new()).collect();
        Self {
            history: Arc::new(history),
            texts,
            read,
        }
    }

    /// The rows kept, in the same order.
    pub fn only(&self, keep: &[bool]) -> Self {
        Self::new(self.history.only(keep), self.texts.clone())
    }

    pub fn len(&self) -> usize {
        self.history.len()
    }

    pub fn is_empty(&self) -> bool {
        self.history.is_empty()
    }

    /// Hashes, parents and dates, without the texts.
    pub fn history(&self) -> &Arc<History> {
        &self.history
    }

    pub fn texts(&self) -> &Arc<dyn CommitTexts> {
        &self.texts
    }

    pub fn row_of(&self, id: &CommitId) -> Option<usize> {
        self.history.row_of(id)
    }

    /// The hash of the commit in this row; its texts are not read.
    pub fn id(&self, row: usize) -> CommitId {
        self.history.id(row)
    }

    pub fn get(&self, row: usize) -> Option<&Commit> {
        let slot = self.read.get(row)?;
        if slot.get().is_none() {
            self.load(row..row + 1);
        }
        slot.get().map(Box::as_ref)
    }

    pub fn find(&self, id: &CommitId) -> Option<&Commit> {
        self.get(self.row_of(id)?)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Commit> {
        (0..self.len()).map(|row| &self[row])
    }

    /// Whether the texts of these rows are all there; the rows past the end do not count.
    pub fn has(&self, rows: Range<usize>) -> bool {
        let end = rows.end.min(self.len());
        let mut slots = self.read[rows.start.min(end)..end].iter();
        slots.all(|slot| slot.get().is_some())
    }

    /// Reads together the texts of these rows; the rows past the end are left out.
    pub fn load(&self, rows: Range<usize>) {
        let rows = rows.start..rows.end.min(self.len());
        let missing: Vec<usize> = rows.filter(|row| self.read[*row].get().is_none()).collect();
        if missing.is_empty() {
            return;
        }
        let ids: Vec<CommitId> = missing.iter().map(|row| self.id(*row)).collect();
        let read = self.texts.read(&ids);
        for ((row, id), commit) in missing.into_iter().zip(ids).zip(read) {
            let parents = self.history.parents(row).iter();
            let parents = parents.map(|n| self.history.id(*n as usize)).collect();
            let commit = commit.unwrap_or_else(|_| self.unread(row, id));
            // Another thread may have read it meanwhile.
            let _ = self.read[row].set(Box::new(Commit { parents, ..commit }));
        }
    }

    /// What is known of a commit that cannot be read, because git removed it since, say.
    fn unread(&self, row: usize, id: CommitId) -> Commit {
        let signature = Signature {
            name: String::new(),
            email: String::new(),
            time: Timestamp {
                seconds: self.history.time(row),
                offset_minutes: 0,
            },
        };
        Commit {
            summary: String::new(),
            parents: Vec::new(),
            author: signature.clone(),
            committer: signature,
            id,
        }
    }
}

impl Index<usize> for Commits {
    type Output = Commit;

    fn index(&self, row: usize) -> &Commit {
        self.get(row).expect("a row of the history")
    }
}

/// Some commits of a history, in its order.
pub struct Picked<'a> {
    commits: &'a Commits,
    rows: Vec<usize>,
}

impl<'a> Picked<'a> {
    pub fn new(commits: &'a Commits, rows: Vec<usize>) -> Self {
        Self { commits, rows }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Their rows, in order.
    pub fn rows(&self) -> &[usize] {
        &self.rows
    }

    /// Their hashes; the texts are not read.
    pub fn ids(&self) -> impl Iterator<Item = CommitId> {
        self.rows.iter().map(|row| self.commits.id(*row))
    }

    /// The first ones, with their texts.
    pub fn first(&self, count: usize) -> Vec<&'a Commit> {
        let rows = self.rows.iter().take(count);
        rows.map(|row| &self.commits[*row]).collect()
    }

    /// All of them, with their texts.
    pub fn all(&self) -> Vec<&'a Commit> {
        self.first(self.len())
    }
}

/// Commits marked in a history.
pub struct Marked<'a> {
    commits: &'a Commits,
    rows: Vec<bool>,
}

impl<'a> Marked<'a> {
    pub fn new(commits: &'a Commits, rows: Vec<bool>) -> Self {
        Self { commits, rows }
    }

    pub fn contains(&self, id: &CommitId) -> bool {
        self.commits.row_of(id).is_some_and(|row| self.rows[row])
    }
}
