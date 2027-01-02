//! Where a player of one zone may be, and where the next zone takes over (ADR 0006,
//! decisions 3 and 5). The server and the client's prediction use the same code.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{IVec2, Vec2, Vec3};

use crate::world_grid::{chunk_coord, chunk_origin, near_cells, CHUNK_SIZE};
use crate::zones::area;

/// A player this far outside their zone is handed over. So nobody who walks along a border
/// goes back and forth between two zones.
pub const HANDOFF_AT_M: f32 = 4.0;
/// A closed border is a wall here.
pub const CLOSED_AT_M: f32 = 3.0;
/// Nobody walks farther outside their zone, over an open border either: what fights over a border
/// counts on it. Somebody whose handoff was rolled back gets as far: where they were let go, and
/// the 40 inputs that their client brings then, at a sprint.
pub const OUTSIDE_M: f32 = 17.0;
/// The wall before the end of the collision that a zone has: wider than a player, who
/// would stand over nothing.
pub const EDGE_M: f32 = 1.0;

/// One zone's place in its world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    own: BTreeSet<(i32, i32)>,
    /// With the margin.
    area: BTreeSet<(i32, i32)>,
    /// Of the cells in the area that other zones own.
    others: BTreeMap<(i32, i32), u32>,
}

impl Place {
    /// `zones` is the whole world, and has `zone_id` itself in it. `None` if the zone has no
    /// neighbour: then there is no border, and the level decides what is at the world's edge.
    pub fn new(zone_id: u32, zones: impl IntoIterator<Item = (u32, Vec<IVec2>)>) -> Option<Self> {
        let mut zones: BTreeMap<u32, Vec<IVec2>> = zones.into_iter().collect();
        let cells = zones.remove(&zone_id)?;
        let area = area(&cells);
        let others: BTreeMap<_, _> = zones
            .into_iter()
            .flat_map(|(id, cells)| cells.into_iter().map(move |cell| (cell.into(), id)))
            .filter(|(cell, _)| area.contains(cell))
            .collect();
        (!others.is_empty()).then(|| Self {
            own: cells.into_iter().map(IVec2::into).collect(),
            area,
            others,
        })
    }

    /// How far outside its zone a place is, along the axis where that is more. 0 inside, and
    /// at least a cell's size for what is beyond the margin.
    pub fn outside(&self, at: Vec3) -> f32 {
        let at_cell = chunk_coord(at);
        if self.own.contains(&at_cell.into()) {
            return 0.0;
        }
        near_cells(at_cell)
            .filter(|cell| self.own.contains(&(*cell).into()))
            .map(|cell| axis_distance(cell, at.truncate()))
            .fold(CHUNK_SIZE, f32::min)
    }

    /// The zone that gets a player who is here, if they are far enough outside.
    pub fn crossing(&self, at: Vec3) -> Option<u32> {
        let zone = self.neighbour(at)?;
        (self.outside(at) > HANDOFF_AT_M).then_some(zone)
    }

    /// Whose cell this is, if it is another zone's.
    pub fn neighbour(&self, at: Vec3) -> Option<u32> {
        self.others.get(&chunk_coord(at).into()).copied()
    }

    /// Whether another zone has a place so near, along each axis.
    pub fn near_border(&self, at: Vec3, within: f32) -> bool {
        !self.near(at, within).is_empty()
    }

    /// Which zones have a place so near, along each axis. It sees no further than a cell.
    pub fn near(&self, at: Vec3, within: f32) -> BTreeSet<u32> {
        near_cells(chunk_coord(at))
            .filter(|cell| axis_distance(*cell, at.truncate()) <= within)
            .filter_map(|cell| self.others.get(&cell.into()).copied())
            .collect()
    }

