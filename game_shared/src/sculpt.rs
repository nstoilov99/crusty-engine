//! Hills made by hand: what a stroke of the brush does to the heights of a world. The same
//! places give the same heights in every bit, on every system.

use glam::{DVec2, IVec2};
use std::ops::RangeInclusive;

use crate::brush::{Brush, DabPath};
use crate::collision::heights::SPACING;
use crate::terrain::{HeightChange, Terrain, HIGHEST};

/// Between two heights, in centimetres.
const GRID: i32 = (SPACING * 100.0) as i32;
/// How much of its radius a brush at its full strength raises the ground each time that it
/// comes down: so a hill is as steep with a large one as with a small one.
const RISE: f32 = 0.05;
/// What part of the way to its height a brush at its full strength flattens each time. Over a
/// place in its middle it comes down about eight times, and that is nine tenths.
const FLATTENS: f32 = 0.25;
/// The radius of a brush, in centimetres. A smaller one could miss all heights around it.
pub const RADIUS: RangeInclusive<u32> = 200..=30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Raise,
    Lower,
    /// Towards the mean of the heights around.
    Smooth,
    /// Towards the height at which the stroke began.
    Flatten,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sculpt {
    pub tool: Tool,
    pub brush: Brush,
    /// From 0 to 1.
    pub strength: f32,
}

impl Sculpt {
    /// The brush comes down once, at a place in centimetres. It flattens to `level`.
    fn press(&self, ground: &mut Terrain, at: IVec2, level: Option<f32>) {
        let strength = self.strength.clamp(0.0, 1.0);
        let rise = strength * RISE * self.brush.radius as f32 / 100.0;
        // All are read before the first is written.
        let around = (self.tool == Tool::Smooth).then(|| Around::new(ground, &self.brush, at));
        let new = self.brush.touched(at, GRID).filter_map(|(at, weight)| {
            let old = ground.height(at)?;
            let part = strength * weight;
            let new = match (self.tool, &around) {
                (Tool::Raise, _) => old + rise * weight,
                (Tool::Lower, _) => old - rise * weight,
                (Tool::Flatten, _) => old + (level? - old) * (FLATTENS * part),
                (Tool::Smooth, around) => old + around.as_ref()?.mean_above(at, old) * part,
            };
            Some((at, new.clamp(-HIGHEST, HIGHEST)))
        });
        for (at, new) in new.collect::<Vec<_>>() {
            ground.set(at, new);
        }
    }
}

/// The heights under a brush and beside it, each of which is read many times.
struct Around {
    from: IVec2,
    side: i32,
    heights: Vec<Option<f32>>,
    /// How far around a place its mean goes. More for a large brush, which has long hills
    /// under it.
    reach: i32,
}

impl Around {
    fn new(ground: &Terrain, brush: &Brush, at: IVec2) -> Self {
        let reach = (brush.radius / 1_000).clamp(1, 4) as i32;
        let half = brush.radius as i32 / GRID + 1 + reach;
        let from = at.div_euclid(IVec2::splat(GRID)) - half;
        // One more, for a brush between two places.
        let side = 2 * half + 2;
        let places = (0..side * side).map(|i| from + IVec2::new(i % side, i / side));
        Self {
            from,
            side,
            heights: places.map(|at| ground.height(at)).collect(),
            reach,
        }
    }

    /// How far the mean of the heights around a place is above its own, as far as there is
    /// ground. On flat ground that is exactly nothing.
    fn mean_above(&self, at: IVec2, own: f32) -> f32 {
        let (mut count, mut sum) = (0.0, 0.0);
        let from = at - self.from - self.reach;
        for y in from.y..=from.y + 2 * self.reach {
            for x in from.x..=from.x + 2 * self.reach {
                if let Some(height) = self.heights[(y * self.side + x) as usize] {
                    count += 1.0;
                    sum += height - own;
                }
            }
        }
        sum / count
    }
}

/// From the press of the mouse button to its release.
#[derive(Debug, Clone)]
pub struct Stroke {
    sculpt: Sculpt,
    path: DabPath,
    before: Terrain,
    /// The height where it began, to flatten to.
    level: Option<f32>,
}

impl Stroke {
    /// `ground` is that of now. The mouse finds its places on that until the end.
    pub fn new(mut sculpt: Sculpt, ground: &Terrain) -> Self {
        let radius = &mut sculpt.brush.radius;
        *radius = (*radius).clamp(*RADIUS.start(), *RADIUS.end());
        Self {
            sculpt,
            path: DabPath::new(&sculpt.brush),
            before: ground.clone(),
            level: None,
        }
    }

    pub fn sculpt(&self) -> Sculpt {
        self.sculpt
    }

    pub fn before(&self) -> &Terrain {
        &self.before
    }

    /// The mouse goes in a straight line to a place in metres. Whether the brush came down.
    pub fn go_to(&mut self, ground: &mut Terrain, to: DVec2) -> bool {
        let places = self.path.go_to(to);
        for at in &places {
            self.press(ground, *at);
        }
        !places.is_empty()
    }

