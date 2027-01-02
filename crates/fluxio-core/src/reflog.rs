//! The reflog: where HEAD or a branch was before each move, as git notes it.

use crate::commit::{CommitId, Timestamp};

/// What moved the reference, read from the start of git's message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReflogAction {
    Commit,
    Amend,
    InitialCommit,
    /// A merge commit made after a conflict.
    MergeCommit,
    Checkout {
        from: String,
        to: String,
    },
    Merge {
        with: String,
    },
    Pull,
    /// One step of a rebase: `start`, `pick`, `reword`, `finish`…; `pull` for `pull --rebase`.
    Rebase {
        step: String,
        pull: bool,
    },
    Reset {
        to: String,
    },
    CherryPick,
    Revert,
    /// A branch created or renamed.
    Branch,
    Clone,
    /// A message Fluxio does not know.
    Other,
}

/// One move of a reference, newest first in its list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflogEntry {
    /// `HEAD@{3}`, `main@{0}`.
    pub selector: String,
    /// `None` when the reference did not exist before.
    pub old: Option<CommitId>,
    pub new: CommitId,
    pub time: Timestamp,
    pub action: ReflogAction,
    /// The useful part of the message: a commit's title, the rest of an unknown message.
    pub text: String,
    /// The message as git wrote it.
    pub message: String,
}

impl ReflogAction {
    /// The action and the useful text of a reflog message.
    pub fn parse(message: &str) -> (ReflogAction, String) {
        let Some((head, rest)) = message.split_once(": ") else {
            let action = match message.trim_end_matches(':') {
                "commit" => ReflogAction::Commit,
                _ => ReflogAction::Other,
            };
            let text = if action == ReflogAction::Other {
                message.to_owned()
            } else {
                String::new()
            };
            return (action, text);
        };
        let rest = rest.to_owned();
        let action = match head {
            "commit" => ReflogAction::Commit,
            "commit (amend)" => ReflogAction::Amend,
            "commit (initial)" => ReflogAction::InitialCommit,
            "commit (merge)" => ReflogAction::MergeCommit,
            "pull" => ReflogAction::Pull,
            "cherry-pick" => ReflogAction::CherryPick,
            "revert" => ReflogAction::Revert,
            "branch" => ReflogAction::Branch,
            "clone" => ReflogAction::Clone,
            "checkout" => match moving(&rest) {
                Some((from, to)) => {
                    let action = ReflogAction::Checkout { from, to };
                    return (action, String::new());
                }
                None => ReflogAction::Other,
            },
            "reset" => match rest.strip_prefix("moving to ") {
                Some(to) => {
                    let action = ReflogAction::Reset { to: to.to_owned() };
                    return (action, String::new());
                }
                None => ReflogAction::Other,
            },
            _ => {
                if let Some(with) = head.strip_prefix("merge ") {
                    ReflogAction::Merge {
                        with: with.to_owned(),
                    }
                } else if let Some(action) = rebase(head) {
                    action
                } else if is_pull(head) {
                    ReflogAction::Pull
                } else {
                    return (ReflogAction::Other, message.to_owned());
                }
            }
        };
        if action == ReflogAction::Other {
            return (action, message.to_owned());
        }
        (action, rest)
    }

    /// Whether this entry starts or ends a run of rebase steps.
    fn rebase_step(&self) -> Option<&str> {
        match self {
            ReflogAction::Rebase { step, .. } => Some(step),
            _ => None,
        }
    }
}

/// A rebase of a branch that ended, from the reflog of the branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebaseEnd {
    pub before: CommitId,
    pub after: CommitId,
    /// The commit that the others were put on.
    pub onto: CommitId,
    pub time: Timestamp,
    /// Whether a pull did it.
    pub pull: bool,
}

/// The rebases of a branch, the last one first, from its own reflog.
pub fn rebase_ends(entries: &[ReflogEntry]) -> Vec<RebaseEnd> {
    let ends = entries.iter().filter_map(|entry| {
        let ReflogAction::Rebase { step, pull } = &entry.action else {
            return None;
        };
        // `refs/heads/topic onto <sha>`
        let (_, onto) = entry.text.rsplit_once(" onto ")?;
        (step == "finish").then_some(RebaseEnd {
            before: entry.old.clone()?,
            after: entry.new.clone(),
            onto: CommitId::new(onto.trim()),
            time: entry.time,
            pull: *pull,
        })
    });
    ends.collect()
}