    /// Where somebody who went from `from` to `to` in one step gets. `open` says whether the
    /// border to a zone is. They slide along a wall and come right up to it, and the height
    /// stays. Cells that belong to nobody are no wall, also on the way around to a closed
    /// border: then it holds them as far outside as they are.
    pub fn hold(&self, from: Vec3, to: Vec3, open: impl Fn(u32) -> bool) -> Vec3 {
        if self.own.contains(&chunk_coord(to).into()) {
            return to;
        }
        // Whoever is beyond the wall is not pulled back. Nobody is by a rounding, or because
        // the ground pushed them.
        let limit = match self.outside(from) {
            outside if outside < CLOSED_AT_M + 0.1 => outside.max(CLOSED_AT_M),
            outside => outside.max(HANDOFF_AT_M),
        };
        let far = self.outside(from).max(OUTSIDE_M);
        // Whoever is past the last one, because something else put or pushed them there, may come back.
        let past = self.past_edge(from);
        let allowed = |at: Vec3| {
            let limit = match self.neighbour(at) {
                Some(zone) if open(zone) => far,
                Some(_) => limit,
                None => f32::MAX,
            };
            self.past_edge(at) <= past && self.outside(at) <= limit
        };
        let x = furthest(from.x, to.x, [limit, far], |x| {
            allowed(Vec3::new(x, from.y, to.z))
        });
        let y = furthest(from.y, to.y, [limit, far], |y| {
            allowed(Vec3::new(x, y, to.z))
        });
        Vec3::new(x, y, to.z)
    }

    /// How far beyond the wall at the margin's outer edge a place is: 0 before it, and
    /// [`EDGE_M`] in a cell whose collision the zone does not have.
    fn past_edge(&self, at: Vec3) -> f32 {
        near_cells(chunk_coord(at))
            .filter(|cell| !self.area.contains(&(*cell).into()))
            .map(|cell| EDGE_M - axis_distance(cell, at.truncate()))
            .fold(0.0, f32::max)
    }
}

/// A zone's borders as they are for one player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walls {
    place: Arc<Place>,
    /// The zones that they may go to.
    open: Vec<u32>,
}

impl Walls {
    pub fn new(place: Arc<Place>, open: Vec<u32>) -> Self {
        Self { place, open }
    }

    pub fn is_open(&self, zone: u32) -> bool {
        self.open.contains(&zone)
    }

    /// See [`Place::hold`].
    pub fn hold(&self, from: Vec3, to: Vec3) -> Vec3 {
        self.place.hold(from, to, |zone| self.is_open(zone))
    }

    /// Whose closed border keeps somebody from walking on, who is at most `within` metres
    /// before its wall, or beyond it.
    pub fn closed_near(&self, at: Vec3, within: f32) -> Option<u32> {
        let zone = self.place.neighbour(at)?;
        let near = self.place.outside(at) >= CLOSED_AT_M - within;
        (near && !self.is_open(zone)).then_some(zone)
    }
}

/// The end of the way from `from` to `to`, or the last wall on it that is allowed. All walls
/// are one of `limits` or [`EDGE_M`] beside the line between two cells. A step is far shorter than a
/// cell.
fn furthest(from: f32, to: f32, limits: [f32; 2], allowed: impl Fn(f32) -> bool) -> f32 {
    if allowed(to) {
        return to;
    }
    let [near, far] = limits;
    let (low, high) = (from.min(to), from.max(to));
    let line = (from / CHUNK_SIZE).round();
    let walls = [line - 1.0, line, line + 1.0]
        .into_iter()
        .flat_map(|line| {
            [near, far, EDGE_M].map(|by| [line * CHUNK_SIZE - by, line * CHUNK_SIZE + by])
        })
        .flatten()
        .filter(|at| (low..=high).contains(at) && allowed(*at));
    walls.fold(from, |best, at| {
        match (at - from).abs() > (best - from).abs() {
            true => at,
            false => best,
        }
    })
}

