use fluxio_core::GraphRow;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::{
    App, Bounds, FontWeight, Hsla, PathBuilder, Pixels, Point, TestSupportExt, Window, black,
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};

use super::commit_list::DIMMED;
use super::icons;
use super::theme::{lane_hsla, skin};
use crate::model::geometry::{Dotted, Metrics, Pt, Stroke, corner, lane_x, row_strokes};
use crate::model::graph_column::{GraphColumn, Pile};
use crate::model::skin::Skin;

const MERGE_DOT: f32 = 10.0;
const STASH_BOX: f32 = 18.0;
const STASH_RADIUS: f32 = 6.0;
const STASH_ICON: f32 = 12.0;
/// Dash of a stash link, and about how far the next one starts.
const DASH: f32 = 2.0;
const DASH_STEP: f32 = 5.0;
/// Shadow of the pile on the lanes it covers.
const SHADOW: f32 = 12.0;
const SHADOW_ON_DARK: f32 = 0.4;
const SHADOW_ON_LIGHT: f32 = 0.12;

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

    fn size(&self, skin: &Skin) -> f32 {
        match self {
            NodeStyle::Initials(_) | NodeStyle::Working => skin.node,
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

/// Dash then gap of a stash link: every row holds a whole number of them, so rows join up.
fn dashes(row_height: f32) -> [f32; 2] {
    let step = row_height / (row_height / DASH_STEP).round();
    [DASH, step - DASH]
}

/// Graph cell of one row: lane lines, the colored band and the node.
pub fn graph_cell(
    row_ix: usize,
    row: &GraphRow,
    content: CellContent,
    column: GraphColumn,
    cx: &App,
) -> impl IntoElement {
    let CellContent {
        node,
        dotted,
        labelled,
        dimmed,
    } = content;
    let GraphColumn {
        metrics,
        width,
        pile,
    } = column;
    let strokes = row_strokes(row, &metrics, &dotted);
    let node_x = column.node_x(row.lane);
    let mid = metrics.row_height / 2.0;
    let skin = skin(cx);
    let color = lane_hsla(row.lane, cx);
    let background = cx.theme().background;

    // Nodes keep a fixed size and do not shrink with narrow lanes.
    let zoom = metrics.zoom;
    let node_size = node.size(skin) * zoom;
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
            .font_weight(FontWeight::SEMIBOLD)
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
            .rounded(px(STASH_RADIUS * zoom))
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
        .when(skin.band_opacity > 0.0, |cell| {
            cell.child(
                div()
                    .absolute()
                    .left(px(node_x))
                    .top(px(mid - (skin.node / 2.0 - 2.0) * zoom))
                    .h(px((skin.node - 4.0) * zoom))
                    .right_0()
                    .bg(color.opacity(skin.band_opacity)),
            )
        })
        .when(labelled && skin.link_opacity > 0.0, |cell| {
            cell.child(
                div()
                    .id(("label-link", row_ix))
                    .test_support()
                    .absolute()
                    .left_0()
                    .top(px(mid - 0.5))
                    .w(px(node_x))
                    .h(px(1.))
                    .bg(color.opacity(skin.link_opacity)),
            )
        })
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(column.lines_end()))
                .h_full()
                .overflow_hidden()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, cx| {
                            for stroke in &strokes {
                                let color = lane_hsla(stroke.lane, cx);
                                paint_stroke(window, bounds, stroke, &metrics, skin, color);
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        // Without a lane left beside it, the pile covers nothing.
        .children(
            pile.filter(|pile| pile.edge > lane_x(0, &metrics))
                .map(|pile| pile_shadow(row_ix, pile, zoom, cx)),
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

/// Shows that the pile is above the lanes, which go on under it.
fn pile_shadow(row_ix: usize, pile: Pile, zoom: f32, cx: &App) -> impl IntoElement {
    let strength = match cx.theme().is_dark() {
        true => SHADOW_ON_DARK,
        false => SHADOW_ON_LIGHT,
    };
    div()
        .id(("graph-pile", row_ix))
        .test_support()
        .absolute()
        .top_0()
        .left(px(pile.edge - SHADOW * zoom))
        .w(px(SHADOW * zoom))
        .h_full()
        .bg(linear_gradient(
            90.,
            linear_color_stop(black().opacity(0.), 0.),
            linear_color_stop(black().opacity(strength), 1.),
        ))
}

fn paint_stroke(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    stroke: &Stroke,
    metrics: &Metrics,
    skin: &Skin,
    color: Hsla,
) {
    let at =
        |p: Pt| -> Point<Pixels> { point(bounds.origin.x + px(p.x), bounds.origin.y + px(p.y)) };
    let mut path = PathBuilder::stroke(px(skin.line_width * metrics.zoom));
    if stroke.dotted {
        path = path.dash_array(&dashes(skin.commit_row).map(|length| px(length * metrics.zoom)));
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
        window.paint_path(path, color);
    }
}
