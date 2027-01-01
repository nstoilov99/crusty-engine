//! The air of a scene with a [`Sky`]: what is left of the sun's light at the ground,
//! and what the sky sends of it. After Hillaire, "A Scalable and Production Ready Sky
//! and Atmosphere Rendering Technique" (2020), seen from the ground.
//!
//! Lengths are in kilometres, and `mu` is the cosine of the angle to straight up.
//! Every result is a share of the light the sun has above the air.

use crate::engine::ecs::components::Sky;
use crate::engine::ecs::sky::{checked_sky, sun_path, SunPath};
use glam::Vec3;
use std::f32::consts::PI;

/// The planet's radius, and how high its air reaches.
const GROUND: f32 = 6360.0;
const TOP: f32 = 100.0;

/// What a kilometre of air scatters at the ground, by its molecules and by haze, and
/// the height at which 1/e of each is left.
const AIR_SCATTERS: Vec3 = Vec3::new(5.802e-3, 13.558e-3, 33.1e-3);
const AIR_HEIGHT: f32 = 8.0;
const HAZE_SCATTERS: f32 = 3.996e-3;
const HAZE_HEIGHT: f32 = 1.2;
/// What haze and ozone take away. Ozone is a layer: none is left this far from its
/// middle.
const HAZE_ABSORBS: f32 = 4.4e-3;
const OZONE_ABSORBS: Vec3 = Vec3::new(0.65e-3, 1.881e-3, 0.085e-3);
const OZONE_MIDDLE: f32 = 25.0;
const OZONE_REACH: f32 = 15.0;
/// How much haze scatters ahead rather than back, -1..=1.
const HAZE_AHEAD: f32 = 0.8;
/// The share of light that the ground sends back.
const GROUND_ALBEDO: f32 = 0.2;

/// The sun fades out where the planet covers its disc, which has this radius.
const SUN_RADIUS: f32 = 0.0047;

/// The sun fades to nothing while it goes down to the horizon from this sine of its
/// height, about 7 degrees. In less, a minute of its day would be a step to see where
/// there is little air.
const SUN_FADES: f32 = 0.12;
/// The most of the sun's light that is calculated with.
const MAX_SUN: f32 = 1e6;

/// What is left at night, as a share of the sun's light: the sky's own colour, and what
/// surfaces get, which is more, so that something can be seen.
const NIGHT_SKY: Vec3 = Vec3::new(0.7e-4, 1.4e-4, 3.2e-4);
const NIGHT_AMBIENT: Vec3 = Vec3::new(1.6e-3, 2.4e-3, 4.4e-3);

/// How bright the sun's disc is next to a white surface it shines on. Really it is 15,000
/// times that; this is enough to glow.
const DISC: f32 = 20.0;

/// Steps along a ray through the air. They get longer away from its start.
const STEPS: usize = 32;

/// How much light is left from a point to the edge of the air.
pub const SUN_TABLE: [usize; 2] = [128, 32];
/// What light that was scattered more than once adds at a point.
pub const REST_TABLE: [usize; 2] = [32, 12];

/// What the air scatters and takes away at one height, by the kilometre.
struct Air {
    molecules: Vec3,
    haze: f32,
    /// All that leaves a ray.
    lost: Vec3,
}

/// A point `t` along a ray that starts at `height`: its own height, and `mu` there of
/// a direction with `up` at the start and `along` the ray.
fn point(height: f32, ray_mu: f32, t: f32) -> (f32, f32) {
    // Not `radius - GROUND`, which would leave few digits of a small height.
    let start = GROUND + height;
    let grown = height * (2.0 * GROUND + height) + t * (2.0 * start * ray_mu + t);
    let radius = (GROUND * GROUND + grown).sqrt();
    (grown / (radius + GROUND), radius)
}

fn mu_at(height: f32, radius: f32, t: f32, up: f32, along: f32) -> f32 {
    (((GROUND + height) * up + t * along) / radius).clamp(-1.0, 1.0)
}

/// `mu` of the horizon as seen from a height.
fn horizon(height: f32) -> f32 {
    -(height * (2.0 * GROUND + height)).sqrt() / (GROUND + height)
}

/// How far a ray goes until it leaves the air or reaches the ground, and whether it
/// does the latter.
fn reach(height: f32, mu: f32) -> (f32, bool) {
    let start = GROUND + height;
    let towards = start * mu;
    let below = height * (2.0 * GROUND + height);
    if mu < horizon(height) {
        let far = -towards + (towards * towards - below).max(0.0).sqrt();
        return (below / far, true);
    }
    let above = TOP * (2.0 * GROUND + TOP) - below;
    let root = (towards * towards + above).max(0.0).sqrt();
    let t = if towards > 0.0 {
        above / (towards + root)
    } else {
        root - towards
    };
    (t, false)
}

