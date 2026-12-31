//! The round brush that ground is changed with, and the way that the mouse takes with it.
//! The same stops give the same places on every system: so there is no `sin` and no `powf`
//! here, whose last bits differ.

use glam::{DVec2, IVec2};

/// In metres from the origin. The mouse is on no ground farther away.
const FARTHEST: f64 = 1_000_000.0;
/// In metres. The same way with other stops on it is longer or shorter by less.
const TINY: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    /// In centimetres.
    pub radius: u32,
    /// The outer part of the radius in which it fades, from 0 to 1.
    pub falloff: f32,
}

impl Brush {
    /// The places of a grid in the circle around `at`, row by row, and how much each gets of
    /// it, from 0 to 1. `at` and `spacing`, the distance of two places, are in centimetres.
    pub fn touched(&self, at: IVec2, spacing: i32) -> impl Iterator<Item = (IVec2, f32)> {
        let radius = i64::from(self.radius);
        let full = self.radius as f32 * (1.0 - self.falloff.clamp(0.0, 1.0));
        let fading = self.radius as f32 - full;
        let range = move |at: i32| {
            let (at, spacing) = (i64::from(at), i64::from(spacing));
            let first = (at - radius + spacing - 1).div_euclid(spacing);
            first..=(at + radius).div_euclid(spacing)
        };
        let from_middle = move |place: i64, at: i32| place * i64::from(spacing) - i64::from(at);
        range(at.y).flat_map(move |y| {
            range(at.x).filter_map(move |x| {
                let (dx, dy) = (from_middle(x, at.x), from_middle(y, at.y));
                let squared = dx * dx + dy * dy;
                if squared > radius * radius {
                    return None;
                }
                let faded = ((squared as f32).sqrt() - full).max(0.0);
                let part = if fading > 0.0 { faded / fading } else { 0.0 };
                let weight = 1.0 - part * part * (3.0 - 2.0 * part);
                Some((IVec2::new(x as i32, y as i32), weight))
            })
        })
    }
}

/// Cuts the way of the mouse over the ground into the places where the brush comes down, a
/// fixed distance apart.
#[derive(Debug, Clone)]
pub struct DabPath {
    /// In metres.
    spacing: f64,
    last: Option<DVec2>,
    /// The way from `last` to the next place.
    to_next: f64,
}

impl DabPath {
    pub fn new(brush: &Brush) -> Self {
        Self {
            spacing: (f64::from(brush.radius) / 400.0).max(0.25),
            last: None,
            to_next: 0.0,
        }
    }

    /// The mouse goes in a straight line to a place in metres. What comes down on the way
    /// there, rounded to centimetres.
    pub fn go_to(&mut self, to: DVec2) -> Vec<IVec2> {
        if !to.is_finite() || to.abs().max_element() > FARTHEST {
            return Vec::new();
        }
        let from = self.last.replace(to).unwrap_or(to);
        let length = from.distance(to);
        let mut places = Vec::new();
        while self.to_next <= length + TINY {
            let part = if length > 0.0 {
                self.to_next / length
            } else {
                0.0
            };
            places.push(rounded(from + (to - from) * part));
            self.to_next += self.spacing;
        }
        self.to_next -= length;
        places
    }

    /// Where the mouse is, rounded to centimetres. Nowhere while it is off the ground.
    pub fn at(&self) -> Option<IVec2> {
        self.last.map(rounded)
    }

    /// The mouse left the ground. It begins anew where it comes back.
    pub fn lift(&mut self) {
        (self.last, self.to_next) = (None, 0.0);
    }
}

