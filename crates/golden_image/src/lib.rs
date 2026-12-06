//! Compares a rendered frame with a committed reference (a "golden") and
//! draws where they differ. Shared by the `crusty-gui` snapshot tests and
//! `cargo xtask verify`, so it depends on nothing but the PNG codec.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

/// An RGBA8 image, rows top to bottom. Its buffer is always width x height
/// x 4 bytes: [`Image::new`] refuses anything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    size: [u32; 2],
    rgba: Vec<u8>,
}

impl Image {
    pub fn new(size: [u32; 2], rgba: Vec<u8>) -> Result<Self, WrongLength> {
        if rgba.len() != size[0] as usize * size[1] as usize * 4 {
            return Err(WrongLength {
                size,
                len: rgba.len(),
            });
        }
        Ok(Self { size, rgba })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// The buffer given to [`Image::new`] is not its size in pixels x 4 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongLength {
    pub size: [u32; 2],
    pub len: usize,
}

impl std::fmt::Display for WrongLength {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [w, h] = self.size;
        write!(f, "{} bytes are not {w} x {h} pixels of 4 bytes", self.len)
    }
}

impl std::error::Error for WrongLength {}

/// How far a frame may be from its golden and still pass. The default is
/// [`Tolerance::EXACT`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Deserialize),
    serde(deny_unknown_fields)
)]
pub struct Tolerance {
    /// Largest per-channel difference that still counts as the same pixel.
    pub channel: u8,
    /// Fraction of the pixels that may differ by more than that.
    pub fraction: f64,
}

impl Tolerance {
    /// Every byte must match.
    pub const EXACT: Self = Self {
        channel: 0,
        fraction: 0.0,
    };
}

impl Default for Tolerance {
    fn default() -> Self {
        Self::EXACT
    }
}

/// What [`compare`] found.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Pixels that differ by more than [`Tolerance::channel`].
    pub differing: usize,
    /// How many such pixels the tolerance allows.
    pub allowed: usize,
    pub total: usize,
    /// Largest per-channel difference anywhere in the image.
    pub max_delta: u8,
    /// The golden at a quarter brightness with every differing pixel in red.
    pub diff: Image,
}

impl Comparison {
    pub fn passed(&self) -> bool {
        self.differing <= self.allowed
    }
}

/// The two images are not the same size, so there is nothing to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeMismatch {
    pub actual: [u32; 2],
    pub golden: [u32; 2],
}

pub fn compare(
    actual: &Image,
    golden: &Image,
    tolerance: Tolerance,
) -> Result<Comparison, SizeMismatch> {
    if actual.size != golden.size {
        return Err(SizeMismatch {
            actual: actual.size,
            golden: golden.size,
        });
    }
    let total = actual.rgba.len() / 4;
    let mut differing = 0;
    let mut max_delta = 0;
    let mut diff = Vec::with_capacity(total * 4);
    for (a, g) in actual
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(golden.rgba.as_chunks::<4>().0)
    {
        let delta = (0..4).map(|c| a[c].abs_diff(g[c])).max().unwrap_or(0);
        max_delta = max_delta.max(delta);
        if delta > tolerance.channel {
            differing += 1;
            diff.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            diff.extend_from_slice(&[g[0] / 4, g[1] / 4, g[2] / 4, 255]);
        }
    }
    Ok(Comparison {
        differing,
        allowed: (total as f64 * tolerance.fraction) as usize,
        total,
        max_delta,
        diff: Image {
            size: golden.size,
            rgba: diff,
        },
    })
}

pub fn write_png(path: &Path, image: &Image) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    let mut encoder = png::Encoder::new(&mut file, image.size[0], image.size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer
        .write_image_data(&image.rgba)
        .map_err(io::Error::other)?;
    // Dropping the encoder or the buffer would end the file too, and throw
    // away the error of a write that failed.
    writer.finish().map_err(io::Error::other)?;
    file.flush()
}

