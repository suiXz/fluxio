use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::commit::CommitId;

/// Stands for no parent.
const NONE: u32 = u32::MAX;
/// As a second parent: the commit has more than two, listed apart.
const MORE: u32 = u32::MAX - 1;
/// Numbers from here on are never a commit.
pub(crate) const LAST_NUMBER: u32 = u32::MAX - 8;

/// The date of a commit that is only named.
const UNKNOWN: i64 = i64::MIN;

/// Hashes by number, one after the other in a single text.
#[derive(Clone, Debug, Default)]
struct Ids {
    text: String,
    ends: Vec<u32>,
}

impl Ids {
    fn with_capacity(count: usize) -> Self {
        Self {
            text: String::with_capacity(count * 40),
            ends: Vec::with_capacity(count),
        }
    }

    fn push(&mut self, id: &str) {
        self.text.push_str(id);
        self.ends.push(self.text.len() as u32);
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    fn get(&self, number: usize) -> &str {
        let start = number.checked_sub(1).map_or(0, |last| self.ends[last]);
        &self.text[start as usize..self.ends[number] as usize]
    }

    /// Starts the order of the hashes: comparing numbers is much faster than comparing texts.
    fn key(&self, number: usize) -> u64 {
        let id = self.get(number).as_bytes();
        let mut key = [0; 8];
        let len = id.len().min(8);
        key[..len].copy_from_slice(&id[..len]);
        u64::from_be_bytes(key)
    }
}

/// The parents of each commit, by number; nearly every commit has one or two.
#[derive(Clone, Debug, Default)]
struct Parents {
    pairs: Vec<[u32; 2]>,
    more: HashMap<u32, Vec<u32>>,
}

impl Parents {
    fn push(&mut self, parents: &[u32]) {
        self.set(self.pairs.len(), parents);
    }

    fn set(&mut self, number: usize, parents: &[u32]) {
        let pair = match parents {
            [] => [NONE, NONE],
            [one] => [*one, NONE],
            [one, two] => [*one, *two],
            all => {
                self.more.insert(number as u32, all.to_vec());
                [NONE, MORE]
            }
        };
        if number >= self.pairs.len() {
            self.pairs.resize(number + 1, [NONE, NONE]);
        }
        self.pairs[number] = pair;
    }

    fn of(&self, number: usize) -> &[u32] {
        match &self.pairs[number] {
            [_, MORE] => &self.more[&(number as u32)],
            [NONE, _] => &[],
            [one, NONE] => std::slice::from_ref(one),
            pair => pair,
        }
    }
}

/// Commits as they are read, in any order. A commit gets its number when it is first named, as a
/// parent maybe, and is described later.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    ids: Ids,
    times: Vec<i64>,
    parents: Parents,
    cut: HashSet<u32>,
}

impl Listing {
    /// Gives a number to a commit named for the first time.
    pub fn name(&mut self, id: &str) -> u32 {
        self.ids.push(id);
        self.times.push(UNKNOWN);
        self.parents.push(&[]);
        (self.ids.len() - 1) as u32
    }

    /// Describes a commit: the second its committer made it, and its parents by number.
    pub fn describe(&mut self, number: u32, time: i64, parents: &[u32]) {
        self.times[number as usize] = time.max(UNKNOWN + 1);
        self.parents.set(number as usize, parents);
    }

    /// Notes that a commit has other parents, which are left out.
    pub fn cut(&mut self, number: u32) {
        self.cut.insert(number);
    }

    /// Children before parents, newest committer date first otherwise. Commits of the same second
    /// follow their hashes: their order does not depend on what else was read.
    fn order(&self) -> Vec<u32> {
        let is_there = |number: &u32| self.times[*number as usize] != UNKNOWN;
        let count = self.times.len();
        let mut pending_children = vec![0u32; count];
        for number in 0..count {
            for parent in self.parents.of(number) {
                pending_children[*parent as usize] += 1;
            }
        }
        let key = |number: u32| {
            let place = number as usize;
            (self.times[place], Reverse(self.ids.get(place)), number)
        };
        let tips = (0..count as u32).filter(|number| pending_children[*number as usize] == 0);
        let mut ready: BinaryHeap<_> = tips.filter(is_there).map(key).collect();
        let mut order = Vec::with_capacity(count);
        while let Some((_, _, number)) = ready.pop() {
            order.push(number);
            for parent in self.parents.of(number as usize) {
                let pending = &mut pending_children[*parent as usize];
                *pending -= 1;
                if *pending == 0 && is_there(parent) {
                    ready.push(key(*parent));
                }
            }
        }
        order
    }
}

/// A whole history in display order, in a few numbers for each commit: its hash, its parents and
/// its date. What a commit says is read apart, when it is shown.
#[derive(Clone, Debug, Default)]
pub struct History {
    /// Of each row, then of the parents that the history lacks.
    ids: Ids,
    times: Vec<i64>,
    parents: Parents,
    cut: HashSet<u32>,
    /// The rows in the order of their hashes.
    by_id: Vec<u32>,
    is_partial: bool,
}

