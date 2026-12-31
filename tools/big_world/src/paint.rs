//! What the painted world is painted with: patches of three grounds, and paths of the fourth.

use crate::height::{noise, ONE};
use crate::project::material_path;
use crate::textures;
use game_shared::hash::fnv1a_64;
use game_shared::paint::{
    Far, PaintList, PaintMaterial, PaintedSector, Texel, Weights, PAINT_LIST_VERSION, SECTOR_METRES,
};
use glam::IVec2;

/// How wide a picture of each ground is, in metres.
const METRES: [f32; textures::EACH] = [8.0, 6.0, 10.0, 4.0];

/// The weights at a place in metres. There are some everywhere.
fn weights(at: IVec2) -> Texel {
    let IVec2 { x, y } = at;
    // The paths go along the flight and across it, so they are 2 m wide, and an edge of 70 cm.
    let bend = |along: i32| (noise(along, 0, 90) * 60 / ONE) as i32;
    let on_path = |across: i32, apart: i32| match across.rem_euclid(apart) {
        1..=3 => 255,
        0 | 4 => 128,
        _ => 0,
    };
    let path = on_path(x - y + bend(x + y), 160).max(on_path(x + y + bend(x - y), 420));
    // Patches with an edge that is a few metres wide.
    let patch = |x: i32, period: i32| {
        let part = (noise(x, y, period) - ONE / 2) * 5 + ONE / 2;
        (part.clamp(0, ONE) * 255 / ONE) as i32
    };
    let second = (255 - path) * patch(x, 40) / 255;
    let third = (255 - path - second) * patch(x + 7_000, 70) / 255;
    [255 - path - second - third, second, third, path].map(|weight| weight as u8)
}

/// The two files of a sector, and what the list says of them.
pub fn sector(name: &str, at: IVec2) -> (PaintedSector, [Vec<u8>; 2]) {
    let weights = Weights::new(|x, y| weights(at * SECTOR_METRES + IVec2::new(x, y)));
    let bytes = weights.to_bytes();
    let sector = PaintedSector::new(name, at.into(), fnv1a_64(&bytes));
    (sector, [bytes, Far::of(&weights).to_bytes()])
}

pub fn list(sectors: Vec<PaintedSector>) -> PaintList {
    let material = |(i, metres)| PaintMaterial {
        material: material_path(i),
        metres,
    };
    PaintList {
        version: PAINT_LIST_VERSION,
        materials: METRES.into_iter().enumerate().map(material).collect(),
        sectors,
    }
}