/// The last branch that a checkout left, from the reflog of HEAD, newest first; it may be gone.
pub fn last_branch(entries: &[ReflogEntry]) -> Option<&str> {
    // Git writes the whole id of the commit when HEAD was on no branch.
    let is_id = |name: &str| name.len() >= 40 && name.bytes().all(|b| b.is_ascii_hexdigit());
    entries.iter().find_map(|entry| match &entry.action {
        ReflogAction::Checkout { from, .. } if !is_id(from) => Some(from.as_str()),
        _ => None,
    })
}

/// `moving from a to b`, as `(a, b)`.
fn moving(rest: &str) -> Option<(String, String)> {
    let names = rest.strip_prefix("moving from ")?;
    let (from, to) = names.split_once(" to ")?;
    Some((from.to_owned(), to.to_owned()))
}

/// `rebase (pick)`, `rebase -i (finish)`, `pull -q --rebase origin main (start)`.
fn rebase(head: &str) -> Option<ReflogAction> {
    let (command, step) = head.rsplit_once(" (")?;
    let step = step.strip_suffix(')')?;
    let pull = match command {
        "rebase" | "rebase -i" | "rebase -m" => false,
        // Git writes the command as it was typed.
        _ if is_pull(command) => true,
        _ => return None,
    };
    Some(ReflogAction::Rebase {
        step: step.to_owned(),
        pull,
    })
}

fn is_pull(head: &str) -> bool {
    head == "pull" || head.starts_with("pull ")
}

/// A line of the reflog panel: one entry, or a rebase or a run of cherry-picks folded together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReflogRow {
    Single(usize),
    /// Entries `first..=last`, newest first; `first` is the end of the run.
    Group {
        kind: GroupKind,
        first: usize,
        last: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Rebase,
    CherryPick,
}

impl ReflogRow {
    /// Index of the entry that shows where the run ended.
    pub fn newest(&self) -> usize {
        match self {
            ReflogRow::Single(index) => *index,
            ReflogRow::Group { first, .. } => *first,
        }
    }
}

/// Folds each finished rebase, and each run of two cherry-picks or more, into one row.
pub fn group(entries: &[ReflogEntry]) -> Vec<ReflogRow> {
    let mut rows = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        if let Some(last) = rebase_run(entries, index) {
            rows.push(ReflogRow::Group {
                kind: GroupKind::Rebase,
                first: index,
                last,
            });
            index = last + 1;
            continue;
        }
        let picks = entries[index..]
            .iter()
            .take_while(|entry| entry.action == ReflogAction::CherryPick)
            .count();
        if picks >= 2 {
            rows.push(ReflogRow::Group {
                kind: GroupKind::CherryPick,
                first: index,
                last: index + picks - 1,
            });
            index += picks;
            continue;
        }
        rows.push(ReflogRow::Single(index));
        index += 1;
    }
    rows
}

