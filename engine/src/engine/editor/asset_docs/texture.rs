//! What is open in the tab of a picture: its texels, what to know about its file, and which
//! part of it is seen how large. `texture_crusty` draws it. Nothing here changes the file.

use std::sync::Arc;

use crusty_gui::input::DragTracker;
use crusty_gui::math::{Pos2, Rect, Vec2};
use image::{imageops, DynamicImage, Rgba, RgbaImage};
use vulkano::image::view::ImageView;

use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::metadata::size_in_words;
use crate::engine::assets::texture::decoded;

/// What of the texels is shown. One channel alone is gray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channels {
    #[default]
    All,
    Red,
    Green,
    Blue,
    Alpha,
}

impl Channels {
    pub const ALL: [Self; 5] = [Self::All, Self::Red, Self::Green, Self::Blue, Self::Alpha];
    pub const LABELS: [&'static str; 5] = ["All", "R", "G", "B", "A"];

    /// Which of the four of a texel, if it is one alone.
    pub fn one(self) -> Option<usize> {
        Self::ALL.iter().position(|it| *it == self)?.checked_sub(1)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Alpha => "Alpha",
        }
    }

    fn of(self, texel: Rgba<u8>) -> Rgba<u8> {
        let Rgba([r, g, b, a]) = texel;
        let one = match self {
            Self::All => return texel,
            Self::Red => r,
            Self::Green => g,
            Self::Blue => b,
            Self::Alpha => a,
        };
        Rgba([one, one, one, 255])
    }
}

/// What is around the picture, and behind what can be seen through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ground {
    #[default]
    Dark,
    Light,
    Black,
}

impl Ground {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::Black];
    pub const LABELS: [&'static str; 3] = ["Dark", "Light", "Black"];
}

/// What the screen shows of a picture: these channels, at this power of two of its size. The
/// GPU only blends neighbours, so a large one is halved before, and the texels of one that is
/// seen from near are made of several, so that they have edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub channels: Channels,
    pub power: i32,
}

/// The side of the largest picture that is made larger.
const MOST_TEXELS: u32 = 4096;
/// Free at each side of a picture that fits, so that its edges are seen.
const AROUND: f32 = 16.0;
pub(super) const LEAST_ZOOM: f32 = 1.0 / 64.0;
pub(super) const MOST_ZOOM: f32 = 64.0;

/// How large the picture is on the screen, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// `None`: all of it is seen, however large the tab is.
    pub zoom: Option<f32>,
    /// Of the middle of the picture from the middle of the tab, in points.
    pub offset: Vec2,
}

impl Look {
    pub const FIT: Self = Self {
        zoom: None,
        offset: Vec2::ZERO,
    };
    pub const ONE_TO_ONE: Self = Self {
        zoom: Some(1.0),
        offset: Vec2::ZERO,
    };
}

pub struct TextureDoc {
    /// Below the content folder.
    pub path: String,
    files: AssetFiles,
    pub picture: RgbaImage,
    pub facts: Vec<(&'static str, String)>,
    pub has_alpha: bool,
    /// The value of a channel that has the same one everywhere.
    pub flat: [Option<u8>; 4],
    pub channels: Channels,
    pub ground: Ground,
    pub look: Look,
    /// The pointer when the picture was moved last.
    pub drag: DragTracker,
    pub pinned: Option<(u32, u32)>,
    /// What the tab needs now. `None` until it is drawn.
    pub wanted: Option<Shown>,
    /// What the host uploaded.
    pub uploaded: Option<(Shown, Arc<ImageView>)>,
    /// The file changed and cannot be read any more. The picture is the one from before.
    pub problem: Option<String>,
}

impl TextureDoc {
    /// Whether one can see through some of it.
    pub fn has_holes(&self) -> bool {
        self.has_alpha && self.flat[3] != Some(255)
    }

    pub fn open(files: AssetFiles, path: &str) -> Result<Self, String> {
        let (picture, facts, has_alpha) = read(&files, path)?;
        Ok(Self {
            path: path.into(),
            files,
            flat: flat(&picture),
            picture,
            facts,
            has_alpha,
            channels: Channels::All,
            ground: Ground::default(),
            look: Look::FIT,
            drag: DragTracker::default(),
            pinned: None,
            wanted: None,
            uploaded: None,
            problem: None,
        })
    }

