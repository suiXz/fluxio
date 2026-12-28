use fluxio_app::model::format::{
    display_summary, full_date, initials, label_line, relative_date, remote_summary,
    short_tag_message, size_text, tag_summary,
};
use fluxio_app::model::snapshot::{LabelKind, RefLabel};
use fluxio_core::{Annotation, CommitId, Remote, Signature, TagInfo, Timestamp};

const T: i64 = 1_767_600_000; // 2026-01-05 08:00 UTC

fn at(seconds: i64) -> Timestamp {
    Timestamp {
        seconds,
        offset_minutes: 60,
    }
}

#[test]
fn initials_take_first_and_last_word() {
    assert_eq!(initials("Alice Martin"), "AM");
    assert_eq!(initials("Chloé Durand"), "CD");
    assert_eq!(initials("Jean-Paul de la Tour"), "JT");
    assert_eq!(initials("bruno"), "B");
    assert_eq!(initials("  "), "?");
}

#[test]
fn relative_dates() {
    assert_eq!(relative_date(at(T), T + 30), "just now");
    assert_eq!(relative_date(at(T), T + 5 * 60), "5 min ago");
    assert_eq!(relative_date(at(T), T + 2 * 3600), "2 h ago");
    assert_eq!(relative_date(at(T), T + 30 * 3600), "yesterday");
    assert_eq!(relative_date(at(T), T + 3 * 86_400), "3 d ago");
    assert_eq!(relative_date(at(T), T + 40 * 86_400), "Jan 5, 2026");
    assert_eq!(relative_date(at(T + 600), T), "just now");
}

#[test]
fn full_date_uses_the_commit_offset() {
    assert_eq!(full_date(at(T)), "Jan 5, 2026 at 09:00");
}

#[test]
fn stash_summaries_lose_their_prefix() {
    assert_eq!(display_summary("On main: WIP notes", true), "WIP notes");
    assert_eq!(
        display_summary("WIP on feat/x: 1234567 msg", true),
        "1234567 msg"
    );
    assert_eq!(
        display_summary("On main: not a stash", false),
        "On main: not a stash"
    );
}

#[test]
fn calendar_handles_leap_days_and_old_dates() {
    let utc = |seconds| Timestamp {
        seconds,
        offset_minutes: 0,
    };
    assert_eq!(full_date(utc(1_709_208_000)), "Feb 29, 2024 at 12:00");
    assert_eq!(full_date(utc(-86_400)), "Dec 31, 1969 at 00:00");
}

fn tag(annotation: Option<Annotation>) -> TagInfo {
    TagInfo {
        name: "v1.0".into(),
        object: CommitId::new("b".repeat(40)),
        commit: Some(CommitId::new("a".repeat(40))),
        annotation,
    }
}

#[test]
fn tag_summary_says_its_kind_commit_tagger_and_first_line() {
    assert_eq!(tag_summary(&tag(None)), "Lightweight tag on aaaaaaa");
    let annotation = Annotation {
        tagger: Some(Signature {
            name: "Ana".into(),
            email: "ana@example.test".into(),
            time: at(T),
        }),
        message: "Release 1.0\n\nDetails".into(),
        signed: true,
    };
    let summary = tag_summary(&tag(Some(annotation)));
    let lines: Vec<&str> = summary.lines().collect();
    assert_eq!(lines[0], "Annotated tag on aaaaaaa");
    assert_eq!(lines[1], format!("Tag by Ana on {}", full_date(at(T))));
    assert_eq!(lines[2], "Release 1.0");
}

#[test]
fn long_tag_messages_are_cut_after_three_lines() {
    assert_eq!(short_tag_message("one\ntwo"), "one\ntwo");
    assert_eq!(short_tag_message("1\n2\n3\n4"), "1\n2\n3…");
}

#[test]
fn sizes_are_short() {
    assert_eq!(size_text(0), "0.0 KiB");
    assert_eq!(size_text(1_536), "1.5 KiB");
    assert_eq!(size_text(19_293_798), "18.4 MiB");
    assert_eq!(size_text(3 << 30), "3.0 GiB");
}

#[test]
fn a_remote_shows_its_addresses_without_their_password() {
    let mut remote = Remote {
        name: "origin".into(),
        addresses: vec!["https://me:secret@a.test/x.git".into()],
        push_addresses: Vec::new(),
        default_branch: None,
    };
    assert_eq!(remote_summary(&remote), "https://•••@a.test/x.git");
    remote.push_addresses = vec!["git@b.test:x.git".into()];
    let summary = remote_summary(&remote);
    assert_eq!(summary.lines().last(), Some("Push: git@b.test:x.git"));
}

#[test]
fn a_label_says_what_it_names() {
    let line = |text: &str, kind| {
        let text = text.to_owned();
        label_line(&RefLabel { text, kind })
    };
    let branch = |local, remote: Option<&str>, head| LabelKind::Branch {
        local,
        remote: remote.map(str::to_owned),
        head,
    };
    assert_eq!(line("HEAD", LabelKind::Head), "HEAD · on no branch");
    assert_eq!(line("v1.0", LabelKind::Tag), "v1.0 · tag");
    assert_eq!(
        line("main", branch(true, Some("origin"), true)),
        "main · current branch, on this computer, on origin"
    );
    assert_eq!(
        line("fix", branch(false, Some("origin"), false)),
        "fix · branch, on origin"
    );
}