/// Reads an 8-bit RGBA PNG; any other kind is an error.
pub fn read_png(path: &Path) -> io::Result<Image> {
    let mut reader = png::Decoder::new(File::open(path)?)
        .read_info()
        .map_err(io::Error::other)?;
    let mut rgba = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut rgba).map_err(io::Error::other)?;
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not an 8-bit RGBA PNG", path.display()),
        ));
    }
    rgba.truncate(info.buffer_size());
    Image::new([info.width, info.height], rgba)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOSE: Tolerance = Tolerance {
        channel: 2,
        fraction: 0.01,
    };

    /// A 20x10 image of one colour: 200 pixels, so 1% is two of them.
    fn flat(colour: [u8; 4]) -> Image {
        Image::new([20, 10], colour.repeat(200)).expect("20x10")
    }

    #[test]
    fn a_buffer_of_the_wrong_length_is_refused() {
        let refused = Image::new([20, 10], vec![0; 799]).expect_err("refused");
        assert_eq!(
            refused.to_string(),
            "799 bytes are not 20 x 10 pixels of 4 bytes"
        );
        assert_eq!(Image::new([0, 0], vec![]).map(|i| i.size()), Ok([0, 0]));
    }

    fn with_pixels(mut image: Image, pixels: &[usize], colour: [u8; 4]) -> Image {
        for &pixel in pixels {
            image.rgba[pixel * 4..pixel * 4 + 4].copy_from_slice(&colour);
        }
        image
    }

    #[test]
    fn identical_images_pass_exactly() {
        let image = flat([10, 20, 30, 255]);
        let result = compare(&image, &image, Tolerance::EXACT).expect("same size");
        assert!(result.passed());
        assert_eq!(
            (result.differing, result.max_delta, result.total),
            (0, 0, 200)
        );
    }

    #[test]
    fn one_changed_byte_fails_an_exact_comparison() {
        let golden = flat([10, 20, 30, 255]);
        let actual = with_pixels(golden.clone(), &[7], [10, 21, 30, 255]);
        let result = compare(&actual, &golden, Tolerance::EXACT).expect("same size");
        assert!(!result.passed());
        assert_eq!((result.differing, result.max_delta), (1, 1));
    }

    #[test]
    fn differences_within_the_channel_tolerance_are_not_counted() {
        let golden = flat([10, 20, 30, 255]);
        let actual = flat([12, 18, 30, 255]);
        let result = compare(&actual, &golden, LOOSE).expect("same size");
        assert!(result.passed());
        assert_eq!((result.differing, result.max_delta), (0, 2));
    }

    #[test]
    fn the_fraction_allows_a_few_pixels_and_no_more() {
        let golden = flat([10, 20, 30, 255]);
        let two = with_pixels(golden.clone(), &[0, 199], [90, 20, 30, 255]);
        let three = with_pixels(golden.clone(), &[0, 100, 199], [90, 20, 30, 255]);

        let allowed = compare(&two, &golden, LOOSE).expect("same size");
        assert_eq!((allowed.differing, allowed.allowed), (2, 2));
        assert!(allowed.passed());
        assert!(!compare(&three, &golden, LOOSE).expect("same size").passed());
    }

    #[test]
    fn the_difference_image_marks_changed_pixels_in_red_over_a_dim_golden() {
        let golden = flat([40, 80, 120, 255]);
        let actual = with_pixels(golden.clone(), &[3], [255, 255, 255, 255]);
        let diff = compare(&actual, &golden, Tolerance::EXACT)
            .expect("same size")
            .diff;
        assert_eq!(diff.size, golden.size);
        assert_eq!(diff.rgba[12..16], [255, 0, 0, 255]);
        assert_eq!(diff.rgba[0..4], [10, 20, 30, 255]);
    }

    #[test]
    fn images_of_different_sizes_are_not_compared() {
        let golden = flat([0, 0, 0, 255]);
        let actual = Image::new([10, 10], vec![0; 400]).expect("10x10");
        assert_eq!(
            compare(&actual, &golden, LOOSE).err(),
            Some(SizeMismatch {
                actual: [10, 10],
                golden: [20, 10],
            })
        );
    }

    #[test]
    fn a_png_reads_back_as_it_was_written() {
        let path = std::env::temp_dir().join(format!("golden_image_{}.png", std::process::id()));
        let image = with_pixels(flat([1, 2, 3, 255]), &[5], [250, 251, 252, 128]);
        write_png(&path, &image).expect("written");
        let read = read_png(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(read.expect("read"), image);
    }
}
