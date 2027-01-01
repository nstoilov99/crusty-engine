//! Makes of a picture what the GPU reads: smaller and smaller copies of it, each in
//! compressed blocks. The bytes are the same on every system.

use super::file::{Form, Holds, Texels};
use image::RgbaImage;
use std::error::Error;
use std::sync::LazyLock;
use texture_compressor::{encode_parallel, Effort, Format, ImageView, Settings};

/// As numbers that can be averaged: light, or a direction.
type Texel = [f32; 4];

/// A mip level, row after row.
struct Level {
    size: [usize; 2],
    texels: Vec<Texel>,
}

pub(crate) fn cook(picture: &RgbaImage, holds: Holds) -> Result<Texels, Box<dyn Error>> {
    let is_grey = |[r, g, b, _]: [u8; 4]| r == g && g == b;
    let form = match holds {
        Holds::Color => Form::Bc7Srgb,
        Holds::Normal => Form::Bc5,
        Holds::Data if picture.pixels().all(|pixel| is_grey(pixel.0)) => Form::Bc4,
        Holds::Data => Form::Bc7,
    };
    let (width, height) = picture.dimensions();
    if width == 0 || height == 0 {
        return Err("it has no texels".into());
    }

    // The first is the picture itself, which nothing was rounded in.
    let mut bytes = compress(picture.as_raw(), [width, height], form)?;
    let size = [width as usize, height as usize];
    let mut level = Level {
        size,
        texels: Vec::new(),
    };
    while level.size != [1, 1] {
        level = if level.texels.is_empty() {
            let picture = picture.as_raw().as_chunks::<4>().0;
            half(size, |at| decode(picture[at], holds))
        } else {
            half(level.size, |at| level.texels[at])
        };
        if holds == Holds::Normal {
            level.texels.iter_mut().for_each(normalize);
        }
        let texels = level.texels.iter();
        let rgba: Vec<u8> = texels.flat_map(|texel| encode(*texel, holds)).collect();
        bytes.extend(compress(&rgba, level.size.map(|size| size as u32), form)?);
    }
    let whole = level.texels.first().copied();
    let [r, g, b, _] = whole.unwrap_or_else(|| decode(picture.get_pixel(0, 0).0, holds));
    Ok(Texels {
        form,
        size: [width, height],
        mean: [r, g, b],
        bytes,
    })
}

fn compress(rgba: &[u8], [width, height]: [u32; 2], form: Form) -> Result<Vec<u8>, Box<dyn Error>> {
    let texels = rgba.as_chunks::<4>().0.iter();
    let channels: Vec<u8>;
    let row = width as usize;
    let (format, image) = match form {
        Form::Bc4 => {
            channels = texels.map(|[r, ..]| *r).collect();
            (Format::Bc4, ImageView::r8(&channels, width, height, row))
        }
        Form::Bc5 => {
            channels = texels.flat_map(|[r, g, ..]| [*r, *g]).collect();
            let image = ImageView::rg8(&channels, width, height, row * 2);
            (Format::Bc5, image)
        }
        // The alpha of data is nothing that is read, and would take from the rest.
        Form::Bc7 => {
            channels = texels.flat_map(|[r, g, b, _]| [*r, *g, *b, 255]).collect();
            let image = ImageView::rgba8(&channels, width, height, row * 4);
            (Format::Bc7, image)
        }
        Form::Bc7Srgb => {
            let image = ImageView::rgba8(rgba, width, height, row * 4);
            (Format::Bc7, image)
        }
    };
    Ok(encode_parallel(
        image?,
        &Settings::new(format, Effort::Balanced),
    )?)
}

/// The next level: each texel is the average of those it covers.
fn half([width, height]: [usize; 2], texel: impl Fn(usize) -> Texel) -> Level {
    let size = [(width / 2).max(1), (height / 2).max(1)];
    let columns: Vec<_> = (0..size[0]).map(|x| covered(width, x)).collect();
    let mut texels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        let rows = covered(height, y);
        for columns in &columns {
            let mut sum = [0.0; 4];
            for (y, in_y) in rows {
                for (x, in_x) in columns {
                    if in_y * in_x > 0.0 {
                        let texel = texel(y * width + x);
                        for (sum, value) in sum.iter_mut().zip(texel) {
                            *sum += value * in_y * in_x;
                        }
                    }
                }
            }
            texels.push(sum);
        }
    }
    Level { size, texels }
}

