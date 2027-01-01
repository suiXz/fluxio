//! Turns the versions of an image file into something to draw.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::sync::{Arc, LazyLock};

use fluxio_core::{FileVersions, WholeFile};
use gpui_kit::RenderImage;
use image::imageops::FilterType;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};

/// Images with more pixels than this are shown only when asked.
const MAX_PIXELS: u64 = 40_000_000;
/// Longest side drawn: a larger image is made smaller, for the graphics card to accept it.
const MAX_SIDE: u32 = 4096;
/// An SVG is drawn larger than it says, to stay sharp on a dense screen.
const SVG_SCALE: f32 = 2.0;
const BYTES_PER_PIXEL: u64 = 4;
const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

fn has_extension(path: &str, extension: &str) -> bool {
    let found = path.rsplit_once('.').map(|(_, found)| found);
    found.is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Whether Fluxio can draw a file, from its name.
pub fn is_image(path: &str) -> bool {
    EXTENSIONS.iter().any(|known| has_extension(path, known))
}

/// Whether a file is an image that is also a text.
pub fn is_svg(path: &str) -> bool {
    has_extension(path, "svg")
}

/// A version of an image file.
#[derive(Clone)]
pub struct Picture {
    /// Tells whether the file is still the same.
    id: u64,
    /// Bytes of the file.
    pub weight: u64,
    pub content: Content,
}

#[derive(Clone)]
pub enum Content {
    Drawn(Drawn),
    /// Too many pixels to be drawn without asking.
    Huge {
        width: u32,
        height: u32,
    },
    /// Kept by Git LFS, with what tells it which file to get.
    NotDownloaded(Vec<u8>),
    /// Not an image that Fluxio understands.
    Unreadable,
}

/// An image ready to be drawn, with the size its file says.
#[derive(Clone)]
pub struct Drawn {
    pub image: Arc<RenderImage>,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    pub fn drawn(&self) -> Option<&Drawn> {
        match &self.content {
            Content::Drawn(drawn) => Some(drawn),
            _ => None,
        }
    }

    /// Reads a file, or takes again the picture it had when it is the same.
    fn read(file: WholeFile, svg: bool, any_size: bool, known: Option<&Picture>) -> Self {
        let mut hasher = DefaultHasher::new();
        let (weight, data) = match &file {
            WholeFile::Here(data) => (data.len() as u64, data.as_slice()),
            WholeFile::NotDownloaded { size, pointer } => (*size, pointer.as_slice()),
            WholeFile::TooLarge(size) => (*size, &[][..]),
        };
        data.hash(&mut hasher);
        let id = hasher.finish();
        let same = |known: &&Picture| {
            let asked = any_size && matches!(known.content, Content::Huge { .. });
            let is_here = !matches!(known.content, Content::NotDownloaded(_));
            known.id == id && known.weight == weight && is_here && !asked
        };
        if let Some(known) = known.filter(same) {
            return known.clone();
        }
        let content = match file {
            WholeFile::Here(data) if svg => read_svg(&data),
            WholeFile::Here(data) => read_pixels(&data, any_size),
            WholeFile::NotDownloaded { pointer, .. } => Some(Content::NotDownloaded(pointer)),
            WholeFile::TooLarge(_) => None,
        };
        Self {
            id,
            weight,
            content: content.unwrap_or(Content::Unreadable),
        }
    }
}

/// Both versions of an image; none on the side where there is no file.
#[derive(Clone, Default)]
pub struct Pictures {
    pub old: Option<Picture>,
    pub new: Option<Picture>,
}

impl Pictures {
    /// Takes time: to do away from the window. Nothing when neither version can be shown.
    /// `any_size` draws even the images that Fluxio asks about first.
    pub fn read(
        path: &str,
        versions: FileVersions,
        any_size: bool,
        known: Option<&Self>,
    ) -> Option<Self> {
        let svg = is_svg(path);
        let read = |file: Option<WholeFile>, known: Option<&Picture>| {
            file.map(|file| Picture::read(file, svg, any_size, known))
        };
        let found = Self {
            old: read(versions.old, known.and_then(|known| known.old.as_ref())),
            new: read(versions.new, known.and_then(|known| known.new.as_ref())),
        };
        let shows = |picture: &Picture| !matches!(picture.content, Content::Unreadable);
        let has_one = found.sides().any(shows);
        has_one.then_some(found)
    }

    pub fn sides(&self) -> impl Iterator<Item = &Picture> {
        [&self.old, &self.new].into_iter().flatten()
    }

    /// Memory that drawing the huge versions would take, in bytes.
    pub fn huge_memory(&self) -> u64 {
        let pixels = self.sides().map(|picture| match picture.content {
            Content::Huge { width, height } => u64::from(width) * u64::from(height),
            _ => 0,
        });
        pixels.sum::<u64>() * BYTES_PER_PIXEL
    }
}

fn read_pixels(data: &[u8], any_size: bool) -> Option<Content> {
    let reader = ImageReader::new(Cursor::new(data));
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS && !any_size {
        return Some(Content::Huge { width, height });
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let (width, height) = (image.width(), image.height());
    if width.max(height) > MAX_SIDE {
        image = image.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle);
    }
    Some(Content::Drawn(Drawn {
        image: drawable(image.into_rgba8()),
        width,
        height,
    }))
}

/// The window wants blue first.
fn drawable(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

/// The fonts of this computer, read once and only for a drawing with text: it takes time.
static FONTS: LazyLock<FontdbResolver> = LazyLock::new(FontdbResolver::system);

fn read_svg(data: &[u8]) -> Option<Content> {
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            // A file of a repository must not make Fluxio open another one.
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &*FONTS,
    };
    let tree = Tree::from_data(data, &Options::default(), &resolvers).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = SVG_SCALE.min(MAX_SIDE as f32 / width.max(height));
    let side = |length: f32| (length * scale).ceil().max(1.0) as u32;
    let mut drawing = Pixmap::new(side(width), side(height))?;
    let zoom = Transform::from_scale(scale, scale);
    resvg::render(&tree, zoom, &mut drawing.as_mut());
    let colors = drawing.pixels().iter().flat_map(|pixel| {
        let color = pixel.demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    });
    let pixels = RgbaImage::from_raw(drawing.width(), drawing.height(), colors.collect())?;
    Some(Content::Drawn(Drawn {
        image: drawable(pixels),
        width: width.round() as u32,
        height: height.round() as u32,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut data = Vec::new();
        let image = RgbaImage::from_pixel(width, height, image::Rgba([255, 0, 0, 255]));
        let mut file = Cursor::new(&mut data);
        image.write_to(&mut file, image::ImageFormat::Png).unwrap();
        data
    }

    fn read(path: &str, data: Vec<u8>, any_size: bool) -> Option<Picture> {
        let versions = FileVersions {
            old: None,
            new: Some(WholeFile::Here(data)),
        };
        Pictures::read(path, versions, any_size, None)?.new
    }

    #[test]
    fn images_are_known_by_their_name() {
        assert!(is_image("a/b.PNG") && is_image("img/photo.jpeg") && is_image("img/logo.svg"));
        assert!(!is_image("png") && !is_image("img/a.png/readme") && !is_image("img/a.psd"));
        assert!(is_svg("img/logo.SVG") && !is_svg("img/logo.png"));
    }

    #[test]
    fn an_image_is_drawn_with_blue_first() {
        let picture = read("img/a.png", png(3, 2), false).unwrap();
        let drawn = picture.drawn().unwrap();
        assert_eq!((drawn.width, drawn.height), (3, 2));
        assert_eq!(drawn.image.as_bytes(0).unwrap()[..4], [0, 0, 255, 255]);
    }

    #[test]
    fn a_wide_image_is_made_smaller_and_says_its_size() {
        let picture = read("img/a.png", png(MAX_SIDE + 904, 10), false).unwrap();
        let drawn = picture.drawn().unwrap();
        assert_eq!(drawn.width, MAX_SIDE + 904);
        assert_eq!(drawn.image.size(0).width.0, MAX_SIDE as i32);
    }

    #[test]
    fn a_huge_image_waits_to_be_asked() {
        // Only the header is read: the pixels need not be there.
        let mut data = png(1, 1);
        data[16..20].copy_from_slice(&9_000_u32.to_be_bytes());
        data[20..24].copy_from_slice(&6_000_u32.to_be_bytes());
        let crc = crc(&data[12..29]);
        data[29..33].copy_from_slice(&crc.to_be_bytes());
        let picture = read("img/a.png", data, false).unwrap();
        let Content::Huge { width, height } = picture.content else {
            panic!("it is drawn");
        };
        assert_eq!((width, height), (9_000, 6_000));
        let pictures = Pictures {
            old: None,
            new: Some(picture),
        };
        assert_eq!(pictures.huge_memory(), 216_000_000);
    }

    /// The sum that a PNG has after each of its parts.
    fn crc(data: &[u8]) -> u32 {
        !data.iter().fold(u32::MAX, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| match sum & 1 {
                1 => (sum >> 1) ^ 0xEDB8_8320,
                _ => sum >> 1,
            })
        })
    }

    #[test]
    fn what_is_not_an_image_is_not_shown() {
        assert!(read("img/a.png", b"\0nothing".to_vec(), false).is_none());
        assert!(read("img/a.svg", b"<html>".to_vec(), false).is_none());
    }

    #[test]
    fn a_drawing_never_opens_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("Other.png");
        std::fs::write(&other, png(10, 10)).unwrap();
        let svg = |link: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="{link}" width="10" height="10"/></svg>"#
            )
        };
        let picture = read(
            "img/a.svg",
            svg(other.to_str().unwrap()).into_bytes(),
            false,
        )
        .unwrap();
        let drawn = picture.drawn().unwrap();
        assert_eq!((drawn.width, drawn.height), (10, 10));
        assert!(
            drawn
                .image
                .as_bytes(0)
                .unwrap()
                .iter()
                .all(|byte| *byte == 0)
        );
    }

    #[test]
    fn a_drawing_shows_its_text() {
        let mut fonts = resvg::usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        // A bare Linux has no serif font, the one of a text that names none.
        let Some(font) = fonts.faces().next() else {
            return;
        };
        let family = &font.families[0].0;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><text y="30" font-size="30" font-family="serif, '{family}'">M</text></svg>"#
        );
        let picture = read("img/a.svg", svg.into_bytes(), false).unwrap();
        let image = &picture.drawn().unwrap().image;
        assert!(image.as_bytes(0).unwrap().iter().any(|byte| *byte != 0));
    }

    #[test]
    fn a_file_that_did_not_change_keeps_its_picture() {
        let versions = || FileVersions {
            old: None,
            new: Some(WholeFile::Here(png(3, 2))),
        };
        let first = Pictures::read("img/a.png", versions(), false, None).unwrap();
        let again = Pictures::read("img/a.png", versions(), false, Some(&first)).unwrap();
        let image = |pictures: &Pictures| {
            let picture = pictures.new.as_ref().unwrap();
            picture.drawn().unwrap().image.clone()
        };
        assert!(Arc::ptr_eq(&image(&first), &image(&again)));
    }
}