/// The middle of step `i` and its length, as shares of the ray.
fn step(i: usize, steps: usize) -> (f32, f32) {
    let edge = |i: usize| (i as f32 / steps as f32).powi(2);
    let (from, to) = (edge(i), edge(i + 1));
    ((from + to) / 2.0, to - from)
}

fn exp(v: Vec3) -> Vec3 {
    Vec3::new(v.x.exp(), v.y.exp(), v.z.exp())
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Values at the corners of a grid, blended between them.
#[derive(Debug, Clone)]
struct Table {
    size: [usize; 2],
    values: Vec<Vec3>,
}

impl Table {
    /// `value` gets the place in the table, each side of which goes from 0 to 1.
    fn new(size: [usize; 2], mut value: impl FnMut(f32, f32) -> Vec3) -> Self {
        let [width, height] = size;
        let share = |i: usize, of: usize| i as f32 / (of - 1) as f32;
        let values = (0..width * height)
            .map(|i| value(share(i % width, width), share(i / width, height)))
            .collect();
        Self { size, values }
    }

    fn at(&self, u: f32, v: f32) -> Vec3 {
        let [width, height] = self.size;
        let place = |x: f32, of: usize| {
            let x = x.clamp(0.0, 1.0) * (of - 1) as f32;
            let corner = (x as usize).min(of - 2);
            (corner, x - corner as f32)
        };
        let ((x, along), (y, up)) = (place(u, width), place(v, height));
        let row = |y: usize| {
            let from = self.values[y * width + x];
            from + (self.values[y * width + x + 1] - from) * along
        };
        let low = row(y);
        low + (row(y + 1) - low) * up
    }
}

/// The light of a sky at one hour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyLight {
    pub path: SunPath,
    /// The sun's light at the ground. Nothing from the horizon down.
    pub sun: Vec3,
    /// The light from everywhere else, for what faces up and what faces down.
    pub above: Vec3,
    pub below: Vec3,
    /// The mean of all directions.
    pub all: Vec3,
    /// The sun's light before the air takes some: what [`Atmosphere::share_of_sun`] is a
    /// share of.
    pub above_air: Vec3,
    /// The colour of the sun itself.
    pub disc: Vec3,
    /// The sky's own colour, which it has at night too.
    pub night: Vec3,
    /// What surfaces get more than the sky has, from every direction of it.
    pub extra: Vec3,
}

/// What a kilometre of an air scatters and takes away at the ground (of ozone, where it
/// is densest).
pub struct AirAtTheGround {
    pub scatters: Vec3,
    pub ozone_absorbs: Vec3,
    pub haze_scatters: f32,
    pub haze_lost: f32,
}

/// The air of a sky, worked out once for its `air` and `haze`.
#[derive(Debug, Clone)]
pub struct Atmosphere {
    air: f32,
    haze: f32,
    sun: Table,
    rest: Table,
}

/// `value`, or the nearest to it from 0 to `most`; 0 for what is no number.
fn within(value: f32, most: f32) -> f32 {
    value.max(0.0).min(most)
}

impl Atmosphere {
    pub fn new(sky: &Sky) -> Self {
        let Sky { air, haze, .. } = checked_sky(sky);
        let mut made = Self {
            air,
            haze,
            sun: Table::new([2, 2], |_, _| Vec3::ONE),
            rest: Table::new([2, 2], |_, _| Vec3::ZERO),
        };
        made.sun = Table::new(SUN_TABLE, |u, v| {
            let height = v * v * TOP;
            let horizon = horizon(height);
            made.left_along(height, horizon + u * u * (1.0 - horizon))
        });
        made.rest = made.scattered_again();
        made
    }

    /// Whether this is the air of `sky`, or that has changed.
    pub fn is_of(&self, sky: &Sky) -> bool {
        let Sky { air, haze, .. } = checked_sky(sky);
        (self.air, self.haze) == (air, haze)
    }

    fn air_at(&self, height: f32) -> Air {
        let molecules = AIR_SCATTERS * self.air * (-height / AIR_HEIGHT).exp();
        let haze = self.haze * (-height / HAZE_HEIGHT).exp();
        let ozone = self.air * (1.0 - (height - OZONE_MIDDLE).abs() / OZONE_REACH).max(0.0);
        Air {
            molecules,
            haze: HAZE_SCATTERS * haze,
            lost: molecules
                + Vec3::splat((HAZE_SCATTERS + HAZE_ABSORBS) * haze)
                + OZONE_ABSORBS * ozone,
        }
    }

