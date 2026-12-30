//! The [`Sky`] of a scene: which one counts, what its numbers may be, where it has the
//! sun, and the clock that moves its hour. The light it gives is the renderer's
//! `Atmosphere`.

use crate::engine::ecs::access::SystemDescriptor;
use crate::engine::ecs::commands::CommandBuffer;
use crate::engine::ecs::components::{DirectionalLight, EntityGuid, Sky};
use crate::engine::ecs::hierarchy::{is_editor_visible, NotInScene};
use crate::engine::ecs::resources::{EditorState, Resources, Time};
use crate::engine::ecs::schedule::{Stage, System};
use crate::engine::ecs::system_names;
use glam::Vec3;
use hecs::Satisfies;
use std::f32::consts::TAU;
use std::ops::RangeInclusive;

/// The sky the scene has, `None` without any.
pub fn sky(world: &hecs::World) -> Option<Sky> {
    let entity = sky_entity(world)?;
    world.get::<&Sky>(entity).ok().map(|sky| *sky)
}

/// The entity of the scene's sky, of those that the editor does not hide: of several the one
/// with the smallest [`EntityGuid`], any
/// without one first. So a scene has the same one after it was saved and loaded, which
/// changes the order of the entities. One that is [`NotInScene`] only if there is no other, and
/// no sun of the scene, whose direction it would change.
pub fn sky_entity(world: &hecs::World) -> Option<hecs::Entity> {
    let mut suns = world.query::<&DirectionalLight>().without::<&NotInScene>();
    let has_own_sun = suns.iter().any(|(it, _)| is_editor_visible(world, it));
    let mut skies = world.query::<(Satisfies<&NotInScene>, Option<&EntityGuid>, &Sky)>();
    let first = skies
        .iter()
        .filter(|(entity, _)| is_editor_visible(world, *entity))
        .filter(|(_, (stand_in, ..))| !(*stand_in && has_own_sun))
        .min_by_key(|(_, (stand_in, guid, _))| (*stand_in, *guid));
    first.map(|(entity, _)| entity)
}

/// Whether the scene has a sky of its own, and not only one to see it by.
pub fn has_own_sky(world: &hecs::World) -> bool {
    let mut skies = world.query::<&Sky>().without::<&NotInScene>();
    let has_one = skies.iter().next().is_some();
    has_one
}

/// The most air, and the most haze, that a sky has.
pub const SKY_MAX_AMOUNT: f32 = 5.0;
/// The thickest fog: nothing is left to see after a few metres.
pub const SKY_MAX_FOG: f32 = 1000.0;
/// Where the fog's base may be, in metres.
pub const SKY_FOG_BASE_RANGE: RangeInclusive<f32> = -1e5..=1e5;
/// How far above it the fog may thin, in metres: at least one, so that it does thin.
pub const SKY_FOG_FALLOFF_RANGE: RangeInclusive<f32> = 1.0..=1e5;

/// A sky with the numbers that it is drawn with, whatever a scene file says.
pub fn checked_sky(sky: &Sky) -> Sky {
    let known = |value: f32, or: f32| if value.is_finite() { value } else { or };
    let within = |value: f32, or: f32, range: RangeInclusive<f32>| {
        known(value, or).clamp(*range.start(), *range.end())
    };
    let up_to = |value: f32, most: f32| match value.is_nan() {
        true => 0.0,
        false => value.clamp(0.0, most),
    };
    let amount = |value: f32| up_to(value, SKY_MAX_AMOUNT);
    Sky {
        hour: match known(sky.hour, 12.0) {
            hour if (0.0..=24.0).contains(&hour) => hour,
            hour => hour.rem_euclid(24.0),
        },
        day_minutes: known(sky.day_minutes, 0.0).max(0.0),
        tilt: known(sky.tilt, 0.0).clamp(-90.0, 90.0),
        air: amount(sky.air),
        haze: amount(sky.haze),
        fog: up_to(sky.fog, SKY_MAX_FOG),
        fog_base: within(sky.fog_base, 0.0, SKY_FOG_BASE_RANGE),
        fog_falloff: within(
            sky.fog_falloff,
            Sky::default().fog_falloff,
            SKY_FOG_FALLOFF_RANGE,
        ),
    }
}

