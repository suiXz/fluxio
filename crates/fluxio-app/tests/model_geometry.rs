use fluxio_app::model::geometry::{Dotted, Metrics, Pt, Stroke, corner, lane_x, row_strokes};
use fluxio_core::{GraphRow, Segment};

fn pts(v: &[(f32, f32)]) -> Vec<Pt> {
    v.iter().map(|&(x, y)| Pt { x, y }).collect()
}

fn row(lane: usize, incoming: bool, outgoing: bool, segments: Vec<Segment>) -> GraphRow {
    GraphRow {
        lane,
        has_incoming: incoming,
        has_outgoing: outgoing,
        segments,
    }
}

fn stroke(lane: usize, points: &[(f32, f32)], rounded: bool) -> Stroke {
    Stroke {
        lane,
        points: pts(points),
        rounded,
        dotted: false,
    }
}

fn strokes_of(row: &GraphRow) -> Vec<Stroke> {
    row_strokes(row, &Metrics::default(), &Dotted::default())
}

#[test]
fn lanes_are_centred_in_their_column() {
    let m = Metrics::default();
    assert_eq!((lane_x(0, &m), lane_x(2, &m)), (9.0, 45.0));
}

#[test]
fn through_lane_is_vertical() {
    assert_eq!(
        strokes_of(&row(0, true, true, vec![Segment::Through { lane: 1 }])),
        vec![
            stroke(0, &[(9., 0.), (9., 15.)], false),
            stroke(1, &[(27., 0.), (27., 30.)], false),
            stroke(0, &[(9., 15.), (9., 30.)], false),
        ]
    );
}

#[test]
fn joining_lane_turns_into_the_node() {
    assert_eq!(
        strokes_of(&row(
            0,
            false,
            false,
            vec![Segment::ToNode { from_lane: 2 }]
        )),
        vec![stroke(2, &[(45., 0.), (45., 15.), (9., 15.)], true)]
    );
}

#[test]
fn merge_parent_leaves_the_node_then_goes_down() {
    assert_eq!(
        strokes_of(&row(
            0,
            false,
            false,
            vec![Segment::FromNode { to_lane: 1 }]
        )),
        vec![stroke(1, &[(9., 15.), (27., 15.), (27., 30.)], true)]
    );
}

#[test]
fn stash_link_parts_are_dotted() {
    let segments = vec![
        Segment::Through { lane: 1 },
        Segment::ToNode { from_lane: 2 },
        Segment::Through { lane: 3 },
    ];
    let dotted = Dotted {
        outgoing: true,
        lanes: vec![1, 2],
    };
    let flags: Vec<(usize, bool)> =
        row_strokes(&row(0, true, true, segments), &Metrics::default(), &dotted)
            .iter()
            .map(|s| (s.lane, s.dotted))
            .collect();
    assert_eq!(
        flags,
        [(0, false), (1, true), (2, true), (3, false), (0, true)]
    );

    let arriving = Dotted {
        outgoing: false,
        lanes: vec![0],
    };
    let flags: Vec<bool> = row_strokes(&row(0, true, true, vec![]), &Metrics::default(), &arriving)
        .iter()
        .map(|s| s.dotted)
        .collect();
    assert_eq!(flags, [true, false]);
}

#[test]
fn corners_are_wide() {
    let p = |x, y| Pt { x, y };
    assert_eq!(Metrics::default().corner_radius, 10.0);
    assert_eq!(
        corner(p(45., 0.), p(45., 15.), p(9., 15.), 10.),
        (p(45., 5.), p(35., 15.))
    );
    // The shorter leg caps the radius on both legs, so the curve stays symmetric.
    assert_eq!(
        corner(p(27., 0.), p(27., 15.), p(21., 15.), 10.),
        (p(27., 9.), p(21., 15.))
    );
}
