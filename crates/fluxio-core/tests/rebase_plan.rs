use fluxio_core::{CommitId, PlanProblem, PlanSummary, RebaseAction, RebasePlan, RebaseStep};

/// Six commits, newest first, named a to f, on base z.
fn plan() -> RebasePlan {
    let steps = ["a", "b", "c", "d", "e", "f"]
        .iter()
        .map(|name| RebaseStep::new(CommitId::new(*name), *name, format!("{name}\n")))
        .collect();
    RebasePlan::new(CommitId::new("z"), steps)
}

fn file(root: usize) -> String {
    format!("'msg {root}'")
}

#[test]
fn an_untouched_plan_picks_every_commit_oldest_first() {
    let plan = plan();
    assert!(!plan.is_changed());
    assert_eq!(
        plan.todo(&file, &[]),
        "pick f\npick e\npick d\npick c\npick b\npick a\n"
    );
    assert!(plan.problems().is_empty());
}

#[test]
fn the_mockup_plan_ends_with_four_commits() {
    let mut plan = plan();
    plan.set_action(1, RebaseAction::Squash);
    plan.set_action(3, RebaseAction::Reword);
    plan.set_message(3, "Add the login form".into());
    plan.set_action(4, RebaseAction::Drop);
    plan.set_action(5, RebaseAction::Edit);
    assert!(plan.is_changed());
    assert_eq!(
        plan.summary(),
        PlanSummary {
            before: 6,
            after: 4,
            squashed: 1,
            dropped: 1,
            reworded: 1,
            stops: 1
        }
    );
    assert_eq!(
        plan.todo(&file, &[]),
        "edit f\ndrop e\npick d\nexec git commit --amend --only --allow-empty -F 'msg 3'\n\
         pick c\nsquash b\nexec git commit --amend --only --allow-empty -F 'msg 2'\npick a\n"
    );
}

#[test]
fn a_squash_group_offers_both_messages_oldest_first() {
    let mut plan = plan();
    plan.set_action(1, RebaseAction::Squash);
    assert_eq!(plan.group_root(1), Some(2));
    assert_eq!(plan.group_message(1), "c\n\nb");
    plan.set_message(1, "c and b".into());
    assert_eq!(plan.group_message(2), "c and b");
    assert_eq!(plan.messages(), vec![(2, "c and b".to_string())]);
}

#[test]
fn a_fixup_keeps_the_message_below_without_exec() {
    let mut plan = plan();
    plan.set_action(0, RebaseAction::Fixup);
    assert_eq!(plan.group_message(0), "b");
    assert!(plan.messages().is_empty());
    assert!(plan.todo(&file, &[]).ends_with("pick b\nfixup a\n"));
}

#[test]
fn a_squash_skips_dropped_rows_to_find_its_base() {
    let mut plan = plan();
    plan.set_action(0, RebaseAction::Squash);
    plan.set_action(1, RebaseAction::Drop);
    assert_eq!(plan.group_root(0), Some(2));
    assert!(plan.todo(&file, &[]).ends_with(
        "pick c\ndrop b\nsquash a\nexec git commit --amend --only --allow-empty -F 'msg 2'\n"
    ));
}

#[test]
fn a_squash_at_the_bottom_has_nothing_to_join() {
    let mut plan = plan();
    plan.set_action(5, RebaseAction::Fixup);
    plan.set_action(4, RebaseAction::Drop);
    plan.set_action(3, RebaseAction::Squash);
    assert_eq!(plan.group_root(5), None);
    assert_eq!(
        plan.problems(),
        vec![
            PlanProblem::SquashWithoutBase(3),
            PlanProblem::SquashWithoutBase(5)
        ]
    );
}

#[test]
fn dropping_everything_is_refused() {
    let mut plan = plan();
    for index in 0..6 {
        plan.set_action(index, RebaseAction::Drop);
    }
    assert_eq!(plan.problems(), vec![PlanProblem::Empty]);
}

#[test]
fn a_reword_with_the_same_message_changes_nothing() {
    let mut plan = plan();
    plan.set_action(2, RebaseAction::Reword);
    assert!(!plan.is_changed());
    plan.set_message(2, "c".into());
    assert!(!plan.is_changed());
    assert_eq!(plan.summary().reworded, 0);
    plan.set_message(2, "new c".into());
    assert!(plan.is_changed());
}

#[test]
fn moving_rows_stops_at_the_edges() {
    let mut plan = plan();
    assert!(!plan.move_up(0));
    assert!(!plan.move_down(5));
    assert!(!plan.move_to(2, 9));
    assert!(plan.move_down(0));
    assert!(plan.is_changed());
    assert!(plan.move_up(1));
    assert!(!plan.is_changed());
    assert!(plan.move_to(5, 0));
    assert_eq!(plan.steps[0].commit, CommitId::new("f"));
}