/// The end of a rebase that finishes at `index`: the index of its `start` entry.
fn rebase_run(entries: &[ReflogEntry], index: usize) -> Option<usize> {
    if entries[index].action.rebase_step()? != "finish" {
        return None;
    }
    for (offset, entry) in entries[index + 1..].iter().enumerate() {
        match entry.action.rebase_step() {
            Some("start") => return Some(index + 1 + offset),
            Some("finish") | None => return None,
            Some(_) => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(message: &str) -> (ReflogAction, String) {
        ReflogAction::parse(message)
    }

    fn rebase_step(step: &str) -> ReflogAction {
        ReflogAction::Rebase {
            step: step.into(),
            pull: false,
        }
    }

    #[test]
    fn the_last_branch_is_the_newest_one_left() {
        let left = |message: &str| ReflogEntry {
            selector: "HEAD@{0}".into(),
            old: None,
            new: CommitId::new("a".repeat(40)),
            time: Timestamp {
                seconds: 0,
                offset_minutes: 0,
            },
            action: parse(message).0,
            text: String::new(),
            message: message.into(),
        };
        let id = "1a2b3c4d".repeat(5);
        let entries = [
            left("commit: On no branch"),
            left(&format!("checkout: moving from {id} to 5d6e7f8")),
            left("checkout: moving from topic to 1a2b3c4"),
            left("checkout: moving from main to topic"),
        ];
        assert_eq!(last_branch(&entries), Some("topic"));
        assert_eq!(last_branch(&entries[..2]), None);
    }

    #[test]
    fn a_rebase_ends_once_in_the_reflog_of_its_branch() {
        let id = |letter: &str| CommitId::new(letter.repeat(40));
        let entry = |message: &str, old: Option<&str>| {
            let (action, text) = parse(message);
            ReflogEntry {
                selector: "topic@{0}".into(),
                old: old.map(id),
                new: id("b"),
                time: Timestamp {
                    seconds: 7,
                    offset_minutes: 0,
                },
                action,
                text,
                message: message.into(),
            }
        };
        let onto = "c".repeat(40);
        let finish = format!("rebase (finish): refs/heads/topic onto {onto}");
        let pulled = format!("pull --rebase origin main (finish): refs/heads/topic onto {onto}");
        let entries = [
            entry("commit: Later", Some("a")),
            entry(&finish, Some("a")),
            entry(&pulled, Some("a")),
            entry(&finish, None),
            entry("rebase (finish): returning to refs/heads/topic", Some("a")),
        ];
        let ends = rebase_ends(&entries);
        let pulls: Vec<bool> = ends.iter().map(|end| end.pull).collect();
        assert_eq!(pulls, [false, true]);
        assert_eq!(ends[0].before, id("a"));
        assert_eq!(ends[0].after, id("b"));
        assert_eq!(ends[0].onto, id("c"));
    }

    #[test]
    fn commits_keep_their_title() {
        assert_eq!(
            parse("commit: Add login"),
            (ReflogAction::Commit, "Add login".into())
        );
        assert_eq!(
            parse("commit (amend): Fix"),
            (ReflogAction::Amend, "Fix".into())
        );
        assert_eq!(
            parse("commit (initial): First"),
            (ReflogAction::InitialCommit, "First".into())
        );
        assert_eq!(
            parse("commit (merge): Merge branch 'feat'"),
            (ReflogAction::MergeCommit, "Merge branch 'feat'".into())
        );
        assert_eq!(
            parse("commit: a: title with a colon"),
            (ReflogAction::Commit, "a: title with a colon".into())
        );
    }

    #[test]
    fn a_checkout_names_both_sides() {
        let (action, text) = parse("checkout: moving from main to feat/login");
        assert_eq!(
            action,
            ReflogAction::Checkout {
                from: "main".into(),
                to: "feat/login".into()
            }
        );
        assert_eq!(text, "");
    }

    #[test]
    fn merges_pulls_resets_and_picks() {
        assert_eq!(
            parse("merge feat: Fast-forward"),
            (
                ReflogAction::Merge {
                    with: "feat".into()
                },
                "Fast-forward".into()
            )
        );
        assert_eq!(
            parse("pull: Fast-forward"),
            (ReflogAction::Pull, "Fast-forward".into())
        );
        assert_eq!(
            parse("reset: moving to HEAD~1"),
            (
                ReflogAction::Reset {
                    to: "HEAD~1".into()
                },
                String::new()
            )
        );
        assert_eq!(
            parse("cherry-pick: Fix"),
            (ReflogAction::CherryPick, "Fix".into())
        );
        assert_eq!(
            parse("revert: Revert \"Fix\""),
            (ReflogAction::Revert, "Revert \"Fix\"".into())
        );
        assert_eq!(
            parse("branch: Created from HEAD"),
            (ReflogAction::Branch, "Created from HEAD".into())
        );
        assert_eq!(
            parse("clone: from https://example.test/a.git"),
            (
                ReflogAction::Clone,
                "from https://example.test/a.git".into()
            )
        );
    }

    #[test]
    fn rebase_steps_are_read() {
        assert_eq!(
            parse("rebase (pick): f1"),
            (rebase_step("pick"), "f1".into())
        );
        assert_eq!(
            parse("rebase (finish): returning to refs/heads/feat"),
            (rebase_step("finish"), "returning to refs/heads/feat".into())
        );
        assert_eq!(
            parse("rebase -i (start): checkout main").0,
            rebase_step("start")
        );
        assert_eq!(
            parse("pull --rebase (start): checkout 1e765f3").0,
            ReflogAction::Rebase {
                step: "start".into(),
                pull: true
            }
        );
    }

    #[test]
    fn a_pull_keeps_its_name_whatever_was_typed_after_it() {
        let rebased = |step: &str| ReflogAction::Rebase {
            step: step.into(),
            pull: true,
        };
        for (message, action) in [
            (
                "pull -q --rebase (finish): refs/heads/main onto 1e765f3",
                rebased("finish"),
            ),
            (
                "pull --rebase origin main (pick): Add a file",
                rebased("pick"),
            ),
            ("pull (start): checkout 1e765f3", rebased("start")),
            ("pull origin main: Fast-forward", ReflogAction::Pull),
            ("pullover (start): what", ReflogAction::Other),
        ] {
            assert_eq!(parse(message).0, action, "{message}");
        }
    }

    #[test]
    fn unknown_messages_stay_whole() {
        assert_eq!(
            parse("update by push"),
            (ReflogAction::Other, "update by push".into())
        );
        assert_eq!(
            parse("fetch origin: fast-forward"),
            (ReflogAction::Other, "fetch origin: fast-forward".into())
        );
        assert_eq!(
            parse("checkout: somewhere else"),
            (ReflogAction::Other, "checkout: somewhere else".into())
        );
        assert_eq!(
            parse("reset: something"),
            (ReflogAction::Other, "reset: something".into())
        );
        assert_eq!(
            parse("rebase (pick"),
            (ReflogAction::Other, "rebase (pick".into())
        );
        assert_eq!(parse("commit"), (ReflogAction::Commit, String::new()));
        assert_eq!(parse(""), (ReflogAction::Other, String::new()));
    }

    fn entries(messages: &[&str]) -> Vec<ReflogEntry> {
        messages
            .iter()
            .enumerate()
            .map(|(index, message)| {
                let (action, text) = ReflogAction::parse(message);
                ReflogEntry {
                    selector: format!("HEAD@{{{index}}}"),
                    old: None,
                    new: CommitId::new(format!("{index:040}")),
                    time: Timestamp {
                        seconds: 0,
                        offset_minutes: 0,
                    },
                    action,
                    text,
                    message: (*message).into(),
                }
            })
            .collect()
    }

    #[test]
    fn a_finished_rebase_is_one_row() {
        let list = entries(&[
            "checkout: moving from feat to main",
            "rebase (finish): returning to refs/heads/feat",
            "rebase (pick): f2",
            "rebase (pick): f1",
            "rebase (start): checkout main",
            "commit: m3",
        ]);
        let rows = group(&list);
        assert_eq!(
            rows,
            vec![
                ReflogRow::Single(0),
                ReflogRow::Group {
                    kind: GroupKind::Rebase,
                    first: 1,
                    last: 4
                },
                ReflogRow::Single(5),
            ]
        );
        assert_eq!(rows[1].newest(), 1);
        assert_eq!(rows[0].newest(), 0);
    }

    #[test]
    fn an_unfinished_rebase_stays_open() {
        let list = entries(&["rebase (pick): f2", "rebase (start): checkout main"]);
        assert_eq!(
            group(&list),
            vec![ReflogRow::Single(0), ReflogRow::Single(1)]
        );
        // A finish with no start below it, or another action in the run, is not folded.
        let list = entries(&["rebase (finish): x", "rebase (pick): f2"]);
        assert_eq!(
            group(&list),
            vec![ReflogRow::Single(0), ReflogRow::Single(1)]
        );
        let list = entries(&["rebase (finish): x", "commit: c", "rebase (start): y"]);
        assert_eq!(group(&list).len(), 3);
        let list = entries(&[
            "rebase (finish): x",
            "rebase (finish): y",
            "rebase (start): z",
        ]);
        assert_eq!(
            group(&list),
            vec![
                ReflogRow::Single(0),
                ReflogRow::Group {
                    kind: GroupKind::Rebase,
                    first: 1,
                    last: 2
                }
            ]
        );
    }

    #[test]
    fn cherry_picks_fold_from_two() {
        let one = entries(&["cherry-pick: a", "commit: b"]);
        assert_eq!(
            group(&one),
            vec![ReflogRow::Single(0), ReflogRow::Single(1)]
        );
        let two = entries(&["cherry-pick: a", "cherry-pick: b", "commit: c"]);
        assert_eq!(
            group(&two),
            vec![
                ReflogRow::Group {
                    kind: GroupKind::CherryPick,
                    first: 0,
                    last: 1
                },
                ReflogRow::Single(2)
            ]
        );
    }
}