/// Where the sun is at an hour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunPath {
    /// Towards the sun, a unit vector.
    pub to_sun: Vec3,
    /// What it goes around: a unit vector across `to_sun`, the same all day.
    pub axis: Vec3,
}

/// The sun rises at 6 on the right (+Y), is highest at 12, `tilt` degrees from straight up
/// towards -X, and sets at 18.
pub fn sun_path(sky: &Sky) -> SunPath {
    let sky = checked_sky(sky);
    let (west, high) = ((sky.hour - 12.0) / 24.0 * TAU).sin_cos();
    let (lean, up) = sky.tilt.to_radians().sin_cos();
    // At 90 degrees it is a little less than nothing, and the sun would shine at night.
    let up = up.max(0.0);
    let noon = Vec3::new(-lean, 0.0, up);
    let to_sun = noon * high + Vec3::NEG_Y * west;
    SunPath {
        to_sun: to_sun.normalize(),
        axis: Vec3::new(up, 0.0, lean),
    }
}

/// What [`SkyClockSystem`] keeps from frame to frame.
#[derive(Default)]
struct SkyClock {
    /// The hour that it set last, and what was too short for that number, which has 24
    /// bits.
    hour: f32,
    left_over: f64,
}

/// Moves the hour of the scene's [`Sky`] on, with the game's time.
pub struct SkyClockSystem;

impl SkyClockSystem {
    pub fn stage() -> Stage {
        Stage::PreUpdate
    }

    pub fn descriptor() -> SystemDescriptor {
        SystemDescriptor::new(system_names::SKY_CLOCK)
            .reads_resource::<Time>()
            .reads_resource::<EditorState>()
            .writes_resource::<SkyClock>()
            .writes::<Sky>()
    }
}

impl System for SkyClockSystem {
    fn run(&mut self, world: &hecs::World, resources: &mut Resources, _: &mut CommandBuffer) {
        let seconds = f64::from(Time::playing_delta(resources));
        let Some(entity) = sky_entity(world) else {
            return;
        };
        let Ok(mut sky) = world.get::<&mut Sky>(entity) else {
            return;
        };
        let now = checked_sky(&sky);
        if seconds <= 0.0 || now.day_minutes <= 0.0 {
            return;
        }
        let last = resources.remove::<SkyClock>().unwrap_or_default();
        // Nothing, if something else has set the hour: Stop, a script, another scene.
        let left_over = if last.hour == now.hour {
            last.left_over
        } else {
            0.0
        };
        let passed = seconds * 24.0 / (f64::from(now.day_minutes) * 60.0);
        let to = (f64::from(now.hour) + left_over + passed).rem_euclid(24.0);
        sky.hour = to as f32;
        resources.insert(SkyClock {
            hour: sky.hour,
            left_over: to - f64::from(sky.hour),
        });
    }