impl History {
    pub fn new(listing: &Listing) -> Self {
        Self::listed(listing, &listing.order())
    }

    /// The most recent commits, out of a listing that is not over: its last ones may still move.
    pub fn most_recent(listing: &Listing, count: usize) -> Self {
        let order = listing.order();
        Self {
            is_partial: true,
            ..Self::listed(listing, &order[..count.min(order.len())])
        }
    }

    fn listed(listing: &Listing, order: &[u32]) -> Self {
        let Listing {
            ids,
            times,
            parents,
            cut,
        } = listing;
        Self::picked(order, ids, times, parents, cut)
    }

    /// The rows kept, in the same order.
    pub fn only(&self, keep: &[bool]) -> Self {
        let rows = (0..self.len() as u32).filter(|row| keep[*row as usize]);
        let rows: Vec<u32> = rows.collect();
        Self {
            is_partial: self.is_partial,
            ..Self::picked(&rows, &self.ids, &self.times, &self.parents, &self.cut)
        }
    }

    /// Takes commits in this order; their parents get the number of their new row.
    fn picked(
        order: &[u32],
        ids: &Ids,
        times: &[i64],
        parents: &Parents,
        cut: &HashSet<u32>,
    ) -> Self {
        let mut numbers = vec![NONE; ids.len()];
        let mut new = Self {
            ids: Ids::with_capacity(order.len()),
            times: Vec::with_capacity(order.len()),
            parents: Parents {
                pairs: Vec::with_capacity(order.len()),
                more: HashMap::with_capacity(parents.more.len()),
            },
            ..Self::default()
        };
        for (row, &old) in order.iter().enumerate() {
            numbers[old as usize] = row as u32;
            new.ids.push(ids.get(old as usize));
            new.times.push(times[old as usize]);
            if cut.contains(&old) {
                new.cut.insert(row as u32);
            }
        }
        let mut moved = Vec::new();
        for &old in order {
            moved.clear();
            for &parent in parents.of(old as usize) {
                let number = &mut numbers[parent as usize];
                if *number == NONE {
                    *number = new.ids.len() as u32;
                    new.ids.push(ids.get(parent as usize));
                }
                moved.push(*number);
            }
            new.parents.push(&moved);
        }
        let mut keys: Vec<(u64, u32)> = (0..order.len())
            .map(|row| (new.ids.key(row), row as u32))
            .collect();
        let text = |row: u32| new.ids.get(row as usize);
        keys.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| text(a.1).cmp(text(b.1))));
        new.by_id = keys.into_iter().map(|(_, row)| row).collect();
        new
    }

    /// How many commits there are, one in each row.
    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// Whether older commits are still to be read.
    pub fn is_partial(&self) -> bool {
        self.is_partial
    }

    /// The commit of a row, or of a number that `parents` gives.
    pub fn id(&self, number: usize) -> CommitId {
        CommitId::new(self.id_str(number))
    }

    /// The same as `id`, without making one.
    pub fn id_str(&self, number: usize) -> &str {
        self.ids.get(number)
    }

    pub fn row_of(&self, id: &CommitId) -> Option<usize> {
        let id = id.as_str();
        let place = self
            .by_id
            .binary_search_by(|row| self.ids.get(*row as usize).cmp(id));
        place.ok().map(|place| self.by_id[place] as usize)
    }

    /// The parents by number: their rows, or numbers past the last row for those it lacks.
    pub fn parents(&self, row: usize) -> &[u32] {
        self.parents.of(row)
    }

    /// The rows of the parents that the history has.
    pub fn parent_rows(&self, row: usize) -> impl Iterator<Item = usize> {
        let parents = self.parents(row).iter().map(|parent| *parent as usize);
        parents.filter(|parent| *parent < self.len())
    }

    /// The row of the first parent, when the history has it.
    pub fn first_parent(&self, row: usize) -> Option<usize> {
        let first = *self.parents(row).first()? as usize;
        (first < self.len()).then_some(first)
    }

    /// The second the committer made the commit.
    pub fn time(&self, row: usize) -> i64 {
        self.times[row]
    }

    /// Whether some parents of the commit are left out.
    pub fn is_cut(&self, row: usize) -> bool {
        self.cut.contains(&(row as u32))
    }

    /// As `parents` numbers them: a commit of the history, or a parent that it lacks.
    pub(crate) fn number_of(&self, id: &CommitId) -> Option<u32> {
        let mut missing = self.len()..self.ids.len();
        let row = self.row_of(id);
        let number = row.or_else(|| missing.find(|number| self.ids.get(*number) == id.as_str()));
        number.map(|number| number as u32)
    }

    /// For each row, whether the commit there is one of `tips` or an ancestor of one.
    pub fn reached(&self, tips: impl IntoIterator<Item = usize>) -> Vec<bool> {
        let mut seen = vec![false; self.len()];
        let mut stack: Vec<usize> = tips.into_iter().collect();
        while let Some(row) = stack.pop() {
            if !std::mem::replace(&mut seen[row], true) {
                stack.extend(self.parent_rows(row));
            }
        }
        seen
    }
}