/// Which of `len` texels in a row the one at `at` covers in the next level, and how much
/// of it each is. Of an odd number, each covers a little more than two.
fn covered(len: usize, at: usize) -> [(usize, f32); 3] {
    let half = len / 2;
    if half == 0 {
        [(0, 1.0), (0, 0.0), (0, 0.0)]
    } else if len.is_multiple_of(2) {
        [(2 * at, 0.5), (2 * at + 1, 0.5), (0, 0.0)]
    } else {
        let part = |texels: usize| texels as f32 / len as f32;
        [
            (2 * at, part(half - at)),
            (2 * at + 1, part(half)),
            (2 * at + 2, part(at + 1)),
        ]
    }
}

/// Light by the byte that stands for it.
static LIGHT: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|byte| light(byte as f64)));
/// Where the next byte begins.
static NEXT_BYTE: LazyLock<[f32; 255]> =
    LazyLock::new(|| std::array::from_fn(|byte| light(byte as f64 + 0.5)));

fn light(byte: f64) -> f32 {
    let encoded = byte / 255.0;
    let light = match encoded <= 0.04045 {
        true => encoded / 12.92,
        // That of the standard library differs between systems.
        false => libm::pow((encoded + 0.055) / 1.055, 2.4),
    };
    light as f32
}

fn decode([r, g, b, a]: [u8; 4], holds: Holds) -> Texel {
    let number = |byte| f32::from(byte) / 255.0;
    match holds {
        Holds::Color => {
            let light = |byte| LIGHT[usize::from(byte)];
            [light(r), light(g), light(b), number(a)]
        }
        // As the shader does.
        Holds::Normal => {
            let (x, y) = (number(r) * 2.0 - 1.0, number(g) * 2.0 - 1.0);
            [x, y, (1.0 - x * x - y * y).max(0.0).sqrt(), 0.0]
        }
        Holds::Data => [r, g, b, a].map(number),
    }
}

fn encode([x, y, z, a]: Texel, holds: Holds) -> [u8; 4] {
    let byte = |number: f32| (number * 255.0 + 0.5) as u8;
    match holds {
        Holds::Color => {
            let of_light = |light| NEXT_BYTE.partition_point(|next| *next <= light) as u8;
            [of_light(x), of_light(y), of_light(z), byte(a)]
        }
        Holds::Normal => [byte(x * 0.5 + 0.5), byte(y * 0.5 + 0.5), 0, 0],
        Holds::Data => [x, y, z, a].map(byte),
    }
}

