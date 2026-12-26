//! What stands before a choice: a box to tick, or the round mark of one choice among several.

use std::fmt;

use gpui_kit::component::{ActiveTheme, Icon, IconName, Theme};
use gpui_kit::{App, Div, IntoElement, RenderOnce, Window, div, prelude::*, px};

use super::zoomed;

/// Side of a box, like the ones of GPUI Kit.
const SIDE: f32 = 16.;
const SIGN: f32 = 12.;
const DOT: f32 = 6.;
/// Corners of a box, unless the theme has sharper ones.
const CORNER: f32 = 4.;

/// Drawn with the colors of the theme; written as a character in the name of the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoElement)]
pub(super) enum Mark {
    Ticked,
    /// Some of what the box stands for.
    Partly,
    Unticked,
    Chosen,
    NotChosen,
}

impl Mark {
    pub(super) fn tick(on: bool) -> Self {
        match on {
            true => Mark::Ticked,
            false => Mark::Unticked,
        }
    }

    pub(super) fn choice(on: bool) -> Self {
        match on {
            true => Mark::Chosen,
            false => Mark::NotChosen,
        }
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Mark::Ticked => "☑",
            Mark::Partly => "⊟",
            Mark::Unticked => "☐",
            Mark::Chosen => "◉",
            Mark::NotChosen => "○",
        })
    }
}

fn filled(shape: Div, theme: &Theme) -> Div {
    shape.border_color(theme.primary).bg(theme.primary)
}

impl RenderOnce for Mark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let ink = theme.primary_foreground;
        let sign = |icon| Icon::new(icon).size(zoomed(SIGN)).text_color(ink);
        let shape = div()
            .size(zoomed(SIDE))
            .flex()
            .items_center()
            .justify_center()
            .border_1();
        let square = theme.radius.min(px(CORNER));
        let shape = match self {
            Mark::Ticked | Mark::Partly | Mark::Unticked => shape.rounded(square),
            Mark::Chosen | Mark::NotChosen => shape.rounded_full(),
        };
        let shape = match self {
            Mark::Ticked => filled(shape, theme).child(sign(IconName::Check)),
            Mark::Partly => filled(shape, theme).child(sign(IconName::Minus)),
            Mark::Chosen => {
                filled(shape, theme).child(div().size(zoomed(DOT)).rounded_full().bg(ink))
            }
            Mark::Unticked | Mark::NotChosen => shape
                .border_color(theme.muted_foreground)
                .bg(theme.input_background()),
        };
        // As high as a line: level with the first one of a text that has several.
        div()
            .flex_none()
            .h(window.line_height())
            .flex()
            .items_center()
            .child(shape)
    }
}
