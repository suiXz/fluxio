use fluxio_core::{GraphRow, Segment};

use super::snapshot::BranchLine;

/// Sizes of the graph column, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub row_height: f32,
    pub lane_width: f32,
    pub corner_radius: f32,
    /// Space on both sides of the lanes, so that a node wider than its lane is not cut.
    pub margin: f32,
    /// What the fixed sizes, such as nodes and lines, are multiplied by.
    pub zoom: f32,
}

impl Metrics {
    pub fn scaled(self, zoom: f32) -> Self {
        Self {
            row_height: self.row_height * zoom,
            lane_width: self.lane_width * zoom,
            corner_radius: self.corner_radius * zoom,
            margin: self.margin * zoom,
            zoom: self.zoom * zoom,
        }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            row_height: 30.0,
            lane_width: 18.0,
            corner_radius: 10.0,
            margin: 0.0,
            zoom: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

/// Polyline in one lane color; `rounded` asks the painter to round its corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub lane: usize,
    pub points: Vec<Pt>,
    pub rounded: bool,
    pub dotted: bool,
}

impl Stroke {
    /// Whether it belongs to `line`, a branch brought out, in this row.
    pub fn is_of(&self, line: &BranchLine, row: usize) -> bool {
        let first = line.rows.first().copied().unwrap_or(line.end);
        // What comes from above the tip is another branch, started from it.
        let above = row == first && self.points.first().is_some_and(|p| p.y == 0.0);
        self.lane == line.lane && (first..=line.end).contains(&row) && !above
    }
}

/// Parts of a row drawn dotted because they link a stash to its base commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dotted {
    /// The node's line down: the row is a stash.
    pub outgoing: bool,
    /// Lanes coming from a stash above: their through line, their join, or the node's entry.
    pub lanes: Vec<usize>,
}

pub fn lane_x(lane: usize, m: &Metrics) -> f32 {
    m.margin + m.lane_width * lane as f32 + m.lane_width / 2.0
}

/// Where a rounded corner starts and ends on its two legs; the shorter leg caps the radius.
pub fn corner(from: Pt, corner: Pt, to: Pt, radius: f32) -> (Pt, Pt) {
    let r = radius.min(distance(from, corner)).min(distance(corner, to));
    (toward(corner, from, r), toward(corner, to, r))
}

fn distance(a: Pt, b: Pt) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// Point at `d` from `from` toward `to`.
fn toward(from: Pt, to: Pt, d: f32) -> Pt {
    let length = distance(from, to);
    if length == 0.0 {
        return from;
    }
    Pt {
        x: from.x + (to.x - from.x) / length * d,
        y: from.y + (to.y - from.y) / length * d,
    }
}

/// Lines of one row: node entry, then each segment in order, then node exit.
pub fn row_strokes(row: &GraphRow, m: &Metrics, dotted: &Dotted) -> Vec<Stroke> {
    let (top, mid, bottom) = (0.0, m.row_height / 2.0, m.row_height);
    let node = lane_x(row.lane, m);
    let pt = |x, y| Pt { x, y };
    let from_stash = |lane| dotted.lanes.contains(&lane);
    let line = |lane, points| Stroke {
        lane,
        points,
        rounded: false,
        dotted: from_stash(lane),
    };
    let curve = |lane, points| Stroke {
        lane,
        points,
        rounded: true,
        dotted: from_stash(lane),
    };

    let mut strokes = Vec::with_capacity(row.segments.len() + 2);
    if row.has_incoming {
        strokes.push(line(row.lane, vec![pt(node, top), pt(node, mid)]));
    }
    for segment in &row.segments {
        strokes.push(match *segment {
            Segment::Through { lane } => {
                let x = lane_x(lane, m);
                line(lane, vec![pt(x, top), pt(x, bottom)])
            }
            Segment::ToNode { from_lane } => {
                let x = lane_x(from_lane, m);
                curve(from_lane, vec![pt(x, top), pt(x, mid), pt(node, mid)])
            }
            Segment::FromNode { to_lane } => {
                let x = lane_x(to_lane, m);
                Stroke {
                    dotted: false,
                    ..curve(to_lane, vec![pt(node, mid), pt(x, mid), pt(x, bottom)])
                }
            }
        });
    }
    if row.has_outgoing {
        strokes.push(Stroke {
            dotted: dotted.outgoing,
            ..line(row.lane, vec![pt(node, mid), pt(node, bottom)])
        });
    }
    strokes
}
