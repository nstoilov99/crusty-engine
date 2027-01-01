//! How much light arrives at a point, by following paths back from it.

use crate::random::Random;
use crate::{Point, Tree};
use glam::{DVec3, Vec3};
use rayon::prelude::*;
use std::f64::consts::TAU;

/// A path starts this far off its surface, which would be in its way otherwise.
const OFF: f64 = 1e-4;
/// A path that carries less mostly ends. The others make up for it.
const LITTLE: f32 = 0.05;
/// How often any other goes on: among white surfaces alone it would have no end.
const GOES_ON: f32 = 0.99;

/// All light there is.
#[derive(Clone, Copy)]
pub struct Light<'a> {
    /// What comes from a direction where nothing is, as a radiance. The direction is as long
    /// as 1.
    pub sky: &'a (dyn Fn(Vec3) -> Vec3 + Sync),
    pub sun: Option<Sun>,
    pub lamps: &'a [Lamp<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct Sun {
    /// As long as 1.
    pub to_it: Vec3,
    /// What arrives at a surface that faces it, as an irradiance.
    pub light: Vec3,
}

/// Something small that shines. No ray can meet it.
pub struct Lamp<'a> {
    pub place: Vec3,
    /// What arrives at a place, as the irradiance of a surface that faces the lamp there, if
    /// nothing is between.
    pub light: &'a (dyn Fn(Vec3) -> Vec3 + Sync),
}

/// What [`Tree::reference`] found.
#[derive(Clone, Debug)]
pub struct Reference {
    /// For each point what [`Tree::indirect`] gives.
    pub indirect: Vec<Vec3>,
    /// Paths for each point.
    pub samples: u32,
    /// How far the point that changed most was off with half of the samples, as a share of the
    /// mean. 0 in the dark, and infinite without a point or if what was found is no number.
    pub change: f32,
}