    /// The brush comes down at a place in centimetres.
    pub fn press(&mut self, ground: &mut Terrain, at: IVec2) {
        if self.sculpt.tool == Tool::Flatten && self.level.is_none() {
            // `None` until it reaches the ground.
            self.level = self.before.ground_at(at.as_vec2() / 100.0);
        }
        self.sculpt.press(ground, at, self.level);
    }

    /// The brush comes down where the mouse is. Whether that is on the ground.
    pub fn press_again(&mut self, ground: &mut Terrain) -> bool {
        self.path.at().map(|at| self.press(ground, at)).is_some()
    }

    /// The mouse left the ground.
    pub fn lift(&mut self) {
        self.path.lift();
    }

    /// All that it did by now.
    pub fn change(&self, ground: &Terrain) -> HeightChange {
        ground.changes_since(&self.before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::fnv1a_64;
    use crate::terrain::{Sector, SECTOR_CELLS, SECTOR_SQUARES};

    fn height_at(at: IVec2) -> f32 {
        ((at.x * 3 - at.y * 7).rem_euclid(40) as f32) * 0.25 - 3.0
    }

    /// Two sectors by two around the origin.
    fn ground() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from) {
            let from = at * SECTOR_SQUARES;
            let height = |x, y| height_at(from + IVec2::new(x, y));
            terrain.insert(at, Sector::new("a.material", height));
        }
        terrain
    }

    fn sculpt(tool: Tool, radius: u32) -> Sculpt {
        let brush = Brush {
            radius,
            falloff: 0.6,
        };
        Sculpt {
            tool,
            brush,
            strength: 0.7,
        }
    }

    #[test]
    fn while_it_is_held_the_brush_comes_down_where_the_mouse_is() {
        let sculpt = sculpt(Tool::Raise, 1_000);
        let mut ground = ground();
        let mut stroke = Stroke::new(sculpt, &ground);
        assert!(!stroke.press_again(&mut ground), "nowhere yet");
        assert!(stroke.go_to(&mut ground, DVec2::ZERO));
        // Not far enough for the next one.
        assert!(!stroke.go_to(&mut ground, DVec2::new(2.0, 0.0)));
        assert!(stroke.press_again(&mut ground));
        assert_eq!(ground, after(sculpt, &[(0, 0), (200, 0)]));
        stroke.lift();
        assert!(!stroke.press_again(&mut ground));
    }

    /// With the brush down at each of these places in centimetres.
    fn after(sculpt: Sculpt, places: &[(i32, i32)]) -> Terrain {
        let mut ground = ground();
        let mut stroke = Stroke::new(sculpt, &ground);
        for at in places {
            stroke.press(&mut ground, (*at).into());
        }
        ground
    }

    fn hash(ground: &Terrain) -> u64 {
        let bytes = ground.sectors().map(|(_, sector)| sector.to_bytes());
        fnv1a_64(&bytes.collect::<Vec<_>>().concat())
    }

    /// Over the corner of the four sectors, and one in the negative half of the world.
    const CORNER: [(i32, i32); 4] = [(-450, 120), (-125, 33), (200, -54), (525, -141)];
    const NEGATIVE: [(i32, i32); 3] = [(-9001, -7003), (-8676, -7003), (-8351, -6800)];

    /// Another number here says that the brush does something else than before, or something
    /// else on this system.
    #[test]
    fn a_stroke_gives_the_same_bits_everywhere() {
        let hashes = [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten].map(|tool| {
            [&CORNER[..], &NEGATIVE]
                .map(|places| format!("{:016x}", hash(&after(sculpt(tool, 1300), places))))
        });
        assert_eq!(hashes.concat(), PINNED);
    }

    const PINNED: [&str; 8] = [
        "ef7ce45a3ca226e1",
        "c2a4f1e7b4cbd370",
        "fde2fc5c74502113",
        "760cb3071e6b759c",
        "58805cdda46d425e",
        "03c102ce35771d81",
        "11c9711dbe6a95bd",
        "ea07ab52d463469c",
    ];

    #[test]
    fn a_stroke_over_a_corner_leaves_no_crack_and_an_undo_gives_the_bytes_back() {
        for places in [&CORNER[..], &NEGATIVE] {
            for tool in [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten] {
                let before = ground();
                let mut ground = after(sculpt(tool, 1300), places);
                assert_eq!(ground.check_edges(), Ok(()));
                let change = ground.changes_since(&before);
                assert!(!change.is_empty());
                let done = hash(&ground);
                change.revert(&mut ground);
                assert_eq!(hash(&ground), hash(&before), "{tool:?}");
                change.apply(&mut ground);
                assert_eq!(hash(&ground), done, "{tool:?}");
            }
        }
    }

