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

fn same_size(actual: [u32; 2], golden: [u32; 2]) -> Result<(), SizeMismatch> {
    match actual == golden {
        true => Ok(()),
        false => Err(SizeMismatch { actual, golden }),
    }
}

/// Some of the pixels of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    size: [u32; 2],
    set: Vec<bool>,
}

impl Mask {
    pub fn all(size: [u32; 2]) -> Self {
        let set = vec![true; size[0] as usize * size[1] as usize];
        Self { size, set }
    }

    pub fn none(size: [u32; 2]) -> Self {
        let set = vec![false; size[0] as usize * size[1] as usize];
        Self { size, set }
    }

    /// Adds the pixels of which a channel differs by more than `channel`.
    pub fn add_differing(&mut self, a: &Image, b: &Image, channel: u8) -> Result<(), SizeMismatch> {
        same_size(a.size, b.size)?;
        same_size(a.size, self.size)?;
        let pixels = a.rgba.as_chunks::<4>().0.iter();
        for ((a, b), set) in pixels.zip(b.rgba.as_chunks::<4>().0).zip(&mut self.set) {
            *set |= a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > channel);
        }
        Ok(())
    }

    /// Adds the pixels of another mask of the same size.
    pub fn add(&mut self, other: &Mask) {
        debug_assert_eq!(self.size, other.size);
        for (set, other) in self.set.iter_mut().zip(&other.set) {
            *set |= other;
        }
    }

    /// With all pixels up to so many away, along x, y or both.
    pub fn widened(&self, by: usize) -> Self {
        let [width, height] = self.size.map(|side| side as usize);
        let mut set = vec![false; self.set.len()];
        for at in (0..self.set.len()).filter(|&at| self.set[at]) {
            let (x, y) = (at % width, at / width);
            for y in y.saturating_sub(by)..=(y + by).min(height - 1) {
                set[y * width + x.saturating_sub(by)..=y * width + (x + by).min(width - 1)]
                    .fill(true);
            }
        }
        Self {
            size: self.size,
            set,
        }
    }

    pub fn count(&self) -> usize {
        self.set.iter().filter(|set| **set).count()
    }
}

pub fn compare(
    actual: &Image,
    golden: &Image,
    tolerance: Tolerance,
) -> Result<Comparison, SizeMismatch> {
    compare_in(actual, golden, tolerance, &Mask::all(golden.size))
}

/// Compares the pixels in `mask` alone. [`Tolerance::fraction`] is a share of them.
pub fn compare_in(
    actual: &Image,
    golden: &Image,
    tolerance: Tolerance,
    mask: &Mask,
) -> Result<Comparison, SizeMismatch> {
    same_size(actual.size, golden.size)?;
    same_size(mask.size, golden.size)?;
    let total = mask.count();
    let mut differing = 0;
    let mut max_delta = 0;
    let mut diff = Vec::with_capacity(golden.rgba.len());
    for ((a, g), &counts) in actual
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(golden.rgba.as_chunks::<4>().0)
        .zip(&mask.set)
    {
        let delta = (0..4).map(|c| a[c].abs_diff(g[c])).max().unwrap_or(0);
        let delta = if counts { delta } else { 0 };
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

/// Side of the window that [`similarity`] looks through, in pixels.
const WINDOW: usize = 11;

/// [`similarity`] has nothing to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoSimilarity {
    Sizes(SizeMismatch),
    /// No window of 11 x 11 pixels fits into the images, around a pixel that counts.
    NoWindow,
}

/// How alike two images look: the mean structural similarity of their
/// brightness, 1 for the same picture (Wang et al. 2004: a Gaussian window of
/// 11 x 11 pixels, sigma 1.5, only where it fits into the image). Alpha does
/// not count.
pub fn similarity(a: &Image, b: &Image) -> Result<f64, NoSimilarity> {
    similarity_in(a, b, &Mask::all(a.size))
}

/// The mean over the windows around the pixels in `mask` alone.
pub fn similarity_in(a: &Image, b: &Image, mask: &Mask) -> Result<f64, NoSimilarity> {
    same_size(a.size, b.size).map_err(NoSimilarity::Sizes)?;
    same_size(mask.size, b.size).map_err(NoSimilarity::Sizes)?;
    let [width, height] = a.size.map(|side| side as usize);
    if width < WINDOW || height < WINDOW {
        return Err(NoSimilarity::NoWindow);
    }
    let (a, b) = (brightness(a), brightness(b));
    let mean = |value: &dyn Fn(f64, f64) -> f64| {
        let values: Vec<f64> = a.iter().zip(&b).map(|(&a, &b)| value(a, b)).collect();
        window_means(&values, width)
    };
    let (mean_a, mean_b) = (mean(&|a, _| a), mean(&|_, b| b));
    let (square_a, square_b) = (mean(&|a, _| a * a), mean(&|_, b| b * b));
    let product = mean(&|a, b| a * b);

    // They keep the quotient steady where both images are dark or flat.
    let (c1, c2) = ((0.01_f64 * 255.0).powi(2), (0.03_f64 * 255.0).powi(2));
    let across = width - WINDOW + 1;
    let around = |i: &usize| {
        let (x, y) = (i % across + WINDOW / 2, i / across + WINDOW / 2);
        mask.set[y * width + x]
    };
    let counted: Vec<usize> = (0..mean_a.len()).filter(around).collect();
    if counted.is_empty() {
        return Err(NoSimilarity::NoWindow);
    }
    let sum: f64 = counted
        .iter()
        .map(|&i| {
            let (a, b) = (mean_a[i], mean_b[i]);
            let variances = square_a[i] - a * a + square_b[i] - b * b;
            let covariance = product[i] - a * b;
            (2.0 * a * b + c1) * (2.0 * covariance + c2) / ((a * a + b * b + c1) * (variances + c2))
        })
        .sum();
    Ok(sum / counted.len() as f64)
}

/// The brightness of each pixel, 0 to 255 (Rec. 601).
fn brightness(image: &Image) -> Vec<f64> {
    let pixels = image.rgba.as_chunks::<4>().0.iter();
    pixels
        .map(|&[r, g, b, _]| 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b))
        .collect()
}