    /// The share of light that is left along a ray to where the air ends.
    fn left_along(&self, height: f32, mu: f32) -> Vec3 {
        const STEPS: usize = 40;
        let (length, _) = reach(height, mu);
        let mut lost = Vec3::ZERO;
        for i in 0..STEPS {
            let (at, share) = step(i, STEPS);
            let (height, _) = point(height, mu, at * length);
            lost += self.air_at(height).lost * share * length;
        }
        exp(-lost)
    }

    /// The sun's light at a height: nothing from below the horizon.
    fn sun_at(&self, height: f32, mu: f32) -> Vec3 {
        let horizon = horizon(height);
        let seen = smoothstep(horizon - SUN_RADIUS, horizon + SUN_RADIUS, mu);
        if seen == 0.0 {
            return Vec3::ZERO;
        }
        let u = ((mu - horizon) / (1.0 - horizon)).max(0.0).sqrt();
        self.sun.at(u, (height / TOP).max(0.0).sqrt()) * seen
    }

    fn scattered_again_at(&self, height: f32, sun_mu: f32) -> Vec3 {
        let v = (height / TOP).max(0.0).sqrt();
        self.rest.at(sun_mu * 0.5 + 0.5, v)
    }

    /// The light that arrives at a point after it was scattered at least once, before
    /// the last time: Hillaire's `Psi`.
    fn scattered_again(&self) -> Table {
        const UP: usize = 8;
        const AROUND: usize = 4;
        const STEPS: usize = 20;
        Table::new(REST_TABLE, |u, v| {
            let sun_mu = u * 2.0 - 1.0;
            let sun_side = (1.0 - sun_mu * sun_mu).max(0.0).sqrt();
            // Not from the very ground, half of whose view has no length.
            let height = (v * v * TOP).max(0.01);
            let (mut once, mut again) = (Vec3::ZERO, Vec3::ZERO);
            for up in 0..UP {
                let mu = ((up as f32 + 0.5) / UP as f32) * 2.0 - 1.0;
                let side = (1.0 - mu * mu).sqrt();
                let (length, ground) = reach(height, mu);
                for around in 0..AROUND {
                    let angle = (around as f32 + 0.5) / AROUND as f32 * PI;
                    let along = mu * sun_mu + side * sun_side * angle.cos();
                    let mut left = Vec3::ONE;
                    for i in 0..STEPS {
                        let (at, share) = step(i, STEPS);
                        let (t, length) = (at * length, share * length);
                        let (h, radius) = point(height, mu, t);
                        let air = self.air_at(h);
                        let passes = exp(-air.lost * length);
                        let scatters = air.molecules + Vec3::splat(air.haze);
                        let sent = left * scatters * share_scattered(&air, passes, length);
                        let sun = self.sun_at(h, mu_at(height, radius, t, sun_mu, along));
                        once += sent * sun / (4.0 * PI);
                        again += sent;
                        left *= passes;
                    }
                    if ground {
                        let sun_mu = mu_at(height, GROUND, length, sun_mu, along);
                        let lit = self.sun_at(0.0, sun_mu) * sun_mu.max(0.0);
                        once += left * lit * GROUND_ALBEDO / PI;
                    }
                }
            }
            let rays = (UP * AROUND) as f32;
            once / rays / (Vec3::ONE - again / rays)
        })
    }

