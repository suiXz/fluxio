use std::time::Duration;

use fluxio_app::model::git_journal::{ActionEnd, GitJournal, MOST_ENTRIES};
use fluxio_core::Timestamp;
use fluxio_git::journal::{CommandEnd, RanCommand};

fn ran(line: &str, code: i32) -> RanCommand {
    RanCommand {
        line: format!("git {line}"),
        whole_line: format!("git -c a=b {line}"),
        began: Timestamp {
            seconds: 0,
            offset_minutes: 60,
        },
        lasted: Duration::from_millis(700),
        end: CommandEnd::Code(code),
        said: format!("said by {line}"),
        gone: Vec::new(),
        is_cut: false,
    }
}

fn names(journal: &GitJournal, only_failures: bool) -> Vec<&str> {
    let shown = journal.shown(only_failures);
    shown.map(|entry| entry.name.as_str()).collect()
}

#[test]
fn the_newest_comes_first_and_the_failures_can_be_seen_alone() {
    let mut journal = GitJournal::default();
    journal.add(
        "Fetch".into(),
        ActionEnd::Done,
        false,
        vec![ran("fetch", 0)],
    );
    journal.add(
        "Push".into(),
        ActionEnd::Failed,
        false,
        vec![ran("push", 1)],
    );
    journal.add(
        "Pull".into(),
        ActionEnd::Stopped,
        false,
        vec![ran("fetch", 0)],
    );
    assert_eq!(names(&journal, false), ["Pull", "Push", "Fetch"]);
    assert_eq!(names(&journal, true), ["Push"]);
}

#[test]
fn an_action_that_ran_nothing_is_not_there() {
    let mut journal = GitJournal::default();
    let id = journal.add("Push".into(), ActionEnd::Failed, false, Vec::new());
    assert_eq!(id, None);
    assert_eq!(journal.shown(false).count(), 0);
}

#[test]
fn the_oldest_leave() {
    let mut journal = GitJournal::default();
    for index in 0..=MOST_ENTRIES {
        journal.add(
            index.to_string(),
            ActionEnd::Done,
            false,
            vec![ran("fetch", 0)],
        );
    }
    let left = names(&journal, false);
    assert_eq!(left.len(), MOST_ENTRIES);
    assert_eq!(left.last(), Some(&"1"));
    assert!(journal.get(0).is_none() && journal.get(1).is_some());
}

#[test]
fn an_entry_adds_up_its_commands() {
    let mut journal = GitJournal::default();
    let commands = vec![ran("fetch origin", 0), ran("commit -m 'a\nb'", 1)];
    let id = journal.add("Pull".into(), ActionEnd::Failed, false, commands);
    let entry = journal.get(id.unwrap()).unwrap();
    assert_eq!(entry.lasted(), Duration::from_millis(1400));
    assert_eq!(entry.summary(), "git fetch origin, git commit -m 'a b'");
    assert_eq!(entry.lines(), "git fetch origin\ngit commit -m 'a\nb'");
    let whole = entry.whole_text();
    assert!(
        whole.starts_with(
            "$ git -c a=b fetch origin\nsaid by fetch origin\n(exit code 0, 0.7 s)\n\n$ git"
        ),
        "{whole}"
    );
}
