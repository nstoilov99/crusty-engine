//! The pictures of the eight materials: four of the ground and four of rock. Each goes on
//! without a seam where it is repeated.

use crate::random;
use image::{ImageFormat, Rgb, RgbImage};
use std::io::Cursor;

/// Materials of the ground, and as many of rocks.
pub const EACH: usize = 4;
/// Of a picture, in pixels.
const SIDE: i32 = 512;

/// The colours of the low and of the high places of each.
const COLORS: [[[u8; 3]; 2]; EACH * 2] = [
    [[52, 66, 34], [98, 112, 58]],
    [[92, 84, 48], [142, 132, 82]],
    [[70, 52, 38], [118, 92, 68]],
    [[82, 80, 76], [138, 134, 126]],
    [[72, 72, 74], [142, 142, 140]],
    [[66, 56, 48], [128, 112, 96]],
    [[44, 46, 50], [96, 100, 106]],
    [[118, 98, 72], [178, 156, 120]],
];

/// The colours of one of the materials and its normals.
pub fn pictures(material: usize) -> [RgbImage; 2] {
    let heights: Vec<f32> = (0..SIDE * SIDE)
        .map(|i| height(i % SIDE, i / SIDE, material as u32))
        .collect();
    let at = |x: i32, y: i32| heights[(y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)) as usize];
    let [low, high] = COLORS[material];
    let colors = |x: u32, y: u32| {
        let part = at(x as i32, y as i32);
        let mix = |i: usize| f32::from(low[i]) * (1.0 - part) + f32::from(high[i]) * part;
        Rgb([0, 1, 2].map(|i| (mix(i) + 0.5) as u8))
    };
    let normals = |x: u32, y: u32| {
        let (x, y) = (x as i32, y as i32);
        const STEEP: f32 = 8.0;
        let right = (at(x - 1, y) - at(x + 1, y)) * STEEP;
        // The second axis of a normal map points up in the picture.
        let up = (at(x, y + 1) - at(x, y - 1)) * STEEP;
        let normal = glam::Vec3::new(right, up, 1.0).normalize();
        Rgb(((normal * 0.5 + 0.5) * 255.0 + 0.5)
            .to_array()
            .map(|part| part as u8))
    };
    let side = SIDE as u32;
    [
        RgbImage::from_fn(side, side, colors),
        RgbImage::from_fn(side, side, normals),
    ]
}

pub fn png(picture: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    let written = picture.write_to(&mut out, ImageFormat::Png);
    written.map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// From 0 to 1.
fn height(x: i32, y: i32, material: u32) -> f32 {
    let (mut sum, mut part) = (0.0, 0.5);
    // Squares of 64 pixels, and down to those of 4.
    for octave in 0..5 {
        let size = 64 >> octave;
        let value = |column: i32, row: i32| {
            let (column, row) = (column % (SIDE / size), row % (SIDE / size));
            (random(column, row, 1_000 + material * 10 + octave) >> 8) as f32 / (1 << 24) as f32
        };
        let along = |at: i32| {
            let at = (at % size) as f32 / size as f32;
            at * at * (3.0 - 2.0 * at)
        };
        let mix = |a: f32, b: f32, along: f32| a + (b - a) * along;
        let (column, row) = (x / size, y / size);
        let above = mix(value(column, row), value(column + 1, row), along(x));
        let below = mix(value(column, row + 1), value(column + 1, row + 1), along(x));
        sum += part * mix(above, below, along(y));
        part *= 0.5;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_on_where_it_is_repeated() {
        let step = |a: f32, b: f32| (a - b).abs();
        for (x, y) in (0..SIDE).flat_map(|at| [(at, SIDE), (SIDE, at)]) {
            let (inside, outside) = (height(x - 1, y - 1, 0), height(x % SIDE, y % SIDE, 0));
            // No more than between two places in the middle.
            assert!(step(inside, outside) < 0.2, "{x}, {y}: {inside} {outside}");
        }
    }
}