/// From a cell, seen from above, along the axis where it is more.
fn axis_distance(cell: IVec2, at: Vec2) -> f32 {
    let min = chunk_origin(cell);
    (at - at.clamp(min, min + CHUNK_SIZE)).abs().max_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 5.0)
    }

    fn cells(x: std::ops::Range<i32>, y: std::ops::Range<i32>) -> Vec<IVec2> {
        x.flat_map(|x| y.clone().map(move |y| IVec2::new(x, y)))
            .collect()
    }

    /// The greybox: four zones of 4 × 4 cells that meet at the origin. This is zone 0.
    fn corner() -> Place {
        let zones = [
            (0, cells(0..4, 0..4)),
            (1, cells(-4..0, 0..4)),
            (2, cells(0..4, -4..0)),
            (3, cells(-4..0, -4..0)),
        ];
        Place::new(0, zones).expect("zone 0")
    }

    /// Steps of `by` until nothing changes, or 100.
    fn walk(place: &Place, mut from: Vec3, by: Vec3, open: &[u32]) -> Vec3 {
        for _ in 0..100 {
            from = place.hold(from, from + by, |zone| open.contains(&zone));
        }
        from
    }

    #[test]
    fn who_is_where() {
        let place = corner();
        assert_eq!(place.outside(at(0.0, 100.0)), 0.0);
        assert_eq!(place.outside(at(-4.0, 100.0)), 4.0);
        assert_eq!(place.outside(at(-4.0, -7.0)), 7.0);
        assert_eq!(place.outside(at(-500.0, 100.0)), CHUNK_SIZE);
        // Four metres are still on this side.
        assert_eq!(place.crossing(at(-4.0, 100.0)), None);
        assert_eq!(place.crossing(at(-4.1, 100.0)), Some(1));
        // At the corner it is the zone of the cell.
        assert_eq!(place.crossing(at(-4.1, -0.5)), Some(3));
        assert_eq!(place.crossing(at(0.5, -4.1)), Some(2));
        // The world's own edge belongs to nobody.
        assert_eq!(place.crossing(at(260.0, 100.0)), None);
        assert!(!place.near_border(at(250.0, 100.0), 10.0));
        assert!(place.near_border(at(10.0, 100.0), 10.0));
        assert!(!place.near_border(at(10.1, 100.0), 10.0));
        assert!(place.near_border(at(-7.0, 100.0), 10.0));
        let near = |x, y| Vec::from_iter(place.near(at(x, y), 20.0));
        assert_eq!(near(19.0, 100.0), [1]);
        assert_eq!(near(19.0, 19.0), [1, 2, 3]);
        assert_eq!(near(-30.0, 21.0), [1]);
        assert_eq!(near(21.0, 21.0), []);
    }

    #[test]
    fn who_is_held_back_by_which_border() {
        let walls = Walls::new(Arc::new(corner()), vec![2]);
        assert_eq!(walls.closed_near(at(-2.5, 100.0), 0.5), Some(1));
        assert_eq!(walls.closed_near(at(-2.4, 100.0), 0.5), None);
        // Zone 2 is open.
        assert_eq!(walls.closed_near(at(100.0, -3.0), 0.5), None);
        assert_eq!(walls.closed_near(at(-3.0, -3.0), 0.5), Some(3));
        assert_eq!(walls.closed_near(at(1.0, 100.0), 0.5), None);
        // The world's own edge is nobody's border.
        assert_eq!(walls.closed_near(at(258.0, 100.0), 0.5), None);
    }

    #[test]
    fn a_closed_border_is_a_wall_to_slide_along() {
        let place = corner();
        let end = walk(&place, at(1.0, 100.0), Vec3::new(-0.3, 0.1, 0.0), &[]);
        assert_eq!(end.x, -3.0);
        assert!((end.y - 110.0).abs() < 0.01, "{end}");
        // From there one gets away again.
        let back = place.hold(end, end + Vec3::X, |_| false);
        assert_eq!(back, end + Vec3::X);
        // Into the corner, where two walls meet.
        let end = walk(&place, at(1.0, 1.0), Vec3::new(-0.2, -0.3, 0.0), &[]);
        assert_eq!((end.x, end.y), (-3.0, -3.0));
    }

    #[test]
    fn an_open_border_is_a_wall_far_outside() {
        let place = corner();
        let end = walk(&place, at(1.0, 100.0), Vec3::new(-0.3, 0.0, 0.0), &[1]);
        assert_eq!(end.x, -OUTSIDE_M);
        // Around the corner into one that is closed.
        let end = walk(&place, at(-2.0, 1.0), Vec3::new(0.0, -0.3, 0.0), &[1, 2]);
        assert_eq!(end.y, -3.0);
        // Who is deeper in the open one may go on beside their zone, but no farther away.
        let end = walk(&place, at(-5.5, 1.0), Vec3::new(0.0, -0.1, 0.0), &[1]);
        assert!((end.x, end.y) == (-5.5, -5.5), "{end}");
        let end = walk(&place, at(-5.5, -1.0), Vec3::new(-0.1, 0.0, 0.0), &[1]);
        assert_eq!(end.x, -5.5);
    }

    #[test]
    fn whoever_is_beyond_a_wall_is_not_pulled_back() {
        let place = corner();
        let out = Vec3::new(-0.3, 0.0, 0.0);
        assert_eq!(walk(&place, at(-3.5, 100.0), out, &[]).x, -4.0);
        assert_eq!(walk(&place, at(-6.0, 100.0), out, &[]).x, -6.0);
        let along = place.hold(at(-6.0, 100.0), at(-6.0, 101.0), |_| false);
        assert_eq!(along, at(-6.0, 101.0));
        // They come back step by step, and then the wall holds them.
        let nearer = place.hold(at(-3.5, 100.0), at(-2.9, 100.0), |_| false);
        assert_eq!(walk(&place, nearer, out, &[]).x, -3.0);
    }

    #[test]
    fn the_end_of_the_margin_is_a_wall() {
        let place = corner();
        // Where no zone is beyond the margin.
        let end = walk(&place, at(300.0, 100.0), Vec3::new(0.3, 0.0, 0.0), &[]);
        assert_eq!(end.x, 319.0);
        // The ground pushed them a little past it: no farther, but along it and back.
        let pushed = at(-63.04, 100.0);
        for (by, gets) in [(-0.2, 0.0), (0.2, 0.2)] {
            let to = place.hold(pushed, pushed + Vec3::new(by, 0.3, 0.0), |_| true);
            assert_eq!(to, pushed + Vec3::new(gets, 0.3, 0.0));
        }
        // A teleport put them beyond it.
        let lost = at(-200.0, 100.0);
        assert_eq!(place.hold(lost, lost + Vec3::X, |_| false), lost + Vec3::X);
    }

    /// An L: the inner corner belongs to another zone, two metres from both arms.
    #[test]
    fn a_zone_that_is_no_square() {
        let own = vec![IVec2::new(0, 0), IVec2::new(1, 0), IVec2::new(0, 1)];
        let place = Place::new(7, [(7, own), (8, vec![IVec2::new(1, 1)])]).expect("zone 7");
        assert_eq!(place.outside(at(66.0, 80.0)), 2.0);
        assert_eq!(place.outside(at(80.0, 66.0)), 2.0);
        let end = walk(&place, at(63.0, 63.0), Vec3::new(0.3, 0.3, 0.0), &[]);
        // Three metres from either arm is enough.
        assert!(place.outside(end) <= 3.0, "{end}");
        assert_eq!(place.crossing(at(70.0, 70.0)), Some(8));
    }

    /// Where a float has a step of 4 mm.
    #[test]
    fn far_from_the_origin() {
        let zones = [(0, vec![IVec2::new(512, 0)]), (1, vec![IVec2::new(511, 0)])];
        let place = Place::new(0, zones).expect("zone 0");
        let line = 512.0 * CHUNK_SIZE;
        let end = walk(&place, at(line + 1.0, 30.0), Vec3::new(-0.3, 0.0, 0.0), &[]);
        assert_eq!(end.x, line - 3.0);
    }

    #[test]
    fn a_zone_without_a_neighbour_has_no_border() {
        assert_eq!(Place::new(0, [(0, cells(-4..4, -4..4))]), None);
        assert_eq!(Place::new(5, [(0, cells(0..1, 0..1))]), None);
    }
}