#[test]
fn actions_follow_the_keys_of_git() {
    for action in RebaseAction::ALL {
        assert_eq!(RebaseAction::from_key(action.key()), Some(action));
        assert_eq!(
            RebaseAction::from_key(action.key().to_ascii_uppercase()),
            Some(action)
        );
    }
    assert_eq!(RebaseAction::from_key('x'), None);
    assert!(RebaseAction::Fixup.joins());
    assert!(!RebaseAction::Edit.joins());
}

#[test]
fn edits_out_of_range_do_nothing() {
    let mut plan = plan();
    plan.set_action(9, RebaseAction::Drop);
    plan.set_message(9, "x".into());
    assert_eq!(plan.group_root(9), None);
    assert_eq!(plan.group_message(9), "");
    assert!(!plan.is_changed());
}

#[test]
fn branches_follow_their_commit_once_its_group_is_done() {
    // A branch on a dropped commit stays on what was applied before it.
    let mut plan = plan();
    plan.set_action(1, RebaseAction::Squash);
    plan.set_action(4, RebaseAction::Drop);
    let branches = [
        ("ui".to_string(), CommitId::new("c")),
        ("old".to_string(), CommitId::new("e")),
    ];
    assert_eq!(
        plan.todo(&file, &branches),
        "pick f\ndrop e\nupdate-ref refs/heads/old\npick d\npick c\nsquash b\n\
         exec git commit --amend --only --allow-empty -F 'msg 2'\nupdate-ref refs/heads/ui\npick a\n"
    );
}

fn ids(names: &[&str]) -> Vec<CommitId> {
    names.iter().map(|name| CommitId::new(*name)).collect()
}

fn names(plan: &RebasePlan) -> String {
    let names = plan.steps.iter().map(|step| step.commit.as_str());
    names.collect()
}

#[test]
fn commits_far_apart_are_joined_to_the_oldest() {
    let mut plan = plan();
    plan.gather(&ids(&["a", "e", "c"]), RebaseAction::Squash);
    assert_eq!(names(&plan), "bdacef");
    let actions: Vec<RebaseAction> = plan.steps.iter().map(|step| step.action).collect();
    use RebaseAction::{Pick, Squash};
    assert_eq!(actions, [Pick, Pick, Squash, Squash, Pick, Pick]);
    assert_eq!(plan.group_message(4), "e\n\nc\n\na");
    let moved: Vec<usize> = (0..6).map(|row| plan.moved_down(row)).collect();
    assert_eq!(moved, [0, 0, 2, 1, 0, 0]);
    assert!(plan.problems().is_empty());
}

#[test]
fn neighbours_are_joined_without_moving() {
    let mut plan = plan();
    plan.gather(&ids(&["b", "c"]), RebaseAction::Fixup);
    assert_eq!(names(&plan), "abcdef");
    assert_eq!(plan.steps[1].action, RebaseAction::Fixup);
    assert_eq!(plan.steps[2].action, RebaseAction::Pick);
    assert_eq!(plan.group_message(2), "c");
    assert_eq!(plan.moved_down(1), 0);
}

#[test]
fn dropped_commits_stay_in_place() {
    let mut plan = plan();
    plan.gather(&ids(&["f", "b"]), RebaseAction::Drop);
    assert_eq!(names(&plan), "abcdef");
    assert_eq!(plan.summary().dropped, 2);
    plan.gather(&ids(&["a", "b", "c", "d", "e", "f"]), RebaseAction::Drop);
    assert_eq!(plan.problems(), [PlanProblem::Empty]);
    plan.gather(&ids(&["unknown"]), RebaseAction::Squash);
    assert_eq!(names(&plan), "abcdef");
}

#[test]
fn the_outcome_is_what_is_left_newest_first() {
    let mut plan = plan();
    plan.set_action(0, RebaseAction::Fixup);
    plan.set_action(1, RebaseAction::Drop);
    plan.set_action(2, RebaseAction::Squash);
    plan.set_action(4, RebaseAction::Reword);
    plan.set_message(4, "Add the login form\n\nIn full.\n".into());
    // Nothing under it to join: it is not left.
    plan.set_action(5, RebaseAction::Fixup);
    let left = plan.outcome();
    let left: Vec<_> = left
        .iter()
        .map(|kept| (kept.root, &kept.joined[..], &*kept.title, kept.is_reworded))
        .collect();
    assert_eq!(
        left,
        [
            (3, &[2, 0][..], "d", false),
            (4, &[][..], "Add the login form", true)
        ]
    );
}

#[test]
fn two_neighbours_that_changed_places_are_told() {
    let mut moved = plan();
    assert_eq!(moved.swapped(), None);
    moved.move_up(2);
    assert_eq!(moved.swapped(), Some(1));
    moved.set_action(0, RebaseAction::Drop);
    assert_eq!(moved.swapped(), None);
    let mut further = plan();
    further.move_to(2, 0);
    assert_eq!(further.swapped(), None);
}