    /// Another program wrote the file.
    pub fn file_changed(&mut self) {
        match read(&self.files, &self.path) {
            Ok((picture, facts, has_alpha)) => {
                self.pinned = None;
                self.flat = flat(&picture);
                (self.picture, self.facts, self.has_alpha) = (picture, facts, has_alpha);
                (self.uploaded, self.problem) = (None, None);
            }
            Err(why) => {
                let why = format!("The file changed and cannot be read: {why}");
                self.problem = Some(why);
            }
        }
    }

    fn size(&self) -> Vec2 {
        Vec2::new(self.picture.width() as f32, self.picture.height() as f32)
    }

    /// Pixels of the screen for one texel.
    pub fn zoom_in(&self, view: Rect) -> f32 {
        let size = self.size();
        let room = |side: f32| (side - 2.0 * AROUND).max(1.0);
        let fit = (room(view.width()) / size.x).min(room(view.height()) / size.y);
        // A small one is not blown up until nobody knows it any more.
        self.look.zoom.unwrap_or(fit.clamp(LEAST_ZOOM, 16.0))
    }

    /// Where the picture is, in points like `view`.
    pub fn place(&self, view: Rect) -> Rect {
        let size = self.size() * self.zoom_in(view);
        Rect::from_center_size(view.center() + self.look.offset, size)
    }

    /// Larger or smaller around `at`, which stays where it is.
    pub fn zoom_at(&mut self, view: Rect, at: Pos2, times: f32) {
        let before = self.zoom_in(view);
        let zoom = (before * times).clamp(LEAST_ZOOM, MOST_ZOOM);
        let from_middle = at - (view.center() + self.look.offset);
        self.look = Look {
            zoom: Some(zoom),
            offset: self.look.offset + from_middle * (1.0 - zoom / before),
        };
    }

    /// The place of a texel and what it holds.
    pub fn texel_at(&self, view: Rect, at: Pos2) -> Option<(u32, u32, [u8; 4])> {
        let from = (at - self.place(view).min) * (1.0 / self.zoom_in(view));
        if from.x < 0.0 || from.y < 0.0 {
            return None;
        }
        let (x, y) = (from.x as u32, from.y as u32);
        Some((x, y, self.picture.get_pixel_checked(x, y)?.0))
    }

    /// The sample stays at the same image coordinates through pans and zooms.
    pub fn sample(&self, view: Rect, pointer: Option<Pos2>) -> Option<(u32, u32, [u8; 4])> {
        if let Some((x, y)) = self.pinned {
            return Some((x, y, self.picture.get_pixel_checked(x, y)?.0));
        }
        self.texel_at(view, pointer?)
    }

    /// The pinned texel goes one on, and stays in the picture.
    pub fn move_pinned(&mut self, right: i32, down: i32) {
        let (width, height) = self.picture.dimensions();
        let on = |at: u32, by: i32, side: u32| at.saturating_add_signed(by).min(side - 1);
        if let Some((x, y)) = &mut self.pinned {
            (*x, *y) = (on(*x, right, width), on(*y, down, height));
        }
    }

    pub fn pixel_rect(&self, view: Rect, x: u32, y: u32) -> Rect {
        let zoom = self.zoom_in(view);
        let at = self.place(view).min + Vec2::new(x as f32, y as f32) * zoom;
        Rect::from_min_size(at, Vec2::splat(zoom))
    }

    /// Which power of two of the picture is closest to what is on the screen. `scale` is how
    /// many pixels a point has.
    pub fn power_for(&self, zoom: f32, scale: f32) -> i32 {
        let side = self.picture.width().max(self.picture.height());
        let zoom = zoom * scale;
        if zoom < 1.0 {
            // Never less than a texel.
            return (zoom.log2().floor() as i32 + 1)
                .max(-(side.ilog2() as i32))
                .min(0);
        }
        let most = (MOST_TEXELS / side).checked_ilog2().unwrap_or(0) as i32;
        // One more than there is on the screen: the edges are half as soft.
        match zoom > 1.0 {
            true => (zoom.log2().ceil() as i32 + 1).min(most),
            false => 0,
        }
    }