    /// The light of `sky` at its hour. `sun` is the sun's when it is high in the default
    /// sky; all the light grows with it.
    pub fn light(&self, sky: &Sky, sun: Vec3) -> SkyLight {
        const UP: usize = 6;
        const AROUND: usize = 6;
        let path = sun_path(sky);
        let to_sun = path.to_sun;
        let sun = Vec3::from(sun.to_array().map(|part| within(part, MAX_SUN)));
        let above_air = sun / clear();
        let seen = smoothstep(0.0, SUN_FADES, to_sun.z);
        let arrives = above_air * self.sun_at(0.0, to_sun.z);
        let sunlight = arrives * seen;

        // Cells of the half of it on one side of the sun, smaller where its glow is: towards the
        // sun, at the horizon and straight above.
        let ahead = Vec3::new(to_sun.x, to_sun.y, 0.0).normalize_or(Vec3::X);
        let aside = Vec3::Z.cross(ahead);
        let edge = |i: usize, of: usize| i as f32 / of as f32;
        let (mut from_above, mut all) = (Vec3::ZERO, Vec3::ZERO);
        for up in 0..UP {
            let [low, high] = [up, up + 1].map(|i| smoothstep(0.0, 1.0, edge(i, UP)));
            let mu = (low + high) / 2.0;
            let side = (1.0 - mu * mu).sqrt();
            for around in 0..AROUND {
                let [near, far] = [around, around + 1].map(|i| edge(i, AROUND).powi(2));
                let (sin, cos) = ((near + far) / 2.0 * PI).sin_cos();
                let towards = (ahead * cos + aside * sin) * side + Vec3::Z * mu;
                let share = self.share_of_sun(towards, to_sun) * (high - low) * (far - near);
                all += share;
                from_above += share * 2.0 * mu;
            }
        }
        let above = above_air * from_above + sun * NIGHT_AMBIENT;
        let below = (above + sunlight * to_sun.z.max(0.0) / PI) * GROUND_ALBEDO;
        let all = above_air * all + sun * NIGHT_AMBIENT;
        SkyLight {
            path,
            sun: sunlight,
            above,
            below,
            all: (all + below) / 2.0,
            above_air,
            disc: arrives * DISC,
            night: sun * NIGHT_SKY,
            extra: sun * (NIGHT_AMBIENT - NIGHT_SKY),
        }
    }

    /// The values of its tables, for a shader: what is left of the sun's light, and what
    /// light that was scattered more than once adds.
    pub fn tables(&self) -> [&[Vec3]; 2] {
        [&self.sun.values, &self.rest.values]
    }

    /// What it does to light at the ground.
    pub fn at_the_ground(&self) -> AirAtTheGround {
        AirAtTheGround {
            scatters: AIR_SCATTERS * self.air,
            ozone_absorbs: OZONE_ABSORBS * self.air,
            haze_scatters: HAZE_SCATTERS * self.haze,
            haze_lost: (HAZE_SCATTERS + HAZE_ABSORBS) * self.haze,
        }
    }

    /// The colour that is drawn towards a direction, a unit vector, in linear light and
    /// without the sun's disc: `sky` of `sky.glsl`.
    pub fn color(&self, light: &SkyLight, towards: Vec3) -> Vec3 {
        self.share_of_sun(towards, light.path.to_sun) * light.above_air + light.night
    }

    /// What a surface gets from a direction, a unit vector, as a radiance: the sky's light with
    /// the extra one that is there at night, and from below the horizon that of sunny ground,
    /// which goes on where the scene ends. Over all directions it comes to `above` and `below`.
    pub fn onto_surfaces(&self, light: &SkyLight, towards: Vec3) -> Vec3 {
        if towards.z < 0.0 {
            return light.below;
        }
        self.color(light, towards) + light.extra
    }

    /// The share of the sun's light that the sky sends from a direction. Below the
    /// horizon it is the horizon's on that side. Both are unit vectors.
    pub fn share_of_sun(&self, towards: Vec3, to_sun: Vec3) -> Vec3 {
        let ray = Vec3::new(towards.x, towards.y, 0.0).normalize_or(Vec3::X);
        let mu = towards.z.clamp(0.0, 1.0);
        let along = mu * to_sun.z + (1.0 - mu * mu).sqrt() * ray.dot(to_sun);
        let molecules = 3.0 / (16.0 * PI) * (1.0 + along * along);
        let g = HAZE_AHEAD;
        let haze = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + along * along)
            / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * along).powf(1.5));

        let (length, _) = reach(0.0, mu);
        let mut color = Vec3::ZERO;
        let mut left = Vec3::ONE;
        for i in 0..STEPS {
            let (at, share) = step(i, STEPS);
            let (t, length) = (at * length, share * length);
            let (height, radius) = point(0.0, mu, t);
            let sun_mu = mu_at(0.0, radius, t, to_sun.z, along);
            let air = self.air_at(height);
            let passes = exp(-air.lost * length);
            let once = air.molecules * molecules + Vec3::splat(air.haze * haze);
            let all = air.molecules + Vec3::splat(air.haze);
            let light =
                self.sun_at(height, sun_mu) * once + self.scattered_again_at(height, sun_mu) * all;
            color += left * light * share_scattered(&air, passes, length);
            left *= passes;
        }
        color
    }
}

