//! What a stroke of the brush does to the weights of a world. It reckons in whole numbers: the
//! same places give the same weights on every system, and those of a place always add up.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use glam::{DVec2, IVec2};

use crate::brush::{Brush, DabPath};
use crate::paint::{rounded, Paint, PaintChange, Texel, FARTHEST_MEAN, LAYERS};

/// Between two texels, in centimetres.
const GRID: i32 = 100;
/// What part of the way to its end a brush at its full strength goes each time that it comes
/// down. It does so about eight times over a place in its middle.
const FLOW: f32 = 0.5;
/// The radius of a brush, in centimetres. A smaller one could miss all texels around it.
pub const RADIUS: RangeInclusive<u32> = 100..=30_000;

/// Weights are kept that much finer than in the files while a stroke goes on: a weak brush
/// changes them by less than one each time.
const BITS: u32 = 16;
const ONE: i64 = 1 << BITS;
/// All weights of a place together.
const WHOLE: i64 = 255 * ONE;

type Fine = [i64; LAYERS];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintTool {
    /// More of the layer.
    Paint,
    /// Less of it. What has nothing else becomes the first one.
    Erase,
    /// Towards the mean of the weights around.
    Smooth,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Painting {
    pub tool: PaintTool,
    /// Counted from the first material of the world. Of no matter for `Smooth`.
    pub layer: usize,
    pub brush: Brush,
    /// From 0 to 1.
    pub strength: f32,
}

impl Painting {
    /// What becomes of a place. `part` is out of [`ONE`].
    fn changed(&self, old: Fine, part: i64) -> Fine {
        let layer = self.layer.min(LAYERS - 1);
        let mut new = old;
        match self.tool {
            PaintTool::Paint => {
                for weight in &mut new {
                    *weight -= (*weight * part) >> BITS;
                }
                new[layer] = 0;
                new[layer] = WHOLE - new.iter().sum::<i64>();
            }
            PaintTool::Erase => {
                let others = WHOLE - old[layer];
                if others == 0 && layer == 0 {
                    return old;
                }
                let taken = (old[layer] * part) >> BITS;
                new[layer] -= taken;
                // Each of them gets by what it has.
                for i in (0..LAYERS).filter(|i| *i != layer && others > 0) {
                    new[i] += taken * old[i] / others;
                }
                let most = (0..LAYERS).filter(|i| *i != layer);
                let most = most.max_by_key(|i| (old[*i], std::cmp::Reverse(*i)));
                new[most.unwrap_or(0)] += WHOLE - new.iter().sum::<i64>();
            }
            PaintTool::Smooth => {}
        }
        new
    }
}

fn fine(texel: Texel) -> [u32; LAYERS] {
    texel.map(|weight| u32::from(weight) << BITS)
}

/// Along one side of a [`Tile`], in metres.
const TILE: i32 = 32;

/// What a place was before the stroke, and what it is now, as fine as the brush needs it.
type Known = (Texel, [u32; LAYERS]);

/// A square of places.
#[derive(Debug)]
struct Tile(Vec<Option<Known>>);

/// The places where the brush was.
#[derive(Debug, Default)]
struct Work {
    tiles: HashMap<IVec2, Tile>,
}

impl Work {
    /// Where a place is.
    fn find(at: IVec2) -> (IVec2, usize) {
        let place = at.rem_euclid(IVec2::splat(TILE));
        let index = (place.y * TILE + place.x) as usize;
        (at.div_euclid(IVec2::splat(TILE)), index)
    }

    /// `None` where there is no ground, or none that is read.
    fn get(&mut self, paint: &Paint, at: IVec2) -> Option<Fine> {
        let (tile, index) = Self::find(at);
        let known = self.tiles.get(&tile).and_then(|tile| tile.0[index]);
        let (_, now) = match known {
            Some(known) => known,
            None => {
                let texel = paint.texel(at)?;
                let read = (texel, fine(texel));
                let empty = || Tile(vec![None; (TILE * TILE) as usize]);
                let tile = self.tiles.entry(tile).or_insert_with(empty);
                *tile.0[index].insert(read)
            }
        };
        Some(now.map(i64::from))
    }

    /// Of a place that was there when it was asked for.
    fn set(&mut self, at: IVec2, new: [u32; LAYERS]) {
        let (tile, index) = Self::find(at);
        let known = self.tiles.get_mut(&tile).map(|tile| &mut tile.0[index]);
        if let Some(Some((_, now))) = known {
            *now = new;
        }
    }

    /// What those were before that it changed, and not those that it only looked at.
    fn before(&self) -> impl Iterator<Item = (IVec2, Texel)> + '_ {
        self.tiles.iter().flat_map(|(tile, places)| {
            let known = (0..).zip(&places.0);
            known.filter_map(|(i, known)| {
                let at = *tile * TILE + IVec2::new(i % TILE, i / TILE);
                let written = known.filter(|(before, now)| fine(*before) != *now);
                written.map(|(before, _)| (at, before))
            })
        })
    }
}