fn normalize(normal: &mut Texel) {
    let [x, y, z, _] = *normal;
    let length = (x * x + y * y + z * z).sqrt();
    *normal = match length > 1e-6 {
        true => [x / length, y / length, z / length, 0.0],
        false => [0.0, 0.0, 1.0, 0.0],
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::hash::fnv1a_64;
    use image::Rgba;

    /// Waves of several sizes with some noise, as a rough surface has them.
    fn height(x: u32, y: u32, size: u32) -> f32 {
        // Of whole numbers, since the sine differs between systems.
        let wave = |at: u32| {
            let at = (at % size) as f32 / size as f32 * 2.0 - 1.0;
            4.0 * at * (1.0 - at.abs())
        };
        let noise = fnv1a_64(&[x.to_le_bytes(), y.to_le_bytes()].concat()) % 1000;
        let octaves = (1..5).map(|octave| {
            let times = 1 << octave;
            wave(x * times + octave) * wave(y * times + 7 * octave) / times as f32
        });
        octaves.sum::<f32>() + noise as f32 / 20_000.0
    }

    fn rock(size: u32) -> RgbaImage {
        RgbaImage::from_fn(size, size, |x, y| {
            let light = (height(x, y, size) * 0.8 + 0.5).clamp(0.0, 1.0);
            let bytes = [
                light * 200.0 + 30.0,
                light * light * 160.0 + 40.0,
                light * 90.0,
            ];
            Rgba([bytes[0] as u8, bytes[1] as u8, bytes[2] as u8, 255])
        })
    }

    fn normals(size: u32) -> RgbaImage {
        RgbaImage::from_fn(size, size, |x, y| {
            let at = |x, y| height(x % size, y % size, size);
            let dx = at(x + size - 1, y) - at(x + 1, y);
            let dy = at(x, y + size - 1) - at(x, y + 1);
            let mut normal = [dx * 8.0, dy * 8.0, 1.0, 0.0];
            normalize(&mut normal);
            let byte = |number: f32| ((number * 0.5 + 0.5) * 255.0 + 0.5) as u8;
            Rgba([byte(normal[0]), byte(normal[1]), byte(normal[2]), 255])
        })
    }

    /// The largest level as a decoder that is not ours reads it.
    fn largest(texels: &Texels) -> Vec<[u8; 4]> {
        let [width, height] = texels.size.map(|size| size as usize);
        let size = texels.form.format().block_size() as usize;
        let mut read = vec![[0; 4]; width * height];
        for (index, block) in texels.bytes.chunks(size).enumerate() {
            let across = width.div_ceil(4);
            let (left, top) = (index % across * 4, index / across * 4);
            if top >= height {
                break;
            }
            let mut decoded = [[0u8; 4]; 16];
            match texels.form {
                Form::Bc5 => {
                    let mut pairs = [0; 32];
                    bcdec_rs::bc5(block, &mut pairs, 8, false);
                    for (texel, pair) in decoded.iter_mut().zip(pairs.as_chunks::<2>().0) {
                        *texel = [pair[0], pair[1], 0, 0];
                    }
                }
                Form::Bc4 => {
                    let mut greys = [0; 16];
                    bcdec_rs::bc4(block, &mut greys, 4, false);
                    decoded = greys.map(|grey| [grey, grey, grey, 255]);
                }
                _ => bcdec_rs::bc7(block, decoded.as_flattened_mut(), 16),
            }
            for (at, texel) in decoded.iter().enumerate() {
                let (x, y) = (left + at % 4, top + at / 4);
                if x < width && y < height {
                    read[y * width + x] = *texel;
                }
            }
        }
        read
    }

    /// How far it is from the picture, in decibels: more is closer.
    fn decibels(picture: &RgbaImage, read: &[[u8; 4]]) -> f64 {
        let pixels = picture.pixels().zip(read);
        let channels = pixels.flat_map(|(pixel, read)| pixel.0.into_iter().zip(*read).take(3));
        let apart = channels.map(|(a, b)| f64::from(a.abs_diff(b)).powi(2));
        let mean = apart.sum::<f64>() / (read.len() * 3) as f64;
        10.0 * (255.0 * 255.0 / mean.max(1e-9)).log10()
    }

    fn content(path: &str) -> RgbaImage {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        image::open(folder.join(path)).expect(path).to_rgba8()
    }

    #[test]
    fn what_is_cooked_looks_like_the_picture() {
        let duck = content("models/Duck_blinn3-fx_albedo.png");
        for (name, picture) in [
            ("duck", duck),
            ("sprite", content("textures/sprite.png")),
            ("rock", rock(256)),
        ] {
            for holds in [Holds::Color, Holds::Data] {
                let cooked = cook(&picture, holds).expect(name);
                let decibels = decibels(&picture, &largest(&cooked));
                assert!(decibels >= 38.0, "{name} as {holds:?}: {decibels:.1} dB");
            }
        }
        let grey = RgbaImage::from_fn(64, 64, |x, y| {
            let grey = (height(x, y, 64) * 100.0 + 128.0) as u8;
            Rgba([grey, grey, grey, 255])
        });
        let cooked = cook(&grey, Holds::Data).expect("grey");
        assert_eq!(cooked.form, Form::Bc4);
        let decibels = decibels(&grey, &largest(&cooked));
        assert!(decibels >= 38.0, "grey: {decibels:.1} dB");
    }

    #[test]
    fn a_normal_points_where_it_did() {
        let picture = normals(256);
        let cooked = cook(&picture, Holds::Normal).expect("normals");
        let read = largest(&cooked);
        let mut apart = 0.0;
        for (pixel, read) in picture.pixels().zip(&read) {
            let [a, b] = [pixel.0, *read].map(|texel| {
                let [x, y, z, _] = decode(texel, Holds::Normal);
                glam::Vec3::new(x, y, z).normalize()
            });
            apart += f64::from(a.angle_between(b).to_degrees());
        }
        let apart = apart / read.len() as f64;
        assert!(apart <= 2.0, "{apart:.2} degrees on average");
    }

    /// CI runs this on Linux and on Windows, so both have to make these.
    #[test]
    fn the_bytes_are_the_same_on_every_system() {
        let made = [Holds::Color, Holds::Normal, Holds::Data].map(|holds| {
            let picture = match holds {
                Holds::Normal => normals(97),
                _ => rock(97),
            };
            let file = cook(&picture, holds).expect("cooked").to_file();
            format!("{:016x}", fnv1a_64(&file))
        });
        assert_eq!(
            made,
            ["16e6fc8993bca07f", "809dc0300e07b322", "4c6e692376297a88"]
        );
    }

    /// Before anything is rounded to a byte or packed into a block.
    #[test]
    fn the_mean_is_that_of_the_light() {
        let halves = RgbaImage::from_fn(6, 5, |x, _| match x < 3 {
            true => Rgba([0, 255, 188, 255]),
            false => Rgba([255, 255, 0, 255]),
        });
        let mean = |holds| cook(&halves, holds).expect("cooked").mean;
        let [r, g, b] = mean(Holds::Color);
        assert!((r - 0.5).abs() < 1e-6 && (g - 1.0).abs() < 1e-6, "{r} {g}");
        assert!((b - light(188.0) / 2.0).abs() < 1e-6, "{b}");
        let [_, _, b] = mean(Holds::Data);
        assert!((b - 188.0 / 255.0 / 2.0).abs() < 1e-6, "{b}");
        let one = RgbaImage::from_pixel(1, 1, Rgba([255, 0, 188, 255]));
        let one = cook(&one, Holds::Color).expect("cooked");
        assert_eq!(one.mean, [1.0, 0.0, light(188.0)]);
    }

    #[test]
    fn a_size_that_is_no_power_of_two_has_every_level() {
        for size in [[1, 1], [1, 7], [5, 3], [100, 60]] {
            let [width, height] = size;
            let picture = RgbaImage::from_pixel(width, height, Rgba([200, 100, 50, 255]));
            let cooked = cook(&picture, Holds::Color).expect("cooked");
            let file = cooked.to_file();
            assert_eq!(Texels::from_file(file).expect("whole"), cooked, "{size:?}");
        }
    }

    #[test]
    fn a_level_is_the_average_of_the_light_above_it() {
        // Every texel counts the same, also of an odd number.
        for len in 1..20 {
            let mut parts = vec![0.0; len];
            for at in 0..(len / 2).max(1) {
                let covered = covered(len, at);
                let sum: f32 = covered.iter().map(|(_, part)| part).sum();
                assert!((sum - 1.0).abs() < 1e-6, "{len} {at}");
                for (texel, part) in covered {
                    parts[texel] += part;
                }
            }
            let each = parts[0];
            assert!(
                parts.iter().all(|part| (part - each).abs() < 1e-6),
                "{parts:?}"
            );
        }
        // Black and white are half the light, which is not the byte in the middle.
        let picture = [[0, 0, 0, 255], [255; 4]];
        let grey = |holds| {
            let level = half([2, 1], |at| decode(picture[at], holds));
            encode(level.texels[0], holds)[0]
        };
        assert_eq!((grey(Holds::Color), grey(Holds::Data)), (188, 128));
        for byte in 0..=255 {
            let color = [byte, byte, byte, byte];
            assert_eq!(encode(decode(color, Holds::Color), Holds::Color), color);
        }
    }
}
