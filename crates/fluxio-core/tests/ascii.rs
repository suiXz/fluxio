use fluxio_core::{GraphRow, Segment, render_ascii};

fn row(lane: usize, segments: Vec<Segment>) -> GraphRow {
    GraphRow {
        lane,
        has_incoming: false,
        has_outgoing: false,
        segments,
    }
}

#[test]
fn renders_single_node() {
    assert_eq!(render_ascii(&[row(0, vec![])], &["a"]), "*  a\n");
}

#[test]
fn renders_fork_and_join() {
    let rows = [
        row(0, vec![Segment::FromNode { to_lane: 1 }]),
        row(1, vec![Segment::Through { lane: 0 }]),
        row(0, vec![Segment::ToNode { from_lane: 1 }]),
        row(0, vec![]),
    ];
    assert_eq!(
        render_ascii(&rows, &["m", "f", "b", "a"]),
        "*-.  m\n| *  f\n*-'  b\n*    a\n"
    );
}

#[test]
fn renders_crossing_as_plus() {
    let rows = [row(
        0,
        vec![
            Segment::Through { lane: 1 },
            Segment::FromNode { to_lane: 2 },
        ],
    )];
    assert_eq!(render_ascii(&rows, &["m"]), "*-+-.  m\n");
}

#[test]
fn join_onto_a_passing_lane_shows_the_endpoint() {
    let rows = [row(
        1,
        vec![
            Segment::Through { lane: 0 },
            Segment::FromNode { to_lane: 0 },
        ],
    )];
    assert_eq!(render_ascii(&rows, &["m"]), ".-*  m\n");
}

#[test]
fn width_counts_node_and_segments() {
    assert_eq!(row(0, vec![]).width(), 1);
    assert_eq!(row(1, vec![Segment::Through { lane: 3 }]).width(), 4);
}

#[test]
#[should_panic]
fn mismatched_labels_panic() {
    render_ascii(&[row(0, vec![])], &[]);
}
