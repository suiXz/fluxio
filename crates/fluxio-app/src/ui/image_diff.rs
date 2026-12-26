//! The two versions of an image: side by side, one uncovering the other, or one over the other.

use std::sync::Arc;

use fluxio_git::actions::GitAction;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, IntoElement, Pixels, RenderImage,
    SharedString, Size, Subscription, TestSupportExt, Window, canvas, checkerboard, div, img,
    prelude::*, px, size,
};
use rust_i18n::t;

use super::repo_view::RepoView;
use super::switch::switch;
use super::zoomed;
use crate::model::format::size_text;
use crate::pictures::{Content, Drawn, Picture, Pictures, is_svg};

/// Around a picture, on the squares that show where it is transparent.
const PADDING: f32 = 14.0;
const GAP: f32 = 28.0;
const SQUARE: f32 = 16.0;
/// Height left to the texts above and below a picture.
const TEXTS: f32 = 110.0;
const SLIDER_WIDTH: f32 = 260.0;
const HALF: f32 = 50.0;

/// How two versions are compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageWay {
    #[default]
    SideBySide,
    /// A limit moves between both.
    Slide,
    /// The new one appears over the old one.
    Overlay,
}

/// How images are shown, kept from one file to the next.
pub(super) struct ImageView {
    way: ImageWay,
    /// Shows the text of an SVG.
    as_text: bool,
    slider: Entity<SliderState>,
    /// Where the pictures go, as last drawn.
    room: Size<Pixels>,
    /// Pictures given to the graphics card, which keeps them until it is told not to.
    drawn: Vec<Arc<RenderImage>>,
    _changes: Subscription,
}

impl ImageView {
    pub(super) fn new(cx: &mut Context<RepoView>) -> Self {
        let slider = cx.new(|_| SliderState::new().default_value(HALF));
        let changes = cx.subscribe(&slider, |_, _, _: &SliderEvent, cx| cx.notify());
        cx.on_release(|view, cx| {
            for image in view.images.drawn.drain(..) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            way: ImageWay::default(),
            as_text: false,
            slider,
            room: Size::default(),
            drawn: Vec::new(),
            _changes: changes,
        }
    }
}

impl RepoView {
    /// The images of the open diff, unless its text is asked for.
    pub fn shown_pictures(&self) -> Option<&Pictures> {
        let doc = self.diff_document()?;
        let pictures = doc.pictures.as_ref()?;
        let as_text = self.images.as_text && is_svg(&doc.diff.path);
        (!as_text).then_some(pictures)
    }

    pub fn image_way(&self) -> ImageWay {
        self.images.way
    }

    pub fn set_image_way(&mut self, way: ImageWay, cx: &mut Context<Self>) {
        self.images.way = way;
        cx.notify();
    }

    pub fn set_image_as_text(&mut self, as_text: bool, cx: &mut Context<Self>) {
        self.images.as_text = as_text;
        cx.notify();
    }

    /// Lets go of the pictures that are not shown any more.
    pub(super) fn drop_old_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pictures = self.diff_document().and_then(|doc| doc.pictures.as_ref());
        let sides = pictures.into_iter().flat_map(Pictures::sides);
        let images = sides.filter_map(|side| Some(side.drawn()?.image.clone()));
        let images: Vec<_> = images.collect();
        for old in std::mem::replace(&mut self.images.drawn, images) {
            if !self.images.drawn.contains(&old) {
                cx.drop_image(old, Some(window));
            }
        }
    }

    /// Gets the versions of the open image that Git LFS has not brought yet.
    pub fn download_pictures(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(pictures)) = (self.diff_path(), self.shown_pictures()) else {
            return;
        };
        let pointers = pictures.sides().filter_map(|side| match &side.content {
            Content::NotDownloaded(pointer) => Some(pointer.clone()),
            _ => None,
        });
        let action = GitAction::DownloadLargeFile {
            path: path.to_owned(),
            pointers: pointers.collect(),
        };
        self.run_action(action, cx);
    }
}

/// Choices of the header: how to compare, and the text of an SVG.
pub(super) fn switches(view: &RepoView, cx: &mut Context<RepoView>) -> Vec<AnyElement> {
    let Some(doc) = view.diff_document() else {
        return Vec::new();
    };
    let mut switches = Vec::new();
    if let Some(Pictures {
        old: Some(old),
        new: Some(new),
    }) = view.shown_pictures()
        && old.drawn().is_some()
        && new.drawn().is_some()
    {
        let ways = [
            ("image-split", ImageWay::SideBySide, t!("diff.split").into()),
            ("image-slide", ImageWay::Slide, t!("image.slide").into()),
            (
                "image-overlay",
                ImageWay::Overlay,
                t!("image.overlay").into(),
            ),
        ];
        let ways = switch(ways, view.images.way, RepoView::set_image_way, cx);
        switches.push(ways.into_any_element());
    }
    if doc.pictures.is_some() && is_svg(&doc.diff.path) {
        let kinds = [
            ("image-as-image", false, t!("image.as_image").into()),
            ("image-as-text", true, t!("image.as_text").into()),
        ];
        let kinds = switch(kinds, view.images.as_text, RepoView::set_image_as_text, cx);
        switches.push(kinds.into_any_element());
    }
    switches
}