/// The weighted mean of each window that fits into the image, by rows.
fn window_means(values: &[f64], width: usize) -> Vec<f64> {
    let bell: [f64; WINDOW] = std::array::from_fn(|i| {
        let distance = i as f64 - (WINDOW / 2) as f64;
        (-distance * distance / (2.0 * 1.5 * 1.5)).exp()
    });
    let total: f64 = bell.iter().sum();
    let bell = bell.map(|weight| weight / total);

    // A Gaussian is the product of one along x and one along y.
    let along_x: Vec<f64> = values
        .chunks_exact(width)
        .flat_map(|row| row.windows(WINDOW))
        .map(|window| window.iter().zip(&bell).map(|(v, w)| v * w).sum())
        .collect();
    let width = width - WINDOW + 1;
    (0..along_x.len() - (WINDOW - 1) * width)
        .map(|i| (0..WINDOW).map(|y| along_x[i + y * width] * bell[y]).sum())
        .collect()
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

    /// A 16 x 13 image whose size differs in x and y, and is more than one
    /// window in both.
    fn drawn(colour: impl Fn(u8, u8) -> [u8; 3]) -> Image {
        let pixels = (0..13).flat_map(|y| (0..16).map(move |x| (x, y)));
        let rgba = pixels.flat_map(|(x, y)| {
            let [r, g, b] = colour(x, y);
            [r, g, b, 255]
        });
        Image::new([16, 13], rgba.collect()).expect("16x13")
    }

    /// The expected values come from a script that is not this code: it goes
    /// through every window pixel by pixel with the formula of the paper.
    #[test]
    fn similarity_has_the_values_of_the_paper() {
        let ramp = drawn(|x, y| [x * 16, y * 19, 128]);
        let check = |light: u8, dark: u8| {
            drawn(move |x, y| {
                [if (x / 2 + y / 2) % 2 == 1 {
                    light
                } else {
                    dark
                }; 3]
            })
        };
        let edge = |at: u8| {
            drawn(move |x, _| {
                if x >= at {
                    [250, 200, 40]
                } else {
                    [10, 30, 60]
                }
            })
        };
        for (name, a, b, expected) in [
            ("ramp and check", ramp, check(230, 20), 0.004950515234267276),
            ("an edge one pixel on", edge(8), edge(9), 0.4544265803618602),
            (
                "a check and its inverse",
                check(230, 20),
                check(25, 235),
                -0.9939208701110819,
            ),
        ] {
            for (a, b) in [(&a, &b), (&b, &a)] {
                let found = similarity(a, b).expect("comparable");
                assert!((found - expected).abs() < 1e-9, "{name}: {found}");
            }
        }
    }

    #[test]
    fn the_same_picture_has_a_similarity_of_one() {
        let ramp = drawn(|x, y| [x * 16, y * 19, 128]);
        let found = similarity(&ramp, &ramp).expect("comparable");
        assert!((found - 1.0).abs() < 1e-12, "{found}");
    }

    #[test]
    fn flat_pictures_differ_by_their_brightness_alone() {
        let found = similarity(&drawn(|_, _| [100; 3]), &drawn(|_, _| [150; 3]));
        let c1 = 2.55_f64 * 2.55;
        let expected = (2.0 * 100.0 * 150.0 + c1) / (100.0 * 100.0 + 150.0 * 150.0 + c1);
        assert!((found.expect("comparable") - expected).abs() < 1e-9);
    }

    #[test]
    fn similarity_wants_one_size_and_a_whole_window() {
        let small = flat([0; 4]);
        let other = drawn(|_, _| [0; 3]);
        assert_eq!(similarity(&small, &small), Err(NoSimilarity::NoWindow));
        assert_eq!(
            similarity(&small, &other),
            Err(NoSimilarity::Sizes(SizeMismatch {
                actual: [20, 10],
                golden: [16, 13],
            }))
        );
    }

    #[test]
    fn a_mask_has_the_pixels_that_differ_and_those_around_them() {
        let golden = flat([10, 20, 30, 255]);
        // The first pixel, and one in the fifth row, 20 to a row.
        let actual = with_pixels(golden.clone(), &[0, 89], [10, 23, 30, 255]);
        let mut mask = Mask::none([20, 10]);
        assert_eq!(mask.add_differing(&actual, &golden, 3), Ok(()));
        assert_eq!(mask.count(), 0);
        assert_eq!(mask.add_differing(&actual, &golden, 2), Ok(()));
        assert_eq!(mask.count(), 2);
        // What an earlier picture has added stays.
        assert_eq!(mask.add_differing(&golden, &golden, 2), Ok(()));
        assert_eq!(mask.count(), 2);

        let widened = mask.widened(1);
        assert_eq!(widened.count(), 4 + 9);
        let around = [0, 1, 20, 21, 68, 69, 70, 88, 89, 90, 108, 109, 110];
        assert!(around.iter().all(|&pixel| widened.set[pixel]));
        let small = Image::new([1, 1], vec![0; 4]).expect("1x1");
        assert!(mask.add_differing(&small, &small, 0).is_err());
    }

    #[test]
    fn only_the_pixels_in_the_mask_are_compared() {
        let golden = flat([10, 20, 30, 255]);
        let mut covered = Mask::none([20, 10]);
        let passed_by: Vec<usize> = (40..60).collect();
        let thing = with_pixels(golden.clone(), &passed_by, [200; 4]);
        assert_eq!(covered.add_differing(&thing, &golden, 2), Ok(()));

        // Elsewhere anything may be.
        let elsewhere = with_pixels(golden.clone(), &[0, 100], [90; 4]);
        let found = compare_in(&elsewhere, &golden, LOOSE, &covered).expect("same size");
        assert_eq!((found.differing, found.total), (0, 20));
        // A trail of three levels, in a pixel. Of the whole image that would be allowed.
        let trail = with_pixels(golden.clone(), &[41], [13, 23, 33, 255]);
        let found = compare_in(&trail, &golden, LOOSE, &covered).expect("same size");
        assert!(!found.passed());
        assert!(compare(&trail, &golden, LOOSE).expect("same size").passed());
    }

    #[test]
    fn the_similarity_of_a_part_is_that_of_the_windows_around_its_pixels() {
        let edge = |at: u8| {
            drawn(move |x, _| {
                if x >= at {
                    [250, 200, 40]
                } else {
                    [10, 30, 60]
                }
            })
        };
        // A 16 x 13 image has windows around x 5 to 10 and y 5 to 7.
        let mut whole = 0.0;
        for x in 5..=10 {
            let mut column = Mask::none([16, 13]);
            (5..=7).for_each(|y| column.set[y * 16 + x] = true);
            whole += similarity_in(&edge(8), &edge(9), &column).expect("windows") / 6.0;
        }
        let expected = similarity(&edge(8), &edge(9)).expect("comparable");
        assert!((whole - expected).abs() < 1e-12);

        let mut border = Mask::none([16, 13]);
        border.set[0] = true;
        let found = similarity_in(&edge(8), &edge(9), &border);
        assert_eq!(found, Err(NoSimilarity::NoWindow));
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
