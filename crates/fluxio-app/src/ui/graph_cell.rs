use fluxio_core::GraphRow;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::{
    App, Bounds, Hsla, PathBuilder, Pixels, Point, TestSupportExt, Window, canvas, div, point,
    prelude::*, px,
};

use super::commit_list::DIMMED;
use super::icons;
use super::theme::rgb_hex;
use crate::model::geometry::{Dotted, Metrics, Pt, Stroke, corner, lane_x, row_strokes};
use crate::model::palette::lane_color;

const LINE_WIDTH: f32 = 2.0;
/// Widest node.
pub(super) const AVATAR: f32 = 22.0;
const MERGE_DOT: f32 = 10.0;
const STASH_BOX: f32 = 18.0;
const STASH_ICON: f32 = 12.0;
/// Dash then gap of a stash link; 30 px rows hold a whole number of them.
const DOTS: [f32; 2] = [2.0, 3.0];
const BAND_OPACITY: f32 = 0.15;
const LABEL_LINK_OPACITY: f32 = 0.6;

/// How the commit's node is drawn.
pub enum NodeStyle {
    Initials(String),
    MergeDot,
    Stash,
    /// Uncommitted changes.
    Working,
}

impl NodeStyle {
    fn label(&self) -> String {
        match self {
            NodeStyle::Initials(initials) => initials.clone(),
            NodeStyle::MergeDot => "merge".into(),
            NodeStyle::Stash => "stash".into(),
            NodeStyle::Working => "working".into(),
        }
    }

    fn size(&self) -> f32 {
        match self {
            NodeStyle::Initials(_) | NodeStyle::Working => AVATAR,
            NodeStyle::MergeDot => MERGE_DOT,
            NodeStyle::Stash => STASH_BOX,
        }
    }
}

/// What a row's graph cell shows on top of its lanes.
pub struct CellContent {
    pub node: NodeStyle,
    pub dotted: Dotted,
    /// The row has a ref label, linked to the node by a thin line.
    pub labelled: bool,
    /// A search did not find the commit: its node steps back, not its lanes.
    pub dimmed: bool,
}

pub fn lane_hsla(lane: usize, dark: bool) -> Hsla {
    rgb_hex(lane_color(lane, dark))
}

/// Graph cell of one row: lane lines, the colored band and the node.
pub fn graph_cell(
    row_ix: usize,
    row: &GraphRow,
    content: CellContent,
    metrics: Metrics,
    width: f32,
    cx: &App,
) -> impl IntoElement {
    let CellContent {
        node,
        dotted,
        labelled,
        dimmed,
    } = content;
    let strokes = row_strokes(row, &metrics, &dotted);
    let node_x = lane_x(row.lane, &metrics);
    let mid = metrics.row_height / 2.0;
    let dark = cx.theme().is_dark();
    let color = lane_hsla(row.lane, dark);
    let background = cx.theme().background;

    // Nodes keep a fixed size and do not shrink with narrow lanes.
    let zoom = metrics.zoom;
    let node_size = node.size() * zoom;
    let node_element = match &node {
        NodeStyle::Initials(initials) => div()
            .size(px(node_size))
            .rounded_full()
            .border_2()
            .border_color(color)
            .bg(background)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9. * zoom))
            .child(initials.clone()),
        NodeStyle::MergeDot => div().size(px(node_size)).rounded_full().bg(color),
        NodeStyle::Working => div()
            .size(px(node_size))
            .rounded_full()
            .border_2()
            .border_dashed()
            .border_color(color)
            .bg(background),
        NodeStyle::Stash => div()
            .size(px(node_size))
            .border_1()
            .border_dashed()
            .border_color(color)
            .bg(background)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div().id(("stash-icon", row_ix)).test_support().child(
                    Icon::new(icons::STASH)
                        .size(px(STASH_ICON * zoom))
                        .text_color(color),
                ),
            ),
    };

    div()
        .id(("graph-cell", row_ix))
        .test_support()
        .relative()
        .overflow_hidden()
        .w(px(width))
        .h(px(metrics.row_height))
        .flex_none()
        .child(
            div()
                .absolute()
                .left(px(node_x))
                .top(px(mid - (AVATAR / 2.0 - 2.0) * zoom))
                .h(px((AVATAR - 4.0) * zoom))
                .right_0()
                .bg(color.opacity(BAND_OPACITY)),
        )
        .when(labelled, |cell| {
            cell.child(
                div()
                    .id(("label-link", row_ix))
                    .test_support()
                    .absolute()
                    .left_0()
                    .top(px(mid - 0.5))
                    .w(px(node_x))
                    .h(px(1.))
                    .bg(color.opacity(LABEL_LINK_OPACITY)),
            )
        })
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    for stroke in &strokes {
                        paint_stroke(window, bounds, stroke, &metrics, dark);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .id(("graph-node", row_ix))
                .test_support()
                .aria_label(node.label())
                .absolute()
                .left(px(node_x - node_size / 2.0))
                .top(px(mid - node_size / 2.0))
                // Hides the lane that would show through.
                .when(dimmed, |node| node.rounded_full().bg(background))
                .child(
                    div()
                        .when(dimmed, |node| node.opacity(DIMMED))
                        .child(node_element),
                ),
        )
}

fn paint_stroke(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    stroke: &Stroke,
    metrics: &Metrics,
    dark: bool,
) {
    let at =
        |p: Pt| -> Point<Pixels> { point(bounds.origin.x + px(p.x), bounds.origin.y + px(p.y)) };
    let mut path = PathBuilder::stroke(px(LINE_WIDTH * metrics.zoom));
    if stroke.dotted {
        path = path.dash_array(&DOTS.map(|length| px(length * metrics.zoom)));
    }
    match stroke.points.as_slice() {
        [from, bend, to] if stroke.rounded => {
            let (before, after) = corner(*from, *bend, *to, metrics.corner_radius);
            path.move_to(at(*from));
            path.line_to(at(before));
            path.curve_to(at(after), at(*bend));
            path.line_to(at(*to));
        }
        [first, rest @ ..] => {
            path.move_to(at(*first));
            for p in rest {
                path.line_to(at(*p));
            }
        }
        [] => return,
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, lane_hsla(stroke.lane, dark));
    }
}