/// The images in place of the lines.
pub(super) fn render(
    view: &RepoView,
    pictures: &Pictures,
    cx: &mut Context<RepoView>,
) -> AnyElement {
    let is_away = |side: &Picture| matches!(side.content, Content::NotDownloaded(_));
    let is_huge = |side: &Picture| matches!(side.content, Content::Huge { .. });
    let body = if pictures.sides().any(is_away) {
        ask_to_download(view, pictures, cx).into_any_element()
    } else if let Some(huge) = pictures.sides().find(|side| is_huge(side)) {
        ask_to_draw(view, pictures, huge, cx).into_any_element()
    } else {
        match (&pictures.old, &pictures.new) {
            (Some(old), Some(new)) => both(view, old, new, cx),
            (None, Some(one)) => alone(view, one, t!("image.new").into(), cx),
            (Some(one), None) => alone(view, one, t!("image.deleted").into(), cx),
            (None, None) => div().into_any_element(),
        }
    };
    div()
        .id("diff-images")
        .test_support()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .font_family(cx.theme().font_family.clone())
        .child(follow_room(view, cx))
        .child(body)
        .into_any_element()
}

/// Draws again when the place left to the images is not the one they were drawn for.
fn follow_room(view: &RepoView, cx: &Context<RepoView>) -> impl IntoElement {
    let (known, entity) = (view.images.room, cx.weak_entity());
    let measure = move |bounds: gpui_kit::Bounds<Pixels>, _: &mut Window, cx: &mut App| {
        if bounds.size != known {
            cx.defer(move |cx| {
                let _ = entity.update(cx, |view, cx| {
                    view.images.room = bounds.size;
                    cx.notify();
                });
            });
        }
    };
    canvas(measure, |_, _, _, _| ()).absolute().size_full()
}

/// Scale that makes everything fit, an image being never enlarged.
fn fit(width: f32, height: f32, room: Size<Pixels>) -> f32 {
    let [across, down] = [(room.width, width), (room.height, height)]
        .map(|(room, length)| f32::from(room).max(1.) / length.max(1.));
    across.min(down).min(1.)
}

fn both(view: &RepoView, old: &Picture, new: &Picture, cx: &mut Context<RepoView>) -> AnyElement {
    let (Some(before), Some(after)) = (old.drawn(), new.drawn()) else {
        return row()
            .child(labelled("image-old", t!("diff.before").into(), old, 1., cx))
            .child(labelled("image-new", t!("image.after").into(), new, 1., cx))
            .into_any_element();
    };
    let width = before.width.max(after.width) as f32;
    let height = before.height.max(after.height) as f32;
    let room = view.images.room;
    let texts = px(TEXTS * view.zoom());
    if view.images.way == ImageWay::SideBySide {
        let room = size(
            (room.width - px(3. * GAP + 4. * PADDING)) / 2.,
            room.height - texts,
        );
        let scale = fit(width, height, room);
        return row()
            .child(labelled(
                "image-old",
                t!("diff.before").into(),
                old,
                scale,
                cx,
            ))
            .child(labelled(
                "image-new",
                t!("image.after").into(),
                new,
                scale,
                cx,
            ))
            .into_any_element();
    }
    let room = size(room.width - px(2. * (GAP + PADDING)), room.height - texts);
    let scale = fit(width, height, room);
    let part = view.images.slider.read(cx).value().end() / 100.;
    let (width, height) = (px(width * scale), px(height * scale));
    let stack = div().relative().w(width).h(height);
    let (stack, label) = match view.images.way {
        ImageWay::Overlay => {
            let over = div().absolute().top_0().left_0().opacity(part);
            let stack = stack
                .child(div().absolute().top_0().left_0().child(draw(before, scale)))
                .child(over.child(draw(after, scale)));
            (stack, t!("image.opacity"))
        }
        _ => {
            let limit = width * part;
            let window = || div().absolute().top_0().h(height).overflow_hidden();
            let line = div().absolute().top_0().left(limit).w(px(1.)).h(height);
            let after = div()
                .absolute()
                .top_0()
                .left(-limit)
                .child(draw(after, scale));
            let stack = stack
                .child(window().left_0().w(limit).child(draw(before, scale)))
                .child(window().left(limit).w(width - limit).child(after))
                .child(line.bg(cx.theme().primary));
            (stack, t!("image.limit"))
        }
    };
    let slider = Slider::new(&view.images.slider).accessibility_label(label);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(SQUARE))
        .child(squares(stack, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .text_color(cx.theme().muted_foreground)
                .child(t!("diff.before"))
                .child(
                    div()
                        .id("image-slider")
                        .test_support()
                        .w(zoomed(SLIDER_WIDTH))
                        .child(slider),
                )
                .child(t!("image.after")),
        )
        .into_any_element()
}

