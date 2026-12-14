//! Lines of the reflog panel: day headings, entries, and folded rebases.

use std::collections::HashSet;

use fluxio_core::{
    CommitId, GroupKind, ReflogAction, ReflogEntry, ReflogRow, Timestamp, group_reflog,
};
use rust_i18n::t;

use super::format::day_of;

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReflogLine {
    Day(String),
    /// An entry alone, by index.
    Entry(usize),
    /// A folded run; `expanded` lists its entries under it.
    Group {
        row: ReflogRow,
        expanded: bool,
    },
    /// An entry of an expanded run.
    Inner(usize),
}

/// What the list keeps.
#[derive(Clone, Debug, Default)]
pub struct ReflogFilter {
    pub only_lost: bool,
    pub query: String,
}

impl ReflogFilter {
    fn is_active(&self) -> bool {
        self.only_lost || !self.query.trim().is_empty()
    }

    fn keeps(&self, entry: &ReflogEntry, lost: &HashSet<CommitId>) -> bool {
        if self.only_lost && !lost.contains(&entry.new) {
            return false;
        }
        let query = self.query.trim().to_lowercase();
        query.is_empty()
            || entry.message.to_lowercase().contains(&query)
            || entry.selector.to_lowercase().contains(&query)
            || entry.new.as_str().starts_with(&query)
    }
}

/// The lines to show, newest first, under a heading per day; runs fold only when nothing is
/// filtered out.
pub fn reflog_lines(
    entries: &[ReflogEntry],
    expanded: &HashSet<usize>,
    filter: &ReflogFilter,
    lost: &HashSet<CommitId>,
    now_seconds: i64,
) -> Vec<ReflogLine> {
    let rows: Vec<ReflogRow> = match filter.is_active() {
        true => (0..entries.len())
            .filter(|&index| filter.keeps(&entries[index], lost))
            .map(ReflogRow::Single)
            .collect(),
        false => group_reflog(entries),
    };
    let mut lines = Vec::new();
    let mut day = None;
    for row in rows {
        let time = entries[row.newest()].time;
        let this_day = day_of(time);
        if day != Some(this_day) {
            day = Some(this_day);
            lines.push(ReflogLine::Day(day_heading(time, now_seconds)));
        }
        match row {
            ReflogRow::Single(index) => lines.push(ReflogLine::Entry(index)),
            ReflogRow::Group { first, last, .. } => {
                let open = expanded.contains(&first);
                lines.push(ReflogLine::Group {
                    row,
                    expanded: open,
                });
                if open {
                    lines.extend((first..=last).map(ReflogLine::Inner));
                }
            }
        }
    }
    lines
}

/// "Today", "Yesterday", or the date, all in the time's own offset.
fn day_heading(time: Timestamp, now_seconds: i64) -> String {
    let (year, month, day) = day_of(time);
    let at = |seconds| Timestamp {
        seconds,
        offset_minutes: time.offset_minutes,
    };
    let today = day_of(at(now_seconds));
    let yesterday = day_of(at(now_seconds - 86_400));
    if (year, month, day) == today {
        return t!("reflog.today").into_owned();
    }
    if (year, month, day) == yesterday {
        return t!("reflog.yesterday").into_owned();
    }
    let month_name = t!(format!("date.month.{month}"));
    t!(
        "reflog.day",
        day = day,
        month_name = month_name,
        year = year
    )
    .into_owned()
}

/// The git word for the action, shown in bold; empty for a message Fluxio does not know.
pub fn action_label(action: &ReflogAction) -> &'static str {
    match action {
        ReflogAction::Commit => "commit",
        ReflogAction::Amend => "commit (amend)",
        ReflogAction::InitialCommit => "commit (initial)",
        ReflogAction::MergeCommit => "commit (merge)",
        ReflogAction::Checkout { .. } => "checkout",
        ReflogAction::Merge { .. } => "merge",
        ReflogAction::Pull => "pull",
        ReflogAction::Rebase { pull: true, .. } => "pull --rebase",
        ReflogAction::Rebase { .. } => "rebase",
        ReflogAction::Reset { .. } => "reset",
        ReflogAction::CherryPick => "cherry-pick",
        ReflogAction::Revert => "revert",
        ReflogAction::Branch => "branch",
        ReflogAction::Clone => "clone",
        ReflogAction::Other => "",
    }
}

/// The text after the action, in the current language where Fluxio writes it.
pub fn entry_text(entry: &ReflogEntry) -> String {
    match &entry.action {
        ReflogAction::Checkout { from, to } => {
            t!("reflog.checkout", from = from, to = to).into_owned()
        }
        ReflogAction::Reset { to } => t!("reflog.reset", to = to).into_owned(),
        ReflogAction::Merge { with } => with.clone(),
        ReflogAction::Rebase { step, .. } => format!("({step}) {}", entry.text),
        _ => entry.text.clone(),
    }
}

/// Text of a folded run: the rebased branch and its base, or the count of cherry-picks.
pub fn group_text(entries: &[ReflogEntry], row: ReflogRow) -> String {
    let ReflogRow::Group { kind, first, last } = row else {
        return String::new();
    };
    match kind {
        GroupKind::CherryPick => t!("reflog.picks_group", count = last - first + 1).into_owned(),
        GroupKind::Rebase => {
            let branch = rebased_branch(&entries[first].text);
            let onto = entries[last]
                .text
                .strip_prefix("checkout ")
                .unwrap_or(&entries[last].text)
                .to_owned();
            let count = (last - first).saturating_sub(1);
            let commits = match count {
                1 => t!("reflog.commits.one"),
                _ => t!("reflog.commits.other", count = count),
            };
            match branch {
                Some(branch) => t!(
                    "reflog.rebase_group",
                    branch = branch,
                    onto = onto,
                    commits = commits
                ),
                None => t!(
                    "reflog.rebase_group_detached",
                    onto = onto,
                    commits = commits
                ),
            }
            .into_owned()
        }
    }
}

/// The branch a `rebase (finish)` message names, as HEAD or the branch writes it.
fn rebased_branch(text: &str) -> Option<String> {
    let name = text
        .strip_prefix("returning to ")
        .or_else(|| text.split_once(" onto ").map(|(name, _)| name))?;
    Some(name.strip_prefix("refs/heads/").unwrap_or(name).to_owned())
}
