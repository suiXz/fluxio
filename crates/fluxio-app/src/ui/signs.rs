//! The small signs of the buttons, drawn for each theme: plus, minus, cross, arrows…

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, ElementId, IntoElement, RenderOnce, SharedString, TestSupportExt, Window, div, prelude::*,
    svg,
};

use super::theme::skin;
use super::zoomed;

/// Side of a sign, and of a button that shows nothing else.
const SIDE: f32 = 12.;
const BUTTON: f32 = 22.;

/// Never typed as a character, which the font would place off the center of its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Add,
    Remove,
    Check,
    Close,
    Up,
    Down,
    Folded,
    Unfolded,
    Swap,
    Alert,
    Info,
    Wand,
}

impl Sign {
    pub const ALL: [Sign; 12] = [
        Sign::Add,
        Sign::Remove,
        Sign::Check,
        Sign::Close,
        Sign::Up,
        Sign::Down,
        Sign::Folded,
        Sign::Unfolded,
        Sign::Swap,
        Sign::Alert,
        Sign::Info,
        Sign::Wand,
    ];

    /// The fold of a group: it points down once open.
    pub(super) fn fold(open: bool) -> Self {
        match open {
            true => Sign::Unfolded,
            false => Sign::Folded,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Sign::Add => "add",
            Sign::Remove => "remove",
            Sign::Check => "check",
            Sign::Close => "close",
            Sign::Up => "up",
            Sign::Down => "down",
            Sign::Folded => "folded",
            Sign::Unfolded => "unfolded",
            Sign::Swap => "swap",
            Sign::Alert => "alert",
            Sign::Info => "info",
            Sign::Wand => "wand",
        }
    }

    /// Where `AppAssets` finds the drawing of a theme, given its set of signs.
    pub fn path(self, set: &str) -> String {
        format!("signs/{set}/{}.svg", self.name())
    }

    pub(super) fn sized(self, side: f32) -> Drawing {
        Drawing {
            sign: self,
            side,
            is_leading: false,
        }
    }

    /// Before a text: level with its first line.
    pub(super) fn leading(self) -> Drawing {
        Drawing {
            is_leading: true,
            ..self.sized(SIDE)
        }
    }
}

impl IntoElement for Sign {
    type Element = <Drawing as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.sized(SIDE).into_element()
    }
}

/// A sign in the set of the current theme and the color of the text around it.
#[derive(IntoElement)]
pub struct Drawing {
    sign: Sign,
    side: f32,
    is_leading: bool,
}

impl RenderOnce for Drawing {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let drawing = svg()
            .path(self.sign.path(skin(cx).signs))
            .flex_none()
            .size(zoomed(self.side))
            .text_color(window.text_style().color);
        div()
            .flex_none()
            .flex()
            .items_center()
            .when(self.is_leading, |place| place.h(window.line_height()))
            .child(drawing)
    }
}

/// A square button with a sign in its center; its label says what it does.
pub(super) fn sign_button<I: Into<ElementId>, L: Into<SharedString>>(
    id: I,
    sign: Sign,
    label: L,
    cx: &App,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<I, L> {
    let hover = cx.theme().list_hover;
    div()
        .id(id)
        .test_support()
        .aria_label(label.into())
        .flex_none()
        .size(zoomed(BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(zoomed(skin(cx).row_radius))
        .cursor_pointer()
        .hover(move |button| button.bg(hover))
        .child(sign)
}