fn alone(view: &RepoView, one: &Picture, title: SharedString, cx: &App) -> AnyElement {
    let room = view.images.room;
    let room = size(
        room.width - px(2. * (GAP + PADDING)),
        room.height - px(TEXTS * view.zoom()),
    );
    let scale = one.drawn().map_or(1., |drawn| {
        fit(drawn.width as f32, drawn.height as f32, room)
    });
    labelled("image-new", title, one, scale, cx).into_any_element()
}

fn row() -> Div {
    div().flex().items_center().justify_center().gap(px(GAP))
}

fn draw(drawn: &Drawn, scale: f32) -> impl IntoElement {
    img(drawn.image.clone())
        .w(px(drawn.width as f32 * scale))
        .h(px(drawn.height as f32 * scale))
}

fn squares(content: impl IntoElement, cx: &App) -> Div {
    div()
        .p(px(PADDING))
        .rounded(px(12.))
        .bg(checkerboard(cx.theme().muted, SQUARE))
        .child(content)
}

/// A picture between its title and its size.
fn labelled(
    id: &'static str,
    title: SharedString,
    picture: &Picture,
    scale: f32,
    cx: &App,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let weight = size_text(picture.weight);
    let (content, about) = match picture.drawn() {
        Some(drawn) => {
            let (width, height) = (drawn.width, drawn.height);
            let about = t!("image.about", width = width, height = height, size = weight);
            (draw(drawn, scale).into_any_element(), about.into_owned())
        }
        None => {
            let text = div().text_color(muted).child(t!("image.unreadable"));
            (text.into_any_element(), weight)
        }
    };
    div()
        .id(id)
        .test_support()
        .aria_label(format!("{title}, {about}"))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(squares(content, cx))
        .child(div().text_xs().text_color(muted).child(about))
}

/// A title, a text and a button in place of the images.
fn question(title: String, text: String, button: Button, cx: &App) -> impl IntoElement {
    div()
        .id("image-question")
        .test_support()
        .aria_label(format!("{title}. {text}"))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_color(cx.theme().muted_foreground).child(text))
        .child(button.primary().small())
}

fn ask_to_download(
    view: &RepoView,
    pictures: &Pictures,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let old = pictures.old.as_ref();
    let new = pictures.new.as_ref();
    let old = old.map(|old| t!("image.lfs.before", size = size_text(old.weight)));
    let new = new.map(|new| t!("image.lfs.after", size = size_text(new.weight)));
    let text: Vec<_> = [old, new].into_iter().flatten().collect();
    let is_away = |side: &&Picture| matches!(side.content, Content::NotDownloaded(_));
    let label = match pictures.sides().filter(is_away).count() {
        2 => t!("image.lfs.download_both"),
        _ => t!("image.lfs.download"),
    };
    let button = Button::new("image-download")
        .label(label)
        .disabled(view.is_acting())
        .on_click(cx.listener(|view, _, _, cx| view.download_pictures(cx)));
    let title = t!("image.lfs.title").into_owned();
    question(title, text.join(" "), button, cx)
}

fn ask_to_draw(
    view: &RepoView,
    pictures: &Pictures,
    huge: &Picture,
    cx: &mut Context<RepoView>,
) -> impl IntoElement {
    let (width, height) = match huge.content {
        Content::Huge { width, height } => (width, height),
        _ => (0, 0),
    };
    let weight = size_text(huge.weight);
    let title = t!(
        "image.huge.title",
        width = width,
        height = height,
        size = weight
    );
    let text = t!("image.huge.text", size = size_text(pictures.huge_memory()));
    let button = Button::new("image-draw")
        .label(t!("image.huge.show"))
        .loading(view.is_drawing_huge())
        .on_click(cx.listener(|view, _, _, cx| view.draw_huge_pictures(cx)));
    question(title.into_owned(), text.into_owned(), button, cx)
}
