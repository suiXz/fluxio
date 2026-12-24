//! What fits in the graph column: every lane, or the first ones and a pile for the others.

use super::geometry::{Metrics, lane_x};
use super::skin::Skin;

/// Space between the edges of the column and its lanes.
const PADDING: f32 = 6.0;
/// Space around the nodes of the pile.
const PILE_PADDING: f32 = 5.0;
/// Room for the title of the column in every language, while its width is not chosen.
const MIN_FIRST_WIDTH: f32 = 56.0;
/// The graph leaves room for the messages, while its width is not chosen.
const MAX_FIRST_WIDTH: f32 = 300.0;

/// The nodes of the lanes that do not fit, one above the other at the right edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pile {
    /// Where the pile starts: no line goes further.
    pub edge: f32,
    /// Center of its nodes.
    pub center: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphColumn {
    pub metrics: Metrics,
    pub width: f32,
    pub pile: Option<Pile>,
}

impl GraphColumn {
    /// The column for `lanes` lanes, as wide as the user `chose` or as its lanes need, within `room`.
    pub fn fit(lanes: usize, skin: &Skin, chosen: Option<f32>, room: f32) -> Self {
        let metrics = Metrics {
            row_height: skin.commit_row,
            lane_width: skin.lane_width,
            margin: PADDING + ((skin.node - skin.lane_width) / 2.0).max(0.0),
            ..Metrics::default()
        };
        let last_lane = lane_x(lanes.max(1) - 1, &metrics);
        let width = match chosen {
            Some(width) => width,
            None => {
                let every_lane = last_lane + lane_x(0, &metrics);
                every_lane.clamp(MIN_FIRST_WIDTH, MAX_FIRST_WIDTH)
            }
        };
        let width = width.min(room).max(Self::min_width(skin));
        let half_pile = skin.node / 2.0 + PILE_PADDING;
        let center = width - half_pile;
        let pile = (last_lane > center).then_some(Pile {
            edge: center - half_pile,
            center,
        });
        Self {
            metrics,
            width,
            pile,
        }
    }

    /// Narrowest column: the pile alone, where the first lane is.
    pub fn min_width(skin: &Skin) -> f32 {
        let first_lane = PADDING + skin.lane_width.max(skin.node) / 2.0;
        first_lane + skin.node / 2.0 + PILE_PADDING
    }

    pub fn scaled(self, zoom: f32) -> Self {
        Self {
            metrics: self.metrics.scaled(zoom),
            width: self.width * zoom,
            pile: self.pile.map(|pile| Pile {
                edge: pile.edge * zoom,
                center: pile.center * zoom,
            }),
        }
    }

    /// Center of a node: on its lane, or on the pile when its lane is further.
    pub fn node_x(&self, lane: usize) -> f32 {
        let x = lane_x(lane, &self.metrics);
        self.pile.map_or(x, |pile| x.min(pile.center))
    }

    /// Where the lines stop.
    pub fn lines_end(&self) -> f32 {
        self.pile.map_or(self.width, |pile| pile.edge.max(0.0))
    }
}