/// The sums of the weights of a square, from which that of each smaller one follows.
struct Sums {
    from: IVec2,
    side: i32,
    /// Of all places before one in both directions: the weights, and how many places are there.
    before: Vec<(Fine, i64)>,
    reach: i32,
}

impl Sums {
    fn new(work: &mut Work, paint: &Paint, brush: &Brush, at: IVec2) -> Self {
        let reach = (brush.radius / 500).clamp(1, FARTHEST_MEAN as u32) as i32;
        let half = brush.radius as i32 / GRID + 1 + reach;
        let from = at.div_euclid(IVec2::splat(GRID)) - half;
        // One more for a brush between two places, and one for the sums of nothing.
        let side = 2 * half + 3;
        let mut before = vec![([0; LAYERS], 0); (side * side) as usize];
        for y in 1..side {
            let mut row = ([0; LAYERS], 0);
            for x in 1..side {
                if let Some(here) = work.get(paint, from + IVec2::new(x - 1, y - 1)) {
                    row = (plus(row.0, here, 1), row.1 + 1);
                }
                let above = before[((y - 1) * side + x) as usize];
                before[(y * side + x) as usize] = (plus(above.0, row.0, 1), above.1 + row.1);
            }
        }
        Self {
            from,
            side,
            before,
            reach,
        }
    }

    /// Of the places around one, as far as there are any.
    fn mean(&self, at: IVec2) -> Fine {
        let from = at - self.from - self.reach;
        let to = from + 2 * self.reach + 1;
        let sum = |x: i32, y: i32| self.before[(y * self.side + x) as usize];
        let signs = [
            (to.x, to.y, 1),
            (from.x, to.y, -1),
            (to.x, from.y, -1),
            (from.x, from.y, 1),
        ];
        let (all, count) = signs
            .iter()
            .fold(([0; LAYERS], 0), |(all, count), (x, y, sign)| {
                let (weights, places) = sum(*x, *y);
                (plus(all, weights, *sign), count + places * sign)
            });
        all.map(|weight| weight / count.max(1))
    }
}

fn plus(a: Fine, b: Fine, sign: i64) -> Fine {
    std::array::from_fn(|i| a[i] + b[i] * sign)
}

/// Towards another place's weights. What rounding leaves goes to the one that has the most.
fn towards(old: Fine, goal: Fine, part: i64) -> Fine {
    let mut new: Fine = std::array::from_fn(|i| old[i] + (((goal[i] - old[i]) * part) >> BITS));
    let most = (0..LAYERS).max_by_key(|i| (new[*i], std::cmp::Reverse(*i)));
    new[most.unwrap_or(0)] += WHOLE - new.iter().sum::<i64>();
    new
}

/// From the press of the mouse button to its release.
#[derive(Debug)]
pub struct PaintStroke {
    painting: Painting,
    path: DabPath,
    work: Work,
}

impl PaintStroke {
    pub fn new(mut painting: Painting) -> Self {
        let radius = &mut painting.brush.radius;
        *radius = (*radius).clamp(*RADIUS.start(), *RADIUS.end());
        Self {
            painting,
            path: DabPath::new(&painting.brush),
            work: Work::default(),
        }
    }

    pub fn painting(&self) -> Painting {
        self.painting
    }

    /// The mouse goes in a straight line to a place in metres. Where the brush is to come down
    /// on the way, in centimetres: [`Self::press`] it there, once what is under it is read.
    pub fn go_to(&mut self, to: DVec2) -> Vec<IVec2> {
        self.path.go_to(to)
    }

    /// Where the mouse is, for a brush that is held still. Nowhere off the ground.
    pub fn at(&self) -> Option<IVec2> {
        self.path.at()
    }

    /// The mouse left the ground.
    pub fn lift(&mut self) {
        self.path.lift();
    }

    /// The brush comes down at a place in centimetres.
    pub fn press(&mut self, paint: &mut Paint, at: IVec2) {
        let Painting {
            tool,
            brush,
            strength,
            ..
        } = self.painting;
        let strength = strength.clamp(0.0, 1.0) * FLOW * ONE as f32;
        // All are read before the first is written.
        let sums =
            (tool == PaintTool::Smooth).then(|| Sums::new(&mut self.work, paint, &brush, at));
        let mut texels: Vec<(IVec2, Texel)> = Vec::new();
        for (at, weight) in brush.touched(at, GRID) {
            let part = (strength * weight).round() as i64;
            let Some(old) = self.work.get(paint, at).filter(|_| part > 0) else {
                continue;
            };
            let new = match &sums {
                Some(sums) => towards(old, sums.mean(at), part),
                None => self.painting.changed(old, part),
            };
            let new = new.map(|weight| weight as u32);
            self.work.set(at, new);
            texels.push((at, rounded(new, BITS)));
        }
        paint.set(&texels);
    }