    pub fn make(&self, shown: Shown) -> RgbaImage {
        let mut picture = self.picture.clone();
        if shown.channels != Channels::All {
            for texel in picture.pixels_mut() {
                *texel = shown.channels.of(*texel);
            }
        }
        let (width, height) = picture.dimensions();
        let times = 1_u32 << shown.power.unsigned_abs();
        match shown.power {
            0 => picture,
            1.. => imageops::resize(&picture, width * times, height * times, imageops::Nearest),
            _ => {
                let small = |side: u32| side.div_ceil(times).max(1);
                imageops::thumbnail(&picture, small(width), small(height))
            }
        }
    }
}

/// The channels that say nothing, because they have one value everywhere.
fn flat(picture: &RgbaImage) -> [Option<u8>; 4] {
    let mut flat = picture
        .pixels()
        .next()
        .map_or([None; 4], |it| it.0.map(Some));
    for texel in picture.pixels() {
        for (flat, value) in flat.iter_mut().zip(texel.0) {
            *flat = flat.filter(|it| *it == value);
        }
        if flat == [None; 4] {
            break;
        }
    }
    flat
}

type Read = (RgbaImage, Vec<(&'static str, String)>, bool);

fn read(files: &AssetFiles, path: &str) -> Result<Read, String> {
    let bytes = files.read_bytes(path).map_err(|e| e.to_string())?;
    let picture = decoded(path, &bytes).map_err(|e| e.to_string())?;
    if picture.width() == 0 || picture.height() == 0 {
        return Err("it has no texels".into());
    }
    let has_alpha = picture.color().has_alpha();
    let side = picture.width().max(picture.height());
    let size = format!("{}×{} px", picture.width(), picture.height());
    let channels = channels_of(&picture);
    let picture = picture.into_rgba8();
    let mut facts = vec![
        ("Size", size),
        ("Format", format_of(path, &bytes)),
        ("Memory", size_in_words(memory_of(picture.dimensions()))),
        ("File size", size_in_words(bytes.len() as u64)),
        ("Channels", channels),
        ("Mip levels", (side.ilog2() + 1).to_string()),
    ];
    if has_alpha {
        let opaque = picture.pixels().all(|texel| texel.0[3] == 255);
        facts.push(("Alpha", if opaque { "Opaque" } else { "In use" }.into()));
    }
    Ok((picture, facts, has_alpha))
}

/// What it takes on the graphics card: 16 bytes for each block of 4×4, with its mip levels.
fn memory_of((width, height): (u32, u32)) -> u64 {
    let levels = 0..=width.max(height).max(1).ilog2();
    let blocks = |side: u32, level: u32| u64::from((side >> level).max(1).div_ceil(4));
    let sizes = levels.map(|level| blocks(width, level) * blocks(height, level) * 16);
    sizes.sum()
}

fn channels_of(picture: &DynamicImage) -> String {
    let color = picture.color();
    let names = match (color.channel_count(), color.has_alpha()) {
        (1, _) => "Gray",
        (2, _) => "Gray + A",
        (3, _) => "RGB",
        _ => "RGBA",
    };
    let bits = color.bits_per_pixel() / u16::from(color.channel_count());
    format!("{names} {bits}-bit")
}

/// By what is in it: some files have the ending of another format.
fn format_of(path: &str, bytes: &[u8]) -> String {
    let format = image::guess_format(bytes).or_else(|_| image::ImageFormat::from_path(path));
    let name = |format: image::ImageFormat| format.extensions_str().first().copied();
    let name = format.ok().and_then(name).unwrap_or("Unknown");
    match name {
        "jpg" => "JPEG".into(),
        name => name.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(width: u32, height: u32) -> TextureDoc {
        let picture = RgbaImage::from_fn(width, height, |x, y| Rgba([x as u8, y as u8, 9, 128]));
        let folder = std::env::temp_dir();
        // Tests run at the same time.
        let (process, thread) = (std::process::id(), std::thread::current().id());
        let name = format!("crusty_picture_{process}_{thread:?}.png");
        picture.save(folder.join(&name)).unwrap();
        let doc = TextureDoc::open(AssetFiles::in_folder(&folder), &name).unwrap();
        std::fs::remove_file(folder.join(&name)).unwrap();
        doc
    }

    fn view() -> Rect {
        Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(400.0, 200.0))
    }

    #[test]
    fn it_says_what_the_file_is() {
        let doc = doc(8, 4);
        assert!(doc.has_alpha);
        assert_eq!(doc.facts[0].1, "8×4 px");
        assert_eq!(doc.facts[1].1, "PNG");
        assert_eq!(doc.facts[4].1, "RGBA 8-bit");
        // 8×4, 4×2, 2×1 and 1×1: five blocks.
        assert_eq!(memory_of((8, 4)), 5 * 16);
    }

    #[test]
    fn all_of_it_fits_in_the_middle() {
        let doc = doc(100, 84);
        assert_eq!(doc.zoom_in(view()), 2.0);
        let place = doc.place(view());
        assert_eq!(place.center(), view().center());
        assert_eq!(place.min.y, view().min.y + AROUND);
    }

    #[test]
    fn the_wheel_keeps_what_is_under_the_pointer() {
        let mut doc = doc(100, 100);
        let at = Pos2::new(260.0, 90.0);
        let before = doc.texel_at(view(), at).unwrap();
        for times in [1.5, 3.0, 0.7] {
            doc.zoom_at(view(), at, times);
            assert_eq!(doc.texel_at(view(), at), Some(before));
        }
        doc.zoom_at(view(), at, 1e9);
        assert_eq!(doc.zoom_in(view()), MOST_ZOOM);
        assert_eq!(doc.texel_at(view(), Pos2::new(-9e6, 0.0)), None);
    }

    #[test]
    fn a_pinned_pixel_follows_the_picture() {
        let mut doc = doc(12, 9);
        let view = view();
        let pointer = doc.pixel_rect(view, 8, 3).center();
        let (x, y, _) = doc.sample(view, Some(pointer)).unwrap();
        assert_eq!((x, y), (8, 3));
        doc.pinned = Some((x, y));
        doc.zoom_at(view, pointer, 2.0);
        doc.look.offset += Vec2::new(30.0, 0.0);
        let sample = doc.sample(view, None).unwrap();
        assert_eq!((sample.0, sample.1), (8, 3));
        let center = doc.pixel_rect(view, 8, 3).center();
        assert_eq!(doc.texel_at(view, center), Some(sample));
        doc.pinned = None;
        assert_eq!(doc.sample(view, None), None);
    }

    #[test]
    fn the_arrows_move_the_pinned_pixel_inside_the_picture() {
        let mut doc = doc(12, 9);
        doc.move_pinned(1, 0);
        assert_eq!(doc.pinned, None);
        doc.pinned = Some((10, 0));
        doc.move_pinned(1, -1);
        assert_eq!(doc.pinned, Some((11, 0)));
        doc.move_pinned(1, 1);
        assert_eq!(doc.pinned, Some((11, 1)));
        doc.pinned = Some((0, 8));
        doc.move_pinned(-1, 1);
        assert_eq!(doc.pinned, Some((0, 8)));
    }

    #[test]
    fn one_channel_is_gray() {
        let doc = doc(8, 4);
        let make = |channels, power| doc.make(Shown { channels, power });
        assert_eq!(make(Channels::Red, 0).get_pixel(5, 2).0, [5, 5, 5, 255]);
        assert_eq!(
            make(Channels::Alpha, 0).get_pixel(5, 2).0,
            [128, 128, 128, 255]
        );
        assert_eq!(make(Channels::All, 0).get_pixel(5, 2).0, [5, 2, 9, 128]);
        assert_eq!(make(Channels::Red, 2).get_pixel(23, 0).0, [5, 5, 5, 255]);
        assert_eq!(make(Channels::Red, -2).dimensions(), (2, 1));
    }

    #[test]
    fn it_is_made_as_large_as_the_screen_needs() {
        let small = doc(64, 64);
        assert_eq!(small.power_for(1.0, 1.0), 0);
        assert_eq!(small.power_for(0.3, 1.0), -1);
        assert_eq!(small.power_for(0.001, 1.0), -6);
        assert_eq!(small.power_for(8.0, 1.0), 4);
        // 64 times 64 is as large as they get.
        assert_eq!(small.power_for(64.0, 1.0), 6);
    }
}
