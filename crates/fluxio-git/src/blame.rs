use std::collections::{BinaryHeap, HashMap};
use std::ops::Range;

use fluxio_core::{BlameOrigin, BlamedLine, CommitId, FileBlame, ReadError};
use gix::ObjectId;
use gix::diff::blob::InternedInput;
use gix::diff::blob::sources::byte_lines;

use crate::convert::text;
use crate::diff::{find_commit_id, is_binary, line_diff};
use crate::history;
use crate::on_demand;
use crate::track::Tracker;
use crate::walk::read_commit;

/// Lines still looking for their commit: their place in the blamed file, and their first line in
/// the version being looked at.
#[derive(Clone)]
struct Span {
    lines: Range<u32>,
    source: u32,
}

/// A version of the file: the commit and the file's name there.
type Version = (ObjectId, String);

pub fn blame(repo: &gix::Repository, id: &CommitId, path: &str) -> Result<FileBlame, ReadError> {
    let tracker = Tracker::new(repo)?;
    let oid = find_commit_id(repo, id)?;
    if on_demand::promisor(repo).is_some() {
        // One after the other, the versions would each take a trip to the server.
        on_demand::need(repo, history::versions(&tracker, oid, path)?)?;
    }
    let (start, content) =
        find_content(&tracker, oid, path)?.ok_or_else(|| ReadError::FileNotInCommit {
            commit: id.clone(),
            path: path.to_owned(),
        })?;
    let mut blame = FileBlame {
        path: path.to_owned(),
        is_binary: is_binary(&content),
        lines: Vec::new(),
        origins: Vec::new(),
    };
    if blame.is_binary {
        return Ok(blame);
    }
    blame.lines = content
        .split_inclusive(|&byte| byte == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            BlamedLine {
                content: text(line.strip_suffix(b"\r").unwrap_or(line)),
                origin: None,
            }
        })
        .collect();

    let whole = Span {
        lines: 0..blame.lines.len() as u32,
        source: 0,
    };
    let mut search = Search {
        tracker,
        queue: BinaryHeap::new(),
        waiting: HashMap::new(),
    };
    search.pass((start, path.to_owned()), vec![whole])?;
    while let Some((version, spans)) = search.next() {
        let own = search.hand_to_parents(&version, spans)?;
        if own.is_empty() {
            continue;
        }
        let origin = blame.origins.len();
        blame.origins.push(BlameOrigin {
            commit: read_commit(repo, version.0)?,
            path: version.1,
        });
        for span in own {
            for line in &mut blame.lines[span.lines.start as usize..span.lines.end as usize] {
                line.origin = Some(origin);
            }
        }
    }
    Ok(blame)
}

/// The file in `commit`, else in its first parent (a file deleted by `commit`).
fn find_content(
    tracker: &Tracker,
    commit: ObjectId,
    path: &str,
) -> Result<Option<(ObjectId, Vec<u8>)>, ReadError> {
    let parent = tracker.node(commit)?.parents.first().copied();
    for id in std::iter::once(commit).chain(parent) {
        let entry = tracker.entry(tracker.tree_of(id)?, path)?;
        if let Some((_, blob)) = entry.filter(|(mode, _)| !mode.is_commit()) {
            return Ok(Some((id, read_blob(tracker, blob)?)));
        }
    }
    Ok(None)
}

fn read_blob(tracker: &Tracker, id: ObjectId) -> Result<Vec<u8>, ReadError> {
    on_demand::blob(&tracker.repo, id)
}

/// Versions to look at, newest first, with the lines each may have written.
struct Search {
    tracker: Tracker,
    queue: BinaryHeap<(i64, ObjectId, String)>,
    waiting: HashMap<Version, Vec<Span>>,
}

impl Search {
    fn pass(&mut self, version: Version, spans: Vec<Span>) -> Result<(), ReadError> {
        if spans.is_empty() {
            return Ok(());
        }
        if let Some(waiting) = self.waiting.get_mut(&version) {
            waiting.extend(spans);
            return Ok(());
        }
        let time = self.tracker.node(version.0)?.time;
        self.queue.push((time, version.0, version.1.clone()));
        self.waiting.insert(version, spans);
        Ok(())
    }

    fn next(&mut self) -> Option<(Version, Vec<Span>)> {
        let (_, id, path) = self.queue.pop()?;
        self.waiting.remove_entry(&(id, path))
    }

    /// Passes the lines a parent already had to that parent; returns those the commit wrote.
    fn hand_to_parents(
        &mut self,
        (id, path): &Version,
        mut spans: Vec<Span>,
    ) -> Result<Vec<Span>, ReadError> {
        let node = self.tracker.node(*id)?;
        let Some((_, blob)) = self.tracker.entry(node.tree, path)? else {
            return Ok(spans);
        };
        let mut sources = Vec::new();
        for parent in node.parents {
            let tree = self.tracker.tree_of(parent)?;
            let (name, entry) = match self.tracker.entry(tree, path)? {
                Some(entry) => (path.clone(), entry),
                None => {
                    let rename = self
                        .tracker
                        .find_rename(tree, node.tree, |_, new| new == path)?;
                    let Some((old, _)) = rename else {
                        continue;
                    };
                    let Some(entry) = self.tracker.entry(tree, &old)? else {
                        continue;
                    };
                    (old, entry)
                }
            };
            if entry.1 == blob {
                self.pass((parent, name), spans)?;
                return Ok(Vec::new());
            }
            if !entry.0.is_commit() {
                sources.push((parent, name, entry.1));
            }
        }
        let content = read_blob(&self.tracker, blob)?;
        for (parent, name, old) in sources {
            let old = read_blob(&self.tracker, old)?;
            let (kept, changed) = split(&old, &content, spans);
            self.pass((parent, name), kept)?;
            spans = changed;
        }
        Ok(spans)
    }
}

/// Splits spans of `new` into the lines that come from `old`, placed there, and the others.
fn split(old: &[u8], new: &[u8], mut spans: Vec<Span>) -> (Vec<Span>, Vec<Span>) {
    // Compared as bytes: decoding would make different Latin-1 letters look the same.
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let diff = line_diff(&input);
    let hunks: Vec<_> = diff.hunks().collect();
    spans.sort_by_key(|span| span.source);
    let (mut kept, mut changed) = (Vec::new(), Vec::new());
    for span in spans {
        let end = span.source + span.lines.len() as u32;
        let part = |from: u32, to: u32, source: u32| Span {
            lines: span.lines.start + (from - span.source)..span.lines.start + (to - span.source),
            source,
        };
        let mut at = span.source;
        // Hunks are in order: the first one that can touch the span is found by bisection.
        let mut next = hunks.partition_point(|hunk| hunk.after.end <= at);
        while at < end {
            let hunk = hunks.get(next);
            let unchanged_end = hunk.map_or(end, |hunk| hunk.after.start.clamp(at, end));
            if at < unchanged_end {
                // Lines after a hunk keep their distance to its end.
                let in_old = match next.checked_sub(1).map(|i| &hunks[i]) {
                    Some(before) => at - before.after.end + before.before.end,
                    None => at,
                };
                kept.push(part(at, unchanged_end, in_old));
                at = unchanged_end;
                continue;
            }
            let Some(hunk) = hunk else { break };
            let changed_end = hunk.after.end.clamp(at, end);
            if at < changed_end {
                changed.push(part(at, changed_end, at));
                at = changed_end;
            }
            next += 1;
        }
    }
    (kept, changed)
}