    /// All that it did.
    pub fn end(self, paint: &mut Paint) -> PaintChange {
        let change = PaintChange::new(self.work.before(), paint);
        paint.forget_base(change.places());
        change
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::fnv1a_64;
    use crate::paint::{Weights, BASE, SECTOR_METRES};

    const FOUR: [IVec2; 4] = [IVec2::NEG_ONE, IVec2::NEG_Y, IVec2::NEG_X, IVec2::ZERO];

    /// Four sectors around the origin, most of the second material in the west.
    fn halves() -> Paint {
        let mut paint = Paint::new(FOUR);
        for at in FOUR {
            let is_west = |x| at.x * SECTOR_METRES + x < -3;
            let weights = Weights::new(|x, _| match is_west(x) {
                true => [35, 220, 0, 0],
                false => BASE,
            });
            assert!(paint.insert(at, weights));
        }
        paint
    }

    fn painting(tool: PaintTool, layer: usize, radius: u32) -> Painting {
        let brush = Brush {
            radius,
            falloff: 0.6,
        };
        Painting {
            tool,
            layer,
            brush,
            strength: 0.7,
        }
    }

    /// The brush comes down at each of these places in centimetres.
    fn stroke(paint: &mut Paint, painting: Painting, places: &[(i32, i32)]) -> PaintChange {
        let mut stroke = PaintStroke::new(painting);
        for at in places {
            stroke.press(paint, (*at).into());
        }
        stroke.end(paint)
    }

    fn hash(paint: &Paint) -> u64 {
        let bytes = paint.painted().map(|(at, weights)| {
            let at = at.to_array().map(i32::to_le_bytes);
            [at.as_flattened(), &weights.to_bytes()].concat()
        });
        fnv1a_64(&bytes.collect::<Vec<_>>().concat())
    }

    /// Over the corner of the four sectors.
    const CORNER: [(i32, i32); 4] = [(-450, 120), (-125, 33), (200, -54), (525, -141)];
    const ALL: [(PaintTool, usize); 5] = [
        (PaintTool::Paint, 2),
        (PaintTool::Paint, 0),
        (PaintTool::Erase, 1),
        (PaintTool::Erase, 0),
        (PaintTool::Smooth, 0),
    ];

    /// Another number here says that the brush does something else than before, or something
    /// else on this system.
    #[test]
    fn a_stroke_over_a_corner_gives_the_same_weights_everywhere() {
        let hashes = ALL.map(|(tool, layer)| {
            let mut paint = halves();
            stroke(&mut paint, painting(tool, layer, 1300), &CORNER);
            format!("{:016x}", hash(&paint))
        });
        assert_eq!(hashes, PINNED);
    }

    const PINNED: [&str; 5] = [
        "fd2d62e82dff4fd7",
        "2c595bc9d5db0757",
        "2c595bc9d5db0757",
        "d7035c8f1698d2c1",
        "2847a1313a85327b",
    ];

    #[test]
    fn an_undo_gives_the_bytes_back_and_no_line_comes_of_a_stroke() {
        for unpainted in [false, true] {
            for (tool, layer) in ALL {
                let mut paint = match unpainted {
                    true => Paint::new(FOUR),
                    false => halves(),
                };
                let before = paint.clone();
                let change = stroke(&mut paint, painting(tool, layer, 1300), &CORNER);
                assert_eq!(paint.check_edges(), Ok(()));
                // Of ground that is all the first material, nothing can be taken away.
                let nothing = unpainted && layer != 2;
                assert_eq!(change.is_empty(), nothing, "{tool:?} {layer}");
                let after = paint.clone();
                assert!(change.revert(&mut paint));
                assert_eq!(paint, before, "{tool:?} {layer}");
                assert!(change.apply(&mut paint));
                assert_eq!(paint, after, "{tool:?} {layer}");
            }
        }
    }

    #[test]
    fn each_tool_does_what_it_is_called() {
        let at = IVec2::new(50, 50);
        let of = |paint: &Paint, layer: usize| paint.texel(at).expect("there")[layer];
        let place = [(5_000, 5_000)];
        let mut paint = Paint::new(FOUR);
        let hard = |tool, layer| painting(tool, layer, 1_000);
        stroke(&mut paint, hard(PaintTool::Paint, 1), &place);
        // 0.7 of a half.
        assert_eq!(of(&paint, 1), 89);
        stroke(&mut paint, hard(PaintTool::Paint, 2), &place);
        assert_eq!(
            paint.texel(at),
            Some([108, 58, 89, 0]),
            "the others keep their shares"
        );
        stroke(&mut paint, hard(PaintTool::Paint, 3), &place.repeat(60));
        assert_eq!(paint.texel(at), Some([0, 0, 0, 255]));
        stroke(&mut paint, hard(PaintTool::Erase, 3), &place.repeat(60));
        assert_eq!(paint.texel(at), Some(BASE), "nothing else was there");

        // On the edge of the two materials, 3 m beside the corner.
        let mut paint = halves();
        let row = |paint: &Paint| -> Vec<u8> {
            let places = (-8..4).map(|x| paint.texel(IVec2::new(x, 0)));
            places.map(|texel| texel.expect("there")[1]).collect()
        };
        stroke(
            &mut paint,
            painting(PaintTool::Smooth, 0, 1_000),
            &[(-350, 0); 20],
        );
        let row = row(&paint);
        assert!(row.is_sorted_by(|a, b| a >= b), "{row:?}");
        assert!(row.windows(2).all(|two| two[0] - two[1] < 90), "{row:?}");
    }

    /// Each time it changes a weight by less than one.
    #[test]
    fn a_weak_brush_comes_to_its_end_too() {
        let mut paint = Paint::new(FOUR);
        let weak = Painting {
            strength: 0.005,
            ..painting(PaintTool::Paint, 1, 500)
        };
        stroke(&mut paint, weak, &[(5_000, 5_000); 100]);
        let weight = paint.texel(IVec2::new(50, 50)).expect("there")[1];
        // What is left is 0.9975 a hundred times: 56.5 of 255 are painted.
        assert!((56..=57).contains(&weight), "{weight}");
    }

    #[test]
    fn a_sector_that_is_read_during_a_stroke_is_undone_too() {
        let mut paint = halves();
        let whole = paint.clone();
        assert!(paint.set_unread(IVec2::ZERO));
        let mut stroke = PaintStroke::new(painting(PaintTool::Paint, 2, 1_300));
        stroke.press(&mut paint, (-450, 5_000).into());
        assert_eq!(
            paint.texel(IVec2::new(0, 50)),
            None,
            "another one has it too"
        );
        assert!(paint.insert(IVec2::ZERO, Weights::default()));
        assert_eq!(
            paint.texel(IVec2::new(0, 50)),
            Some(BASE),
            "it did nothing there"
        );
        stroke.press(&mut paint, (500, 5_000).into());
        let change = stroke.end(&mut paint);
        assert_eq!(paint.check_edges(), Ok(()));
        let after = paint.clone();
        assert!(change.revert(&mut paint));
        assert_eq!(paint, whole);

        // With a sector that nobody has read, an undo leaves out its edge, and says so.
        let mut paint = after;
        assert!(change.unread(&paint).is_empty());
        assert!(paint.set_unread(IVec2::ZERO));
        assert_eq!(change.unread(&paint), [IVec2::ZERO]);
        assert!(!change.revert(&mut paint));
        assert_eq!(
            paint.texel(IVec2::new(-1, 50)),
            whole.texel(IVec2::new(-1, 50))
        );
        let edge = paint.sector(IVec2::NEG_X).expect("painted");
        assert_ne!(edge.texel(IVec2::new(SECTOR_METRES, 50)), BASE);
    }

    #[test]
    fn an_undo_leaves_what_the_brush_only_looked_at() {
        let mut paint = Paint::new(FOUR);
        let mut stroke = PaintStroke::new(painting(PaintTool::Smooth, 0, 500));
        stroke.press(&mut paint, (5_000, 5_000).into());
        // Just beside it, where the mean of its places goes.
        let beside = (IVec2::new(57, 50), [0, 255, 0, 0]);
        paint.set(&[beside]);
        assert!(stroke.end(&mut paint).is_empty());
        assert_eq!(paint.texel(beside.0), Some(beside.1));
    }

    #[test]
    fn beside_the_world_nothing_happens() {
        let mut paint = Paint::new([IVec2::ZERO]);
        let edge = SECTOR_METRES * GRID;
        for (tool, layer) in ALL {
            let change = stroke(
                &mut paint,
                painting(tool, layer, 1_300),
                &[(edge + 5_000, 100)],
            );
            assert!(change.is_empty());
        }
        let change = stroke(
            &mut paint,
            painting(PaintTool::Paint, 1, 1_300),
            &[(edge + 500, 100)],
        );
        assert!(change.places().all(|at| at.x <= SECTOR_METRES && at.y >= 0));
        assert!(!change.is_empty());
    }
}
