/// A line piece drawn in one row of the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Segment {
    /// top(lane) -> bottom(lane): the lane passes this row.
    Through { lane: usize },
    /// top(from_lane) -> node: another lane joins the node here.
    ToNode { from_lane: usize },
    /// node -> bottom(to_lane): edge to an extra parent.
    FromNode { to_lane: usize },
}

impl Segment {
    pub(super) fn lane(self) -> usize {
        match self {
            Segment::Through { lane } => lane,
            Segment::ToNode { from_lane } => from_lane,
            Segment::FromNode { to_lane } => to_lane,
        }
    }
}

/// Geometry of one commit row; colors are derived from lane indices by the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: usize,
    pub has_incoming: bool,
    pub has_outgoing: bool,
    pub segments: Vec<Segment>,
}

impl GraphRow {
    /// 1 + highest lane used by the node or a segment.
    pub fn width(&self) -> usize {
        self.segments
            .iter()
            .map(|s| s.lane())
            .chain(std::iter::once(self.lane))
            .max()
            .unwrap_or(0)
            + 1
    }
}