    #[test]
    fn a_way_with_more_stops_is_the_same_stroke() {
        let go = |stops: &[f64]| {
            let mut ground = ground();
            let mut stroke = Stroke::new(sculpt(Tool::Smooth, 600), &ground);
            for part in stops {
                stroke.go_to(&mut ground, DVec2::new(64.0, -32.0) * *part);
            }
            hash(&ground)
        };
        let halves: Vec<f64> = (0..=64).map(|at| f64::from(at) / 64.0).collect();
        assert_eq!(go(&[0.0, 1.0]), go(&halves));
    }

    #[test]
    fn each_tool_does_what_it_is_called() {
        let at = IVec2::new(5, 5);
        let place = [(1000, 1000)];
        let height = |ground: &Terrain| ground.height(at).expect("ground");
        let before = height(&ground());
        let after = |tool, times: usize| {
            let places = place.repeat(times);
            height(&self::after(sculpt(tool, 1000), &places))
        };
        // 0.7 of a twentieth of 10 m, in the middle of the brush.
        assert!((after(Tool::Raise, 1) - before - 0.35).abs() < 1e-5);
        assert!((after(Tool::Lower, 2) - before + 0.7).abs() < 1e-5);
        let flat = self::after(sculpt(Tool::Flatten, 1000), &place.repeat(120));
        for step in [(0, 0), (1, 0), (-1, 1)].map(IVec2::from) {
            let height = flat.height(at + step).expect("ground");
            assert!((height - before).abs() < 1e-3, "{height}");
        }
        let smooth = self::after(sculpt(Tool::Smooth, 1000), &place.repeat(120));
        let steps = |ground: &Terrain| {
            let next = ground.height(at + IVec2::X).expect("ground");
            (next - height(ground)).abs()
        };
        assert!(steps(&smooth) < steps(&ground()));
        // It ends where a file of heights ends.
        assert_eq!(after(Tool::Raise, 100_000), HIGHEST);
    }

    #[test]
    fn beside_the_world_nothing_happens() {
        let before = ground();
        let outside = after(sculpt(Tool::Flatten, 1300), &[(40_000, 0)]);
        assert!(outside.changes_since(&before).is_empty());
        // One that comes in from there flattens to the ground where it meets it.
        let edge = SECTOR_SQUARES * GRID;
        let inside = IVec2::new(edge - 900, 100);
        let level = before.ground_at(inside.as_vec2() / 100.0).expect("ground");
        let after = after(
            sculpt(Tool::Flatten, 1300),
            &[(edge + 900, 100), inside.into()],
        );
        let at = IVec2::new(inside.x / GRID, 1);
        let off = |ground: &Terrain| (ground.height(at).expect("ground") - level).abs();
        assert!(
            off(&after) < off(&before),
            "{} and {}",
            off(&after),
            off(&before)
        );
    }

    #[test]
    fn flat_ground_stays_as_it_is_when_it_is_smoothed() {
        let mut ground = Terrain::default();
        ground.insert(IVec2::ZERO, Sector::new("", |_, _| 0.1 + 0.2));
        for radius in [200, 1_300, 5_000] {
            let mut stroke = Stroke::new(sculpt(Tool::Smooth, radius), &ground);
            stroke.press(&mut ground, IVec2::new(6_400, 25_600));
            assert!(stroke.change(&ground).is_empty());
        }
    }

    #[test]
    fn a_large_brush_smooths_long_hills() {
        let mut ground = Terrain::default();
        // 100 m from one top to the next.
        let hills = |x: i32, _| ((x % 50) - 25).abs() as f32;
        ground.insert(IVec2::ZERO, Sector::new("", hills));
        let mut stroke = Stroke::new(sculpt(Tool::Smooth, 5_000), &ground);
        let top = ground.height(IVec2::new(50, 60)).expect("ground");
        stroke.go_to(&mut ground, DVec2::new(50.0, 120.0));
        stroke.go_to(&mut ground, DVec2::new(150.0, 120.0));
        let now = ground.height(IVec2::new(50, 60)).expect("ground");
        assert!(top - now > 4.0, "{top} and {now}");
    }

    #[test]
    fn a_change_names_the_cells_that_have_one_of_its_heights() {
        let before = ground();
        // A brush that has one height, on the corner of four cells and of four sectors, on the
        // edge of two cells, and in the middle of one.
        let cells = |x: i32, y: i32| {
            let after = after(sculpt(Tool::Raise, 100), &[(x * GRID, y * GRID)]);
            after.changes_since(&before).cells(&before)
        };
        let sorted = |cells: &[(i32, i32)]| cells.iter().copied().map(IVec2::from).collect();
        let all: Vec<IVec2> = sorted(&[(-1, -1), (0, -1), (-1, 0), (0, 0)]);
        assert_eq!(cells(0, 0), all);
        assert_eq!(cells(-64, 5), sorted(&[(-3, 0), (-2, 0)]));
        assert_eq!(cells(5, -5), sorted(&[(0, -1)]));
        // Where the world ends there is one cell less.
        let last = SECTOR_CELLS - 1;
        assert_eq!(cells(SECTOR_SQUARES, 5), sorted(&[(last, 0)]));
    }
}
