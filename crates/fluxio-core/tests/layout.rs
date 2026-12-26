use fluxio_core::{CommitId, GraphBuilder, GraphRow, render_ascii};

fn draw(history: &[(&str, &[&str])], head: Option<&str>) -> String {
    let head = head.map(CommitId::new);
    let mut builder = GraphBuilder::new(head.as_ref());
    let rows: Vec<GraphRow> = history
        .iter()
        .map(|(id, parents)| {
            let parents: Vec<CommitId> = parents.iter().map(|p| CommitId::new(*p)).collect();
            builder.push(&CommitId::new(*id), &parents)
        })
        .collect();
    let labels: Vec<&str> = history.iter().map(|(id, _)| *id).collect();
    render_ascii(&rows, &labels)
}

#[test]
fn linear_history_stays_in_lane_zero() {
    assert_eq!(
        draw(&[("c", &["b"]), ("b", &["a"]), ("a", &[])], None),
        "*  c\n*  b\n*  a\n"
    );
}

#[test]
fn branch_and_merge() {
    let h: [(&str, &[&str]); 4] = [("m", &["b", "f"]), ("f", &["b"]), ("b", &["a"]), ("a", &[])];
    assert_eq!(draw(&h, None), "*-.  m\n| *  f\n*-'  b\n*    a\n");
}

#[test]
fn head_branch_stays_in_lane_zero() {
    let h: [(&str, &[&str]); 3] = [("x", &["a"]), ("b", &["a"]), ("a", &[])];
    assert_eq!(draw(&h, Some("b")), "  *  x\n* |  b\n*-'  a\n");
    assert_eq!(draw(&h, None), "*    x\n| *  b\n*-'  a\n");
}

fn draw_pinned(history: &[(&str, &[&str])], pinned: &str, head: &str) -> String {
    let mut builder = GraphBuilder::pinned(&CommitId::new(pinned), Some(&CommitId::new(head)));
    let mut row = |id: &str, parents: &[&str]| {
        let parents: Vec<CommitId> = parents.iter().map(|p| CommitId::new(*p)).collect();
        builder.push(&CommitId::new(id), &parents)
    };
    let rows: Vec<GraphRow> = history.iter().map(|(id, p)| row(id, p)).collect();
    let labels: Vec<&str> = history.iter().map(|(id, _)| *id).collect();
    render_ascii(&rows, &labels)
}

#[test]
fn a_pinned_branch_and_its_first_parents_keep_lane_zero() {
    // `h` is checked out; `x` starts from the tip of the pinned branch.
    let h: [(&str, &[&str]); 6] = [
        ("h", &["b"]),
        ("x", &["p"]),
        ("p", &["o"]),
        ("o", &["b"]),
        ("b", &["a"]),
        ("a", &[]),
    ];
    assert_eq!(
        draw_pinned(&h, "p", "h"),
        "  *    h\n  | *  x\n*-+-'  p\n* |    o\n*-'    b\n*      a\n"
    );
}

#[test]
fn a_pinned_branch_that_is_checked_out_is_drawn_as_before() {
    let h: [(&str, &[&str]); 4] = [("x", &["a"]), ("s", &["b"]), ("b", &["a"]), ("a", &[])];
    assert_eq!(draw_pinned(&h, "b", "b"), draw(&h, Some("b")));
}

#[test]
fn octopus_merge_opens_one_lane_per_extra_parent() {
    let h: [(&str, &[&str]); 4] = [
        ("m", &["a", "b", "c"]),
        ("c", &["a"]),
        ("b", &["a"]),
        ("a", &[]),
    ];
    assert_eq!(draw(&h, None), "*-.-.  m\n| | *  c\n| * |  b\n*-'-'  a\n");
}

#[test]
fn freed_lane_is_not_reused_in_the_same_row() {
    let h: [(&str, &[&str]); 5] = [
        ("m2", &["m1", "f2"]),
        ("f2", &["m1"]),
        ("m1", &["m0", "f1"]),
        ("f1", &["m0"]),
        ("m0", &[]),
    ];
    assert_eq!(
        draw(&h, None),
        "*-.    m2\n| *    f2\n*-'-.  m1\n|   *  f1\n*---'  m0\n"
    );
}

#[test]
fn merge_parent_already_expected_joins_existing_lane() {
    let h: [(&str, &[&str]); 4] = [("x", &["a"]), ("m", &["b", "a"]), ("b", &["a"]), ("a", &[])];
    assert_eq!(draw(&h, None), "*    x\n.-*  m\n| *  b\n*-'  a\n");
}

#[test]
fn missing_parent_keeps_lane_open() {
    assert_eq!(
        draw(&[("b", &["zz"]), ("a", &[])], None),
        "*    b\n| *  a\n"
    );
}

#[test]
fn sequential_feature_branches_reuse_lanes() {
    let id = CommitId::new;
    let mut builder = GraphBuilder::new(None);
    let mut rows = Vec::new();
    for k in (1..=100).rev() {
        let (m, prev) = (format!("m{k}"), format!("m{}", k - 1));
        let (f2, f1) = (format!("f{k}_2"), format!("f{k}_1"));
        rows.push(builder.push(&id(m), &[id(prev.clone()), id(f2.clone())]));
        rows.push(builder.push(&id(f2), &[id(f1.clone())]));
        rows.push(builder.push(&id(f1), &[id(prev)]));
    }
    rows.push(builder.push(&CommitId::new("m0"), &[]));
    assert!(rows.iter().map(GraphRow::width).max().unwrap() <= 3);
}

#[test]
fn tip_on_head_takes_the_head_lane() {
    let h: [(&str, &[&str]); 3] = [("s", &["b"]), ("b", &["a"]), ("a", &[])];
    assert_eq!(draw(&h, Some("b")), "*  s\n*  b\n*  a\n");
}

#[test]
fn lane_of_a_root_waits_a_row_before_reuse() {
    let h: [(&str, &[&str]); 4] = [("m", &["a"]), ("o", &[]), ("t", &["a"]), ("a", &[])];
    assert_eq!(draw(&h, None), "*      m\n| *    o\n|   *  t\n*---'  a\n");
}

#[test]
fn lane_joined_into_a_node_is_reused_next_row() {
    let h: [(&str, &[&str]); 5] = [
        ("x", &["b"]),
        ("y", &["b"]),
        ("b", &["a"]),
        ("t", &["a"]),
        ("a", &[]),
    ];
    assert_eq!(draw(&h, None), "*    x\n| *  y\n*-'  b\n| *  t\n*-'  a\n");
}