    fn name(&self) -> &str {
        system_names::SKY_CLOCK
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::resources::PlayMode;

    #[test]
    fn the_same_sky_counts_in_any_order() {
        let [low, high] = [1, 2].map(|id| EntityGuid(uuid::Uuid::from_u128(id)));
        let sky_of = |hour| Sky {
            hour,
            ..Sky::default()
        };
        for swapped in [false, true] {
            let mut world = hecs::World::new();
            let mut skies = [(low.clone(), sky_of(1.0)), (high.clone(), sky_of(2.0))];
            if swapped {
                skies.reverse();
            }
            for sky in skies {
                world.spawn(sky);
            }
            assert_eq!(sky(&world).map(|sky| sky.hour), Some(1.0));
        }
    }

    /// The hour after `frames` of `dt` seconds, from `sky`.
    fn hour_after(sky: Sky, frames: usize, dt: f32, resources: &mut Resources) -> f32 {
        let mut world = hecs::World::new();
        let entity = world.spawn((sky,));
        let mut clock = SkyClockSystem;
        for _ in 0..frames {
            if let Some(time) = resources.get_mut::<Time>() {
                time.advance(dt);
            }
            clock.run(&world, resources, &mut CommandBuffer::new());
        }
        let hour = world.get::<&Sky>(entity).expect("a sky").hour;
        hour
    }

    #[test]
    fn a_day_passes_in_its_minutes_and_starts_again() {
        let mut resources = Resources::new();
        resources.insert(Time::new());
        let sky = |hour, day_minutes| Sky {
            hour,
            day_minutes,
            ..Sky::default()
        };
        // Half a day, in a minute of 60 frames a second.
        let hour = hour_after(sky(18.0, 2.0), 3600, 1.0 / 60.0, &mut resources);
        assert!((hour - 6.0).abs() < 1e-3, "{hour}");
        // A day as long as a real one, at 1000 frames a second for ten seconds: a
        // frame is less than what the hour's number can tell apart.
        let hour = hour_after(sky(18.0, 1440.0), 10_000, 1e-3, &mut resources);
        assert!((hour - 18.0 - 10.0 / 3600.0).abs() < 4e-6, "{hour}");
        assert_eq!(hour_after(sky(18.0, 0.0), 100, 1.0, &mut resources), 18.0);
        // Many days in a frame, and an hour that is none.
        let hour = hour_after(sky(17.0, 1e-10), 1, 1.0 / 60.0, &mut resources);
        let days = f64::from(1.0f32 / 60.0) / (f64::from(1e-10f32) * 60.0);
        assert!((f64::from(hour) - (17.0 + days * 24.0) % 24.0).abs() < 1e-3);
        for (hour, minutes) in [(17.0, 1e-42), (-30.0, 1.0), (1e30, 1.0)] {
            let hour = hour_after(sky(hour, minutes), 3, 1.0 / 60.0, &mut resources);
            assert!((0.0..=24.0).contains(&hour), "{hour}");
        }
    }

    /// Of a clock that ran before, as after Stop and Play.
    #[test]
    fn the_same_hour_goes_on_the_same_way() {
        let sky = Sky {
            hour: 17.0,
            day_minutes: 1.0,
            ..Sky::default()
        };
        let mut resources = Resources::new();
        resources.insert(Time::new());
        let mut world = hecs::World::new();
        let entity = world.spawn((sky,));
        let mut clock = SkyClockSystem;
        let runs = [(); 3].map(|()| {
            *world.get::<&mut Sky>(entity).expect("a sky") = sky;
            [(); 5].map(|()| {
                if let Some(time) = resources.get_mut::<Time>() {
                    time.advance(1.0 / 60.0);
                }
                clock.run(&world, &mut resources, &mut CommandBuffer::new());
                world.get::<&Sky>(entity).expect("a sky").hour
            })
        });
        assert_eq!(runs[0], runs[1]);
        assert_eq!(runs[0], runs[2]);
    }

    #[test]
    fn the_hour_stands_still_in_edit_mode_and_in_a_pause() {
        let sky = Sky {
            day_minutes: 1.0,
            ..Sky::default()
        };
        let mut resources = Resources::new();
        resources.insert(Time::new());
        resources.insert(EditorState::new());
        assert_eq!(hour_after(sky, 60, 0.1, &mut resources), sky.hour);
        resources.get_mut::<EditorState>().unwrap().play_mode = PlayMode::Playing;
        assert!(hour_after(sky, 60, 0.1, &mut resources) > sky.hour);
        resources.get_mut::<Time>().unwrap().paused = true;
        assert_eq!(hour_after(sky, 60, 0.1, &mut resources), sky.hour);
    }
}