/// How bright light is, as in `luma.glsl`.
pub fn luminance(light: Vec3) -> f32 {
    light.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

impl Tree {
    /// The light straight from the sun and the lamps, in the same unit as [`Self::indirect`].
    pub fn direct(&self, light: &Light, point: &Point) -> Vec3 {
        let from = point.position.as_dvec3() + point.normal.as_dvec3() * OFF;
        self.direct_at(light, from, point.normal)
    }

    fn direct_at(&self, light: &Light, from: DVec3, normal: Vec3) -> Vec3 {
        let mut sum = Vec3::ZERO;
        if let Some(sun) = light.sun {
            let facing = normal.dot(sun.to_it);
            if facing > 0.0 && !self.is_hit(from, sun.to_it, f64::INFINITY) {
                sum += sun.light * facing;
            }
        }
        for lamp in light.lamps {
            let to_it = (lamp.place.as_dvec3() - from).as_vec3();
            let facing = normal.dot(to_it.normalize_or_zero());
            if facing > 0.0 && !self.is_hit(from, to_it, 1.0) {
                sum += (lamp.light)(from.as_vec3()) * facing;
            }
        }
        sum / std::f32::consts::PI
    }

    /// The light from everywhere else: from the sky, and what was sent back by other surfaces.
    /// It is the irradiance over pi, so what a white surface sends of it, as the lighting pass
    /// counts it. Every surface sends light evenly, and has two sides of the same color.
    pub fn indirect(&self, light: &Light, point: &Point, samples: u32, seed: u64) -> Vec3 {
        let random = &mut Random::new(seed);
        let start = random.parts();
        let mut sum = DVec3::ZERO;
        for sample in 0..samples {
            // The first directions are spread evenly.
            let parts = [
                (f64::from(sample) + 0.5) / f64::from(samples),
                f64::from(sample.reverse_bits()) / (1u64 << 32) as f64,
            ];
            let spread = [0, 1].map(|i| (parts[i] + start[i]).fract());
            sum += self.path(light, point, spread, random).as_dvec3();
        }
        (sum / f64::from(samples.max(1))).as_vec3()
    }

    fn path(&self, light: &Light, point: &Point, first: [f64; 2], random: &mut Random) -> Vec3 {
        let mut normal = point.normal;
        let mut from = point.position.as_dvec3() + normal.as_dvec3() * OFF;
        let mut parts = first;
        let (mut sum, mut left) = (Vec3::ZERO, Vec3::ONE);
        loop {
            let along = around(normal, parts);
            let Some(hit) = self.first_hit(from, along, f64::INFINITY) else {
                return sum + left * (light.sky)(along);
            };
            let triangle = &self.triangles()[hit.triangle as usize];
            let out = triangle.across().normalize();
            let out = if hit.front { out } else { -out };
            from += along.as_dvec3() * hit.distance + out * OFF;
            normal = out.as_vec3();
            left *= triangle.color;
            sum += left * self.direct_at(light, from, normal);
            let goes_on = (left.max_element() / LITTLE).min(GOES_ON);
            if random.part() as f32 >= goes_on {
                return sum;
            }
            left /= goes_on;
            parts = random.parts();
        }
    }

    /// [`Self::indirect`] for each point, with more and more samples until twice as many change
    /// none by more than `change` of the mean, in luminance. Or until twice as many were more
    /// than `most`, which [`Reference::change`] tells. There are at least 128.
    pub fn reference(&self, light: &Light, points: &[Point], change: f32, most: u32) -> Reference {
        let take = |samples: u32, round: u64| -> Vec<Vec3> {
            let numbered = points.par_iter().enumerate();
            numbered
                .map(|(i, point)| {
                    let seed = Random::new((i as u64) << 8 | round).next();
                    self.indirect(light, point, samples, seed)
                })
                .collect()
        };
        let mut samples = 64;
        let mut indirect = take(samples, 0);
        for round in 1.. {
            let more = take(samples, round);
            let both = more.iter().zip(&indirect).map(|(a, b)| (*a + *b) / 2.0);
            let both: Vec<Vec3> = both.collect();
            let mean = both.iter().map(|it| luminance(*it)).sum::<f32>() / points.len() as f32;
            let changes = both.iter().zip(&indirect);
            let largest = changes
                .map(|(now, before)| luminance(*now - *before).abs())
                .fold(0.0, f32::max);
            let is_found = !both.is_empty() && both.iter().all(|it| it.is_finite());
            indirect = both;
            samples *= 2;
            let found = match mean > 0.0 {
                _ if !is_found => f32::INFINITY,
                true => largest / mean,
                false => 0.0,
            };
            if found <= change || !is_found || samples > most / 2 {
                return Reference {
                    indirect,
                    samples,
                    change: found,
                };
            }
        }
        unreachable!("the rounds have no end")
    }
}

/// A direction on the side of `normal`, the more often the closer to it: as often as a surface
/// gets light from there.
fn around(normal: Vec3, [part, turn]: [f64; 2]) -> Vec3 {
    let normal = normal.as_dvec3().normalize();
    let (x, y) = normal.any_orthonormal_pair();
    let (sin, cos) = (turn * TAU).sin_cos();
    let side = part.sqrt();
    let along = (x * cos + y * sin) * side + normal * (1.0 - part).sqrt();
    along.as_vec3().normalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::box_of;
    use crate::Triangle;

    const EVEN: f32 = 0.7;

    fn even(_: Vec3) -> Vec3 {
        Vec3::splat(EVEN)
    }

    fn dark(_: Vec3) -> Vec3 {
        Vec3::ZERO
    }

    fn point(position: Vec3, normal: Vec3) -> Point {
        Point { position, normal }
    }

    #[test]
    fn a_plane_under_an_even_sky_gets_all_of_it() {
        let ground = box_of(
            Vec3::new(-50.0, -50.0, -1.0),
            Vec3::new(50.0, 50.0, 0.0),
            Vec3::splat(0.5),
        );
        let tree = Tree::new(ground);
        let light = Light {
            sky: &even,
            sun: None,
            lamps: &[],
        };
        let up = tree.indirect(&light, &point(Vec3::ZERO, Vec3::Z), 4096, 1);
        assert!((up / EVEN - 1.0).abs().max_element() < 0.005, "{up}");
        // Half of what a wall sees is the sky, and the other half the ground, which sends half
        // of what it gets. It ends 50 m away, and there is sky behind it.
        let wall = tree.indirect(&light, &point(Vec3::Z * 0.01, Vec3::X), 4096, 1);
        assert!(
            (wall / (EVEN * 0.75) - 1.0).abs().max_element() < 0.005,
            "{wall}"
        );
        // With a sky that is bright above only: the light comes as the cosine of the angle.
        let sky = |along: Vec3| Vec3::splat(along.z.max(0.0));
        let light = Light { sky: &sky, ..light };
        let up = tree.indirect(&light, &point(Vec3::ZERO, Vec3::Z), 4096, 1);
        assert!((up * 1.5 - 1.0).abs().max_element() < 0.005, "{up}");
    }

    /// A ball with a lamp in its middle: every place in it gets the same light first, and sees
    /// the others, which all have that. After all bounces it is 1 / (1 - 0.8) times as much.
    #[test]
    fn a_closed_room_gets_five_times_its_first_light() {
        let at = |up: u32, around: u32| {
            let (up, around) = (up as f32 / 48.0, (around % 96) as f32 / 48.0);
            let (side, height) = match up {
                0.0 | 1.0 => (0.0, 1.0 - 2.0 * up),
                _ => (up * std::f32::consts::PI).sin_cos(),
            };
            let (sin, cos) = (around * std::f32::consts::PI).sin_cos();
            Vec3::new(side * cos, side * sin, height) * 4.0
        };
        let color = Vec3::new(0.8, 0.5, 0.0);
        let mut ball = Vec::new();
        for (up, around) in (0..48).flat_map(|up| (0..96).map(move |around| (up, around))) {
            let [a, b] = [at(up, around), at(up, around + 1)];
            let [c, d] = [at(up + 1, around), at(up + 1, around + 1)];
            let corners = [[a, b, c], [b, d, c]];
            ball.extend(corners.map(|corners| Triangle { corners, color }));
        }
        let tree = Tree::new(ball);
        let lamp = Lamp {
            place: Vec3::ZERO,
            light: &|_| Vec3::splat(2.0),
        };
        let light = Light {
            // None of it gets in.
            sky: &even,
            sun: Some(Sun {
                to_it: Vec3::Z,
                light: Vec3::ONE,
            }),
            lamps: &[lamp],
        };
        // In the middle of a triangle.
        let corners = tree.triangles()[3000].corners;
        let middle = (corners[0] + corners[1] + corners[2]) / 3.0;
        let point = point(middle, -middle.normalize());
        let first = tree.direct(&light, &point);
        assert!(
            (first * std::f32::consts::PI / 2.0 - 1.0)
                .abs()
                .max_element()
                < 1e-3
        );
        let all = first + tree.indirect(&light, &point, 1 << 15, 1);
        let times = all / first;
        for (times, expected) in times.to_array().into_iter().zip([5.0, 2.0, 1.0]) {
            assert!(
                (times / expected - 1.0).abs() < 0.005,
                "{times}, not {expected}"
            );
        }
    }

    #[test]
    fn a_surface_sends_on_what_the_sun_gives_it() {
        // A wall beside sunny ground sees it in half of its directions.
        let green = Vec3::new(0.1, 0.6, 0.2);
        let low = Vec3::new(-500.0, -500.0, -1.0);
        let tree = Tree::new(box_of(low, Vec3::new(500.0, 500.0, 0.0), green));
        let to_it = Vec3::new(0.6, 0.0, 0.8);
        let sun = Sun {
            to_it,
            light: Vec3::splat(3.0),
        };
        let light = Light {
            sky: &dark,
            sun: Some(sun),
            lamps: &[],
        };
        let wall = point(Vec3::Z * 0.01, Vec3::X);
        let sent = 3.0 * 0.8 / std::f32::consts::PI * green;
        let got = tree.indirect(&light, &wall, 4096, 1);
        assert!(
            (got / (sent / 2.0) - 1.0).abs().max_element() < 0.005,
            "{got}"
        );
        let straight = tree.direct(&light, &wall) * std::f32::consts::PI;
        assert!((straight - 1.8).abs().max_element() < 1e-5, "{straight}");
        assert_eq!(tree.direct(&light, &point(Vec3::Z, -Vec3::X)), Vec3::ZERO);
    }

    #[test]
    fn what_was_not_measured_has_not_converged() {
        let nothing = Tree::new(Vec::new());
        let point = Point {
            position: Vec3::ZERO,
            normal: Vec3::Z,
        };
        let change = |sky: Vec3, points: &[Point]| {
            let light = Light {
                sky: &|_| sky,
                sun: None,
                lamps: &[],
            };
            nothing.reference(&light, points, 0.01, 1 << 10).change
        };
        assert_eq!(change(Vec3::ONE, &[]), f32::INFINITY);
        assert_eq!(change(Vec3::NAN, &[point]), f32::INFINITY);
        assert_eq!(change(Vec3::ZERO, &[point]), 0.0);
    }

    #[test]
    fn the_reference_takes_samples_until_more_change_nothing() {
        let mut all = box_of(
            Vec3::new(-9.0, -9.0, -1.0),
            Vec3::new(9.0, 9.0, 0.0),
            Vec3::ONE / 2.0,
        );
        all.extend(box_of(
            Vec3::ZERO,
            Vec3::splat(2.0),
            Vec3::new(0.7, 0.2, 0.1),
        ));
        let tree = Tree::new(all);
        let sky = |along: Vec3| Vec3::splat(1.0 + along.x);
        let light = Light {
            sky: &sky,
            sun: None,
            lamps: &[],
        };
        let points = [
            point(Vec3::new(-0.1, 1.0, 0.0), Vec3::Z),
            point(Vec3::new(0.0, 1.0, 1.0), -Vec3::X),
            point(Vec3::new(1.0, 1.0, 2.0), Vec3::Z),
        ];
        let rough = tree.reference(&light, &points, 0.01, 1 << 20);
        assert!(rough.change <= 0.01 && rough.samples > 128, "{rough:?}");
        let fine = tree.reference(&light, &points, 0.001, 1 << 20);
        assert!(fine.samples > rough.samples, "{fine:?}");
        for (a, b) in rough.indirect.iter().zip(&fine.indirect) {
            assert!(
                (luminance(*a) / luminance(*b) - 1.0).abs() < 0.02,
                "{a} {b}"
            );
        }
        let stopped = tree.reference(&light, &points, 0.0, 256);
        assert!(stopped.samples == 256 && stopped.change > 0.0);
    }
}
