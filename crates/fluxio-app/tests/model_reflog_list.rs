use std::collections::HashSet;

use fluxio_app::model::reflog_list::{
    ReflogFilter, ReflogLine, action_label, entry_text, group_text, reflog_lines,
};
use fluxio_core::{CommitId, GroupKind, ReflogAction, ReflogEntry, ReflogRow, Timestamp};

const T: i64 = 1_767_600_000; // 2026-01-05 08:00 UTC

fn entry(index: usize, message: &str, seconds: i64) -> ReflogEntry {
    let (action, text) = ReflogAction::parse(message);
    ReflogEntry {
        selector: format!("HEAD@{{{index}}}"),
        old: None,
        new: CommitId::new(format!("{index:x}{}", "0".repeat(39))),
        time: Timestamp {
            seconds,
            offset_minutes: 60,
        },
        action,
        text,
        message: message.into(),
    }
}

fn sample() -> Vec<ReflogEntry> {
    vec![
        entry(0, "checkout: moving from feat to main", T + 600),
        entry(1, "rebase (finish): returning to refs/heads/feat", T + 500),
        entry(2, "rebase (pick): f2", T + 400),
        entry(3, "rebase (pick): f1", T + 300),
        entry(4, "rebase (start): checkout main", T + 200),
        entry(5, "commit (amend): Fix the date", T - 86_400),
        entry(6, "commit: Fix date, wip", T - 3 * 86_400),
    ]
}

fn no_filter() -> ReflogFilter {
    ReflogFilter::default()
}

#[test]
fn entries_sit_under_their_day_and_rebases_fold() {
    let lines = reflog_lines(
        &sample(),
        &HashSet::new(),
        &no_filter(),
        &HashSet::new(),
        T + 700,
    );
    assert_eq!(
        lines,
        vec![
            ReflogLine::Day("Today".into()),
            ReflogLine::Entry(0),
            ReflogLine::Group {
                row: ReflogRow::Group {
                    kind: GroupKind::Rebase,
                    first: 1,
                    last: 4
                },
                expanded: false
            },
            ReflogLine::Day("Yesterday".into()),
            ReflogLine::Entry(5),
            ReflogLine::Day("Jan 2, 2026".into()),
            ReflogLine::Entry(6),
        ]
    );
}

#[test]
fn an_expanded_run_lists_its_entries() {
    let expanded = HashSet::from([1]);
    let lines = reflog_lines(&sample(), &expanded, &no_filter(), &HashSet::new(), T + 700);
    assert_eq!(
        lines[2..7],
        [
            ReflogLine::Group {
                row: ReflogRow::Group {
                    kind: GroupKind::Rebase,
                    first: 1,
                    last: 4
                },
                expanded: true
            },
            ReflogLine::Inner(1),
            ReflogLine::Inner(2),
            ReflogLine::Inner(3),
            ReflogLine::Inner(4),
        ]
    );
}

#[test]
fn filters_keep_single_entries() {
    let entries = sample();
    let lost = HashSet::from([entries[6].new.clone(), entries[2].new.clone()]);
    let only_lost = ReflogFilter {
        only_lost: true,
        query: String::new(),
    };
    let lines = reflog_lines(&entries, &HashSet::new(), &only_lost, &lost, T + 700);
    let shown: Vec<_> = lines
        .iter()
        .filter_map(|line| match line {
            ReflogLine::Entry(index) => Some(*index),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [2, 6]);
    for query in ["FIX THE", "head@{5}", "50000"] {
        let filter = ReflogFilter {
            only_lost: false,
            query: query.into(),
        };
        let lines = reflog_lines(&entries, &HashSet::new(), &filter, &lost, T + 700);
        assert!(lines.contains(&ReflogLine::Entry(5)), "{query}");
    }
}

#[test]
fn labels_keep_git_words_and_explain_the_rest() {
    let entries = sample();
    assert_eq!(action_label(&entries[0].action), "checkout");
    assert_eq!(entry_text(&entries[0]), "from feat to main");
    assert_eq!(action_label(&entries[5].action), "commit (amend)");
    assert_eq!(entry_text(&entries[5]), "Fix the date");
    assert_eq!(entry_text(&entries[2]), "(pick) f2");
    let reset = entry(0, "reset: moving to HEAD~2", T);
    assert_eq!(entry_text(&reset), "to HEAD~2");
    let merge = entry(0, "merge feat: Fast-forward", T);
    assert_eq!(
        (action_label(&merge.action), entry_text(&merge).as_str()),
        ("merge", "feat")
    );
    let pull = entry(0, "pull --rebase (start): checkout abc", T);
    assert_eq!(action_label(&pull.action), "pull --rebase");
    let other = entry(0, "update by push", T);
    assert_eq!(
        (action_label(&other.action), entry_text(&other).as_str()),
        ("", "update by push")
    );
    for (message, label) in [
        ("commit: a", "commit"),
        ("commit (initial): a", "commit (initial)"),
        ("commit (merge): a", "commit (merge)"),
        ("pull: Fast-forward", "pull"),
        ("cherry-pick: a", "cherry-pick"),
        ("revert: a", "revert"),
        ("branch: Created from HEAD", "branch"),
        ("clone: from x", "clone"),
    ] {
        assert_eq!(action_label(&entry(0, message, T).action), label);
    }
}

#[test]
fn folded_runs_name_the_branch_and_count_the_commits() {
    let entries = sample();
    let rebase = ReflogRow::Group {
        kind: GroupKind::Rebase,
        first: 1,
        last: 4,
    };
    assert_eq!(group_text(&entries, rebase), "feat onto main, 2 commits");
    let on_branch = vec![
        entry(0, "rebase (finish): refs/heads/feat onto 1e765f3", T),
        entry(1, "rebase (pick): f1", T),
        entry(2, "rebase (start): checkout main", T),
    ];
    let row = ReflogRow::Group {
        kind: GroupKind::Rebase,
        first: 0,
        last: 2,
    };
    assert_eq!(group_text(&on_branch, row), "feat onto main, 1 commit");
    let detached = vec![
        entry(0, "rebase (finish): something else", T),
        entry(1, "rebase (start): checkout main", T),
    ];
    let row = ReflogRow::Group {
        kind: GroupKind::Rebase,
        first: 0,
        last: 1,
    };
    assert_eq!(group_text(&detached, row), "onto main, 0 commits");
    let picks = ReflogRow::Group {
        kind: GroupKind::CherryPick,
        first: 0,
        last: 2,
    };
    assert_eq!(group_text(&entries, picks), "3 commits");
    assert_eq!(group_text(&entries, ReflogRow::Single(0)), "");
}