/// To centimetres, a half always up, below zero too.
fn rounded(place: DVec2) -> IVec2 {
    ((place + TINY) * 100.0 + 0.5).floor().as_ivec2()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weights(brush: Brush, at: (i32, i32)) -> Vec<((i32, i32), f32)> {
        let all = brush.touched(at.into(), 200);
        all.map(|(at, weight)| (at.into(), weight)).collect()
    }

    #[test]
    fn a_circle_has_the_places_that_are_in_it() {
        let hard = Brush {
            radius: 200,
            falloff: 0.0,
        };
        let around = |x: i32, y: i32| {
            [(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1)].map(|(dx, dy)| ((x + dx, y + dy), 1.0))
        };
        assert_eq!(weights(hard, (0, 0)), around(0, 0));
        assert_eq!(weights(hard, (-1400, 600)), around(-7, 3));
        // One centimetre off, and what was on the edge is out.
        assert_eq!(weights(hard, (1, 0)), [((0, 0), 1.0), ((1, 0), 1.0)]);
        assert_eq!(weights(hard, (-1, 0)), [((-1, 0), 1.0), ((0, 0), 1.0)]);
        let small = Brush {
            radius: 10,
            falloff: 1.0,
        };
        assert!(weights(small, (100, 100)).is_empty());
    }

    #[test]
    fn it_fades_towards_its_edge() {
        let brush = Brush {
            radius: 1000,
            falloff: 0.5,
        };
        let row = weights(brush, (0, 0)).into_iter();
        let row = row.filter(|((x, y), _)| *y == 0 && *x >= 0);
        let row: Vec<f32> = row.map(|(_, weight)| weight).collect();
        // At 0, 2 and 4 m, and then of the way from 5 to 10 m a fifth, three and all.
        assert_eq!(row.len(), 6);
        assert_eq!(row[..3], [1.0; 3]);
        assert!((row[3] - 0.896).abs() < 1e-6 && (row[4] - 0.352).abs() < 1e-6);
        assert_eq!(row[5], 0.0);
    }

    #[test]
    fn places_are_as_far_apart_as_they_should_be_whatever_the_mouse_does() {
        let brush = Brush {
            radius: 400,
            falloff: 0.5,
        };
        let go = |stops: &[f64]| {
            let mut path = DabPath::new(&brush);
            let places = stops.iter().map(|x| path.go_to(DVec2::new(*x, -0.005)));
            places.flatten().map(|at| at.x).collect::<Vec<_>>()
        };
        let all = [0, 100, 200, 300, 400, 500];
        assert_eq!(go(&[0.0, 5.5]), all);
        assert_eq!(go(&[0.0, 0.0, 0.25, 0.75, 0.75, 3.5, 3.5, 5.0, 5.5]), all);
        // Parts whose sum is not quite the whole.
        assert_eq!(go(&[0.0, 0.09, 2.0]), go(&[0.0, 2.0]));
        assert_eq!(go(&[0.005, 0.1, 0.7, 3.005]), go(&[0.005, 3.005]));
        // There and back: the way counts, not where it leads.
        assert_eq!(go(&[0.0, 1.5, 0.0]), [0, 100, 100, 0]);
        assert_eq!(go(&[7.0]), [700]);
    }

    #[test]
    fn a_half_is_rounded_up_on_both_sides_of_zero() {
        let place = |x, y| rounded(DVec2::new(x, y));
        assert_eq!(place(0.125, -0.125), IVec2::new(13, -12));
        assert_eq!(place(-0.01, -0.0), IVec2::new(-1, 0));
    }

    #[test]
    fn a_gap_is_not_bridged() {
        let mut path = DabPath::new(&Brush {
            radius: 400,
            falloff: 0.5,
        });
        assert_eq!(path.go_to(DVec2::ZERO).len(), 1);
        path.lift();
        assert_eq!(
            path.go_to(DVec2::new(50.0, 0.0)),
            [IVec2::new(5000, 0)],
            "as at the first place"
        );
        for nowhere in [DVec2::NAN, DVec2::X * 1e200] {
            assert!(path.go_to(nowhere).is_empty());
        }
        assert_eq!(path.go_to(DVec2::new(51.0, 0.0)).len(), 1);
    }
}