/// What the default sky leaves of the light of a sun straight above.
fn clear() -> Vec3 {
    exp(-(AIR_SCATTERS * AIR_HEIGHT
        + Vec3::splat((HAZE_SCATTERS + HAZE_ABSORBS) * HAZE_HEIGHT)
        + OZONE_ABSORBS * OZONE_REACH))
}

/// How much a step of `length` sends of what each kilometre scatters, when `passes` is
/// left after it.
fn share_scattered(air: &Air, passes: Vec3, length: f32) -> Vec3 {
    // Without air it is the length itself.
    let share = |lost: f32, passes: f32| {
        if lost * length > 1e-4 {
            (1.0 - passes) / lost
        } else {
            length
        }
    };
    Vec3::new(
        share(air.lost.x, passes.x),
        share(air.lost.y, passes.y),
        share(air.lost.z, passes.z),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::sky::{
        SKY_FOG_BASE_RANGE, SKY_FOG_FALLOFF_RANGE, SKY_MAX_AMOUNT, SKY_MAX_FOG,
    };

    fn at(hour: f32) -> Sky {
        Sky {
            hour,
            ..Sky::default()
        }
    }

    /// Towards the evening's side of the sky (-Y) or the other, this high.
    fn towards(degrees: f32, side: f32) -> Vec3 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Vec3::new(0.0, -side * cos, sin)
    }

    #[test]
    fn the_shader_has_the_same_numbers() {
        let glsl = [
            include_str!("../shaders/deferred/sky.glsl"),
            include_str!("../shaders/deferred/sky_view.comp"),
        ]
        .concat();
        for (name, value) in [
            ("GROUND", GROUND),
            ("TOP", TOP),
            ("AIR_HEIGHT", AIR_HEIGHT),
            ("HAZE_HEIGHT", HAZE_HEIGHT),
            ("OZONE_MIDDLE", OZONE_MIDDLE),
            ("OZONE_REACH", OZONE_REACH),
            ("HAZE_AHEAD", HAZE_AHEAD),
            ("SUN_RADIUS", SUN_RADIUS),
        ] {
            let line = format!("const float {name} = {value:?};");
            assert!(glsl.contains(&line), "{line}");
        }
        let line = format!("const int STEPS = {STEPS};");
        assert!(glsl.contains(&line), "{line}");
        for (name, [x, y]) in [("SUN_TABLE", SUN_TABLE), ("REST_TABLE", REST_TABLE)] {
            let line = format!("const uvec2 {name} = uvec2({x}, {y});");
            assert!(glsl.contains(&line), "{line}");
        }
    }

    #[test]
    fn the_day_is_blue_the_evening_red_and_the_night_dark() {
        let air = Atmosphere::new(&Sky::default());
        let color = |hour, to| air.color(&air.light(&at(hour), Vec3::ONE), to);
        let noon = color(12.0, Vec3::Z);
        assert!(noon.z > noon.y && noon.y > noon.x, "{noon}");
        for side in [1.0, -1.0] {
            let horizon = color(12.0, towards(1.0, side));
            assert!(horizon.cmpgt(noon * 2.0).all(), "{horizon} over {noon}");
        }
        let west = color(17.75, towards(2.0, 1.0));
        assert!(west.x > west.y && west.y > west.z, "{west}");
        let east = color(17.75, towards(2.0, -1.0));
        assert!(west.x > east.x * 3.0, "{west}, {east}");
        for to in [Vec3::Z, towards(0.0, 1.0), towards(0.0, -1.0)] {
            let night = color(0.0, to);
            assert!(night.cmplt(color(12.0, to) * 0.01).all(), "{night} at {to}");
        }
    }

    /// Below the horizon the sky is the horizon's.
    #[test]
    fn the_sky_ends_with_the_colour_of_the_horizon() {
        let air = Atmosphere::new(&Sky::default());
        let to_sun = sun_path(&at(16.0)).to_sun;
        for side in [1.0, -1.0] {
            let horizon = air.share_of_sun(towards(0.0, side), to_sun);
            let below = air.share_of_sun(towards(-40.0, side), to_sun);
            assert!(below.abs_diff_eq(horizon, 1e-6), "{below}, {horizon}");
        }
        assert!(air.share_of_sun(Vec3::NEG_Z, to_sun).is_finite());
    }

    #[test]
    fn a_day_has_no_jumps() {
        let some = [0.0, 0.1, 1.0, SKY_MAX_AMOUNT];
        for (i, tilt) in (0..48).zip([0.0, 30.0, -70.0].into_iter().cycle()) {
            let (air, haze) = (some[i / 3 % 4], some[i / 12]);
            let sky = Sky {
                tilt,
                air,
                haze,
                ..Sky::default()
            };
            let air = Atmosphere::new(&sky);
            // The day and a minute more, over midnight.
            let day: Vec<_> = (0..=1441)
                .map(|minute| {
                    let hour = (minute as f32 / 60.0).rem_euclid(24.0);
                    let light = air.light(&Sky { hour, ..sky }, Vec3::ONE);
                    [light.sun, light.above, light.below]
                })
                .collect();
            for part in 0..3 {
                let most = day.iter().fold(Vec3::ZERO, |most, now| most.max(now[part]));
                for (minute, two) in day.windows(2).enumerate() {
                    let step = (two[1][part] - two[0][part]).abs() / most;
                    assert!(
                        step.max_element() <= 0.06,
                        "{sky:?} {part} {minute}: {step}"
                    );
                }
            }
        }
    }

    /// Straight above a clear day the sun has its own light, and more air or haze takes
    /// some of it.
    #[test]
    fn the_light_of_the_sun_is_what_it_has_high_in_the_default_sky() {
        let light = |sky: Sky| Atmosphere::new(&sky).light(&sky, Vec3::new(3.0, 2.0, 1.0));
        let high = Sky {
            tilt: 0.0,
            ..Sky::default()
        };
        let clear = light(high);
        assert!(
            clear.sun.abs_diff_eq(Vec3::new(3.0, 2.0, 1.0), 0.02),
            "{}",
            clear.sun
        );
        let hazy = light(Sky { haze: 4.0, ..high });
        assert!(hazy.sun.cmplt(clear.sun * 0.98).all());
        let night = light(Sky { hour: 23.0, ..high });
        assert_eq!(night.sun, Vec3::ZERO);
        assert!(night.above.cmpgt(Vec3::ZERO).all());
    }

    #[test]
    fn the_sun_goes_around_one_axis() {
        for tilt in [0.0, 30.0, -60.0, 90.0] {
            let sky = |hour| Sky {
                hour,
                tilt,
                ..Sky::default()
            };
            let axis = sun_path(&sky(12.0)).axis;
            for hour in 0..=48 {
                let SunPath { to_sun, axis: now } = sun_path(&sky(hour as f32 / 2.0));
                assert_eq!(now, axis);
                assert!(to_sun.is_normalized() && to_sun.dot(axis).abs() < 1e-6);
            }
            assert!(sun_path(&sky(6.0)).to_sun.abs_diff_eq(Vec3::Y, 1e-6));
            assert!(sun_path(&sky(18.0)).to_sun.abs_diff_eq(Vec3::NEG_Y, 1e-6));
        }
    }

    #[test]
    fn any_numbers_in_a_scene_give_light_that_can_be_drawn() {
        let values = [f32::NAN, f32::INFINITY, -1.0, 0.0, 1e30, -1e30];
        for (value, sun) in values.iter().flat_map(|v| values.map(|sun| (*v, sun))) {
            let sky = Sky {
                hour: value,
                day_minutes: value,
                tilt: value,
                air: value,
                haze: value,
                fog: value,
                fog_base: value,
                fog_falloff: value,
            };
            let fog = checked_sky(&sky);
            assert!((0.0..=SKY_MAX_FOG).contains(&fog.fog));
            assert!(SKY_FOG_BASE_RANGE.contains(&fog.fog_base));
            assert!(SKY_FOG_FALLOFF_RANGE.contains(&fog.fog_falloff));
            let light = Atmosphere::new(&sky).light(&sky, Vec3::new(1.0, sun, 1.0));
            assert!(light.path.to_sun.is_normalized() && light.path.axis.is_normalized());
            for part in [light.sun, light.above, light.below] {
                let good = part.is_finite() && part.min_element() >= 0.0;
                assert!(good, "{sky:?} {sun}: {light:?}");
            }
        }
    }

    /// Its sun is on the horizon all day.
    #[test]
    fn a_path_that_lies_down_has_no_sunlight() {
        for (tilt, hour) in [-90.0, 90.0, 1e3]
            .iter()
            .flat_map(|t| (0..24).map(|h| (*t, h)))
        {
            let sky = Sky {
                tilt,
                hour: hour as f32,
                ..Sky::default()
            };
            assert_eq!(Atmosphere::new(&sky).light(&sky, Vec3::ONE).sun, Vec3::ZERO);
            assert!(sun_path(&sky).to_sun.z <= 0.0);
        }
    }
}
