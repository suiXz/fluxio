//! The themes to choose from, each shown by a small picture of the window.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Bounds, FontWeight, Hsla, PathBuilder, Pixels, TestSupportExt, Window, canvas,
    div, point, prelude::*, px,
};
use rust_i18n::t;

use super::form::marked;
use super::theme::{Preview, change_skin, preview, rgb_hex, skin};
use super::zoomed;
use crate::model::skin::Skin;
use crate::settings::SkinName;

const PICTURE_HEIGHT: f32 = 104.0;
const HEADER_HEIGHT: f32 = 14.0;
/// The commits of the picture, as parts of its size: the lane, then the place.
const COMMITS: [(usize, f32, f32); 4] = [
    (0, 0.36, 0.30),
    (1, 0.42, 0.46),
    (1, 0.42, 0.62),
    (0, 0.36, 0.78),
];

/// The themes side by side; a click shows and saves one.
pub fn themes(cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, line, ring) = (theme.muted_foreground, theme.border, theme.ring);
    let card = theme.foreground.opacity(0.045);
    let radius = skin(cx).card_radius;
    let cards = SkinName::ALL.map(|name| {
        let look = name.skin();
        let selected = look == skin(cx);
        let note = t!(format!("settings.theme.{}", name.code())).into_owned();
        div()
            .id(("theme", name as usize))
            .test_support()
            .aria_label(marked(look.name, selected))
            .flex_1()
            .min_w_0()
            .p(zoomed(6.))
            .rounded(zoomed(radius))
            .border_2()
            .border_color(if selected { ring } else { line })
            .bg(card)
            .cursor_pointer()
            .on_click(move |_, _, cx| change_skin(name, cx))
            .children(preview(look, theme.is_dark()).map(|colors| picture(look, colors, cx)))
            .child(
                div()
                    .px_1()
                    .pt_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(look.name),
            )
            .child(div().px_1().pb_1().text_xs().text_color(muted).child(note))
    });
    div().flex().gap_3().children(cards).into_any_element()
}

/// The frame, the graph and the right panel, with the shapes and colors of the theme.
fn picture(look: &'static Skin, colors: Preview, cx: &App) -> AnyElement {
    let dark = cx.theme().is_dark();
    let Preview {
        frame,
        page,
        panel,
        line,
        selection,
    } = colors;
    let gap = look.panel_gap * 0.5;
    let header = look.vivid.map(|vivid| rgb_hex(vivid.fill));
    div()
        .h(zoomed(PICTURE_HEIGHT))
        .overflow_hidden()
        .rounded(zoomed(look.card_radius * 0.6))
        .bg(frame)
        .relative()
        .children(header.map(|fill| div().h(zoomed(HEADER_HEIGHT)).w_full().bg(fill)))
        .child(
            div()
                .absolute()
                .left(gpui_kit::relative(0.24))
                .top(zoomed(HEADER_HEIGHT))
                .right(zoomed(look.gutter * 0.5))
                .bottom(zoomed(look.gutter * 0.5))
                .rounded(zoomed(look.pane_radius * 0.5))
                .overflow_hidden()
                .border_1()
                .border_color(line)
                .bg(page)
                .flex()
                .justify_end()
                .child(
                    div()
                        .w(gpui_kit::relative(0.3))
                        .m(zoomed(gap))
                        .rounded(zoomed(look.panel_radius * 0.5))
                        .when(gap == 0.0, |panel| panel.border_l_1().border_color(line))
                        .bg(panel),
                ),
        )
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let lanes = [0, 1].map(|lane| rgb_hex(look.lanes.color(lane, dark)));
                    paint_graph(look, bounds, selection, lanes, window);
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

fn paint_graph(
    look: &Skin,
    bounds: Bounds<Pixels>,
    selection: Hsla,
    lanes: [Hsla; 2],
    window: &mut Window,
) {
    let scale = bounds.size.height / px(PICTURE_HEIGHT);
    let at = |x: f32, y: f32| {
        point(
            bounds.left() + bounds.size.width * x,
            bounds.top() + bounds.size.height * y,
        )
    };
    let row = px(10. * scale);
    let half = point(px(0.), row / 2.);
    let first = COMMITS[0].2;
    if look.has_bands() {
        for (lane, x, y) in COMMITS {
            let opacity = match y == first {
                true => look.selected_band_opacity,
                false => look.band_opacity,
            };
            let band = Bounds::from_corners(at(x, y) - half, at(0.66, y) + half);
            let color = lanes[lane].opacity(opacity);
            window.paint_quad(gpui_kit::fill(band, color).corner_radii(row / 2.));
        }
    } else {
        let selected = Bounds::from_corners(at(0.29, first) - half, at(0.64, first) + half);
        let radius = px(look.row_radius * 0.4);
        window.paint_quad(gpui_kit::fill(selected, selection).corner_radii(radius));
    }
    let stroke = |lane: usize, points: &[(f32, f32)], window: &mut Window| {
        let mut path = PathBuilder::stroke(px(look.line_width * scale));
        for (i, (x, y)) in points.iter().enumerate() {
            match i {
                0 => path.move_to(at(*x, *y)),
                _ => path.line_to(at(*x, *y)),
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, lanes[lane]);
        }
    };
    stroke(0, &[(0.36, 0.30), (0.36, 0.78)], window);
    stroke(
        1,
        &[(0.36, 0.38), (0.42, 0.46), (0.42, 0.62), (0.36, 0.70)],
        window,
    );
    let radius = px(look.node * 0.16 * scale);
    for (lane, x, y) in COMMITS {
        let corner = point(radius, radius);
        let dot = Bounds::from_corners(at(x, y) - corner, at(x, y) + corner);
        window.paint_quad(gpui_kit::fill(dot, lanes[lane]).corner_radii(radius));
    }
}
